//! The kernel's text is Markdown: [`render`] turns it into the markup an arm
//! declares, then [`chunk`] cuts it to the arm's limit.

use taji_plugin::channel::Markup;

/// `md` in `to`'s markers; `Markdown` is `md` unchanged.
pub fn render(md: &str, to: Markup) -> String {
    match to {
        Markup::Markdown => md.to_string(),
        _ => scan(md, to),
    }
}

/// A code span holding any text: a backtick run one longer than any inside.
pub fn code(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let ticks = "`".repeat(longest + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

/// A fenced block holding any text: a line opening with three backticks is indented so it cannot close the fence.
pub fn fence(text: &str) -> String {
    let body: Vec<String> = text
        .split('\n')
        .map(|line| {
            if line.trim_start().starts_with("```") {
                format!("    {line}")
            } else {
                line.to_string()
            }
        })
        .collect();
    format!("```\n{}\n```", body.join("\n"))
}

/// `text` in pieces of at most `limit` characters, each cut at its last newline, else its last space, else hard.
/// A piece ending inside a fence closes it and the next reopens it, both inside the limit.
pub fn chunk(text: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut open: Option<String> = None;
    loop {
        let head = open.as_ref().map_or(String::new(), |o| format!("{o}\n"));
        let room = limit.saturating_sub(head.chars().count()).max(1);
        let Some((cut, _)) = rest.char_indices().nth(room) else {
            if !rest.trim().is_empty() {
                out.push(format!("{head}{rest}"));
            }
            return out;
        };
        let mut at = cut_at(rest, cut);
        let mut state = ended_in(&open, &rest[..at]);
        let mut tail = String::new();
        if let Some(opener) = &state {
            tail = format!("\n{}", marker(opener));
            let room = room.saturating_sub(tail.chars().count()).max(1);
            let cut = rest
                .char_indices()
                .nth(room)
                .map_or(rest.len(), |(cut, _)| cut);
            at = cut_at(rest, cut);
            state = ended_in(&open, &rest[..at]);
            if state.is_none() {
                tail.clear();
            }
        }
        out.push(format!("{head}{}{tail}", rest[..at].trim_end()));
        open = state;
        rest = rest[at..].trim_start();
    }
}

fn cut_at(rest: &str, cut: usize) -> usize {
    let window = &rest[..cut];
    window
        .rfind('\n')
        .or_else(|| window.rfind(' '))
        .filter(|&k| k > 0)
        .unwrap_or(cut)
}

/// The opener of the fence still open after `text`, which starts inside `open`.
fn ended_in(open: &Option<String>, text: &str) -> Option<String> {
    let mut state = open.clone();
    for line in text.split('\n') {
        step(&mut state, line);
    }
    state
}

enum Part {
    Text,
    Open,
    Body,
    Close,
}

/// Where `line` stands against the fence `state` holds (its opener line, trimmed).
fn step(state: &mut Option<String>, line: &str) -> Part {
    let trimmed = line.trim_start();
    if let Some(opener) = state {
        // Four spaces of indent make a line content, as in CommonMark.
        let close = trimmed.trim_end();
        let mark = marker(opener);
        if line.len() - trimmed.len() < 4
            && close.starts_with(mark)
            && close.chars().all(|c| mark.starts_with(c))
        {
            *state = None;
            return Part::Close;
        }
        return Part::Body;
    }
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        *state = Some(trimmed.to_string());
        return Part::Open;
    }
    Part::Text
}

/// The run of fence characters an opener starts with.
fn marker(opener: &str) -> &str {
    let first = opener.chars().next().expect("an opener");
    &opener[..opener.len() - opener.trim_start_matches(first).len()]
}

fn is_row(line: &str) -> bool {
    line.trim_start().starts_with('|')
}

/// What Discord's own markup reads in text, so a literal one needs a backslash.
const DISCORD_MARKS: &str = "*_~`|";

/// One line scanner over `md`, one inline scanner per line, for every markup but Markdown.
fn scan(md: &str, to: Markup) -> String {
    let lines: Vec<&str> = md.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut state = None;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        match step(&mut state, line) {
            Part::Body => out.push(line.to_string()),
            Part::Open | Part::Close => match to {
                Markup::WhatsApp => out.push("```".to_string()),
                Markup::Discord => out.push(line.to_string()),
                _ => {}
            },
            Part::Text => {
                if is_row(line) {
                    let n = lines[i - 1..].iter().take_while(|l| is_row(l)).count();
                    if n >= 2 {
                        let rows = &lines[i - 1..i - 1 + n];
                        if to == Markup::Plain {
                            out.extend(rows.iter().map(|row| row.to_string()));
                        } else {
                            out.push(fence(&rows.join("\n")));
                        }
                        i += n - 1;
                        continue;
                    }
                }
                out.push(text_line(line, to));
            }
        }
    }
    out.join("\n")
}

fn text_line(line: &str, to: Markup) -> String {
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    let rule: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if rule.len() >= 3
        && let Some(first) = rule.chars().next()
        && "-*_".contains(first)
        && rule.chars().all(|c| c == first)
    {
        "───".to_string()
    } else if let Some((level, text)) = heading(trimmed) {
        match to {
            Markup::WhatsApp => format!("*{}*", inline(text, to)),
            Markup::Discord if level <= 3 => format!("{} {}", "#".repeat(level), inline(text, to)),
            Markup::Discord => format!("**{}**", inline(text, to)),
            _ => inline(text, to),
        }
    } else if let Some(rest) = ["- ", "* ", "+ "]
        .iter()
        .find_map(|b| trimmed.strip_prefix(b))
    {
        let bullet = if to == Markup::Discord { '-' } else { '•' };
        format!("{indent}{bullet} {}", inline(rest.trim_start(), to))
    } else {
        inline(line, to)
    }
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    let rest = line.get(hashes..)?;
    if !(1..=6).contains(&hashes) || !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let text = rest.trim().trim_end_matches('#').trim_end();
    (!text.is_empty()).then_some((hashes, text))
}

/// A character left as text: Discord would read a marker, so it takes a backslash.
fn text(out: &mut String, ch: char, to: Markup) {
    if to == Markup::Discord && DISCORD_MARKS.contains(ch) {
        out.push('\\');
    }
    out.push(ch);
}

/// One line's inline Markdown in `to`'s markers.
fn inline(s: &str, to: Markup) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    'scan: while i < c.len() {
        let ch = c[i];
        if to == Markup::Discord && (at(&c, i, "http://") || at(&c, i, "https://")) {
            let end = (i..c.len())
                .find(|&j| c[j].is_whitespace())
                .unwrap_or(c.len());
            out.extend(&c[i..end]);
            i = end;
            continue;
        }
        if ch == '\\' && c.get(i + 1).is_some_and(char::is_ascii_punctuation) {
            // WhatsApp has no escape: a marker keeps its backslash, other punctuation stands bare.
            let keep = match to {
                Markup::WhatsApp => "*_~`",
                Markup::Discord => "*_~`|\\",
                _ => "",
            };
            if keep.contains(c[i + 1]) {
                out.push('\\');
            }
            out.push(c[i + 1]);
            i += 2;
            continue;
        }
        if ch == '`' {
            let n = run(&c, i, '`');
            if let Some(end) = (i + n..c.len()).find(|&j| run(&c, j, '`') == n && c[j - 1] != '`') {
                match to {
                    Markup::WhatsApp => {
                        out.push_str("```");
                        out.extend(c[i + n..end].iter());
                        out.push_str("```");
                    }
                    Markup::Discord => out.extend(c[i..end + n].iter()),
                    _ => out.extend(c[i + n..end].iter()),
                }
                i = end + n;
            } else {
                for _ in 0..n {
                    text(&mut out, '`', to);
                }
                i += n;
            }
            continue;
        }
        let image = ch == '!' && c.get(i + 1) == Some(&'[');
        if (ch == '[' || image)
            && let Some((label, href, end)) = link(&c, if image { i + 1 } else { i })
        {
            let label = inline(&label, to);
            if to == Markup::Discord {
                out.push_str(&format!("[{label}]({href})"));
            } else {
                out.push_str(&label);
                if !href.is_empty()
                    && label.trim() != href
                    && label.trim() != href.trim_start_matches("mailto:")
                {
                    out.push_str(&format!(" ({href})"));
                }
            }
            i = end;
            continue;
        }
        let (bold, italic, strike) = match to {
            Markup::WhatsApp => ("*", "_", "~"),
            Markup::Discord => ("**", "*", "~~"),
            _ => ("", "", ""),
        };
        for (open, marker) in [
            ("**", bold),
            ("__", bold),
            ("~~", strike),
            ("*", italic),
            ("_", italic),
        ] {
            if let Some(end) = closing(&c, i, open) {
                let inner: String = c[i + open.len()..end].iter().collect();
                out.push_str(marker);
                out.push_str(&inline(&inner, to));
                out.push_str(marker);
                i = end + open.len();
                continue 'scan;
            }
        }
        text(&mut out, ch, to);
        i += 1;
    }
    out
}

fn run(c: &[char], i: usize, ch: char) -> usize {
    c[i..].iter().take_while(|&&x| x == ch).count()
}

fn at(c: &[char], i: usize, s: &str) -> bool {
    s.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x))
}

/// Where the delimiter `d` opening at `i` closes: flanked by text inside, and for `_` not inside a word.
fn closing(c: &[char], i: usize, d: &str) -> Option<usize> {
    let n = d.len();
    let word = |k: Option<&char>| k.is_some_and(|x| x.is_alphanumeric());
    if !at(c, i, d) || c.get(i + n).is_none_or(|x| x.is_whitespace()) {
        return None;
    }
    let single = n == 1;
    let first = d.chars().next().expect("a delimiter");
    if first == '_' && i > 0 && word(c.get(i - 1)) {
        return None;
    }
    if single && c.get(i + 1) == Some(&first) {
        return None;
    }
    let mut j = i + n + 1;
    while j + n <= c.len() {
        if single && c[j] == first && c.get(j + 1) == Some(&first) {
            j += run(c, j, first);
            continue;
        }
        if at(c, j, d)
            && !c[j - 1].is_whitespace()
            && !(first == '_' && word(c.get(j + n)))
            && !(single && j > 0 && c[j - 1] == first)
        {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// `[label](href)` opening at `i`: the label, the href, and the index past it.
fn link(c: &[char], i: usize) -> Option<(String, String, usize)> {
    let close = (i + 1..c.len()).find(|&j| c[j] == ']')?;
    if c.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = (close + 2..c.len()).find(|&j| c[j] == ')')?;
    let label = c[i + 1..close].iter().collect();
    let href: String = c[close + 2..end].iter().collect();
    Some((label, href.trim().to_string(), end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT_LIMIT: usize = 4000;

    fn to_whatsapp(md: &str) -> String {
        render(md, Markup::WhatsApp)
    }

    #[test]
    fn markdown_becomes_whatsapp_markers() {
        for (md, wa) in [
            ("**bold** and __bold__", "*bold* and *bold*"),
            ("*it* and _it_ and ~~gone~~", "_it_ and _it_ and ~gone~"),
            ("`code` and ``a`b``", "```code``` and ```a`b```"),
            (
                "snake_case_name and 2 * 3 * 4",
                "snake_case_name and 2 * 3 * 4",
            ),
            ("**bold _and it_**", "*bold _and it_*"),
            (
                "[Taji](https://example.org) and [https://x.y](https://x.y)",
                "Taji (https://example.org) and https://x.y",
            ),
            ("# AAPL ##", "*AAPL*"),
            ("- one\n* two\n  + three", "• one\n• two\n  • three"),
            ("---", "───"),
            ("> quoted **bold**", "> quoted *bold*"),
            ("\\*not italic\\* \\#", "\\*not italic\\* #"),
            (
                "```rust\nlet **x** = 1;\n```\nafter",
                "```\nlet **x** = 1;\n```\nafter",
            ),
            ("1. first\n2. second", "1. first\n2. second"),
            ("unclosed **bold", "unclosed **bold"),
        ] {
            assert_eq!(to_whatsapp(md), wa, "{md}");
        }
    }

    #[test]
    fn markdown_becomes_discords() {
        for (md, discord) in [
            ("**bold** and __bold__", "**bold** and **bold**"),
            ("*it* and _it_ and ~~gone~~", "*it* and *it* and ~~gone~~"),
            ("`code` and ``a`b``", "`code` and ``a`b``"),
            (
                "snake_case_name and 2 * 3 * 4",
                "snake\\_case\\_name and 2 \\* 3 \\* 4",
            ),
            ("mcp__taji__tree_read", "mcp\\_\\_taji\\_\\_tree\\_read"),
            (
                "see https://x.y/a_b_c and a_b",
                "see https://x.y/a_b_c and a\\_b",
            ),
            (
                "[Taji](https://example.org) and ![img](https://x.y/i_1.png)",
                "[Taji](https://example.org) and [img](https://x.y/i_1.png)",
            ),
            ("# h1\n### h3\n#### h4 ##", "# h1\n### h3\n**h4**"),
            ("- one\n* two\n  + three", "- one\n- two\n  - three"),
            ("---", "───"),
            ("\\*not italic\\* \\# \\\\", "\\*not italic\\* # \\\\"),
            (
                "```rust\nlet **x** = 1;\n```\nafter",
                "```rust\nlet **x** = 1;\n```\nafter",
            ),
            (
                "| a | b |\n|---|---|\n| 1 | 2 |",
                "```\n| a | b |\n|---|---|\n| 1 | 2 |\n```",
            ),
            ("a | b and `x|y`", "a \\| b and `x|y`"),
            ("> quoted **bold**", "> quoted **bold**"),
            ("1. first\n2. second", "1. first\n2. second"),
            (
                "unclosed **bold and `tick",
                "unclosed \\*\\*bold and \\`tick",
            ),
        ] {
            assert_eq!(render(md, Markup::Discord), discord, "{md}");
        }
    }

    #[test]
    fn markdown_becomes_plain_text() {
        for (md, plain) in [
            (
                "**bold** and __bold__ and *it* and _it_ and ~~gone~~",
                "bold and bold and it and it and gone",
            ),
            ("`code` and ``a`b``", "code and a`b"),
            ("# AAPL ##", "AAPL"),
            ("- one\n* two\n  + three", "• one\n• two\n  • three"),
            (
                "[Taji](https://example.org) and [https://x.y](https://x.y)",
                "Taji (https://example.org) and https://x.y",
            ),
            ("---", "───"),
            ("\\*not italic\\* \\#", "*not italic* #"),
            (
                "```rust\nlet **x** = 1;\n```\nafter",
                "let **x** = 1;\nafter",
            ),
            (
                "| a | b |\n|---|---|\n| 1 | 2 |",
                "| a | b |\n|---|---|\n| 1 | 2 |",
            ),
            (
                "unclosed **bold and snake_case",
                "unclosed **bold and snake_case",
            ),
        ] {
            assert_eq!(render(md, Markup::Plain), plain, "{md}");
        }
    }

    #[test]
    fn markdown_is_not_scanned() {
        let md = "**b** snake_case | x";
        assert_eq!(render(md, Markup::Markdown), md);
    }

    #[test]
    fn a_table_is_fenced() {
        let table = "| a | b |\n|---|---|\n| 1 | 2 |";
        assert_eq!(
            to_whatsapp(&format!("before\n{table}\nafter")),
            format!("before\n```\n{table}\n```\nafter")
        );
        assert_eq!(to_whatsapp("a | b\n| lone"), "a | b\n| lone");
    }

    #[test]
    fn code_and_fence_hold_any_text() {
        assert_eq!(code("ls"), "`ls`");
        assert_eq!(code("a`b"), "``a`b``");
        assert_eq!(code("`a"), "`` `a ``");
        assert_eq!(
            to_whatsapp(&fence("echo ```\nok")),
            "```\necho ```\nok\n```"
        );
        assert_eq!(to_whatsapp(&fence("a\n```\nb")), "```\na\n    ```\nb\n```");
        assert_eq!(render(&code("a`b"), Markup::Plain), "a`b");
    }

    #[test]
    fn chunks_hold_the_limit_and_cut_at_a_newline_then_a_space() {
        assert!(chunk("", 10).is_empty());
        assert_eq!(chunk("short", 10), ["short"]);
        assert_eq!(
            chunk("aaaa bbbb\ncccc dddd", 12),
            ["aaaa bbbb", "cccc dddd"]
        );
        assert_eq!(chunk("aaaa bbbb cccc", 12), ["aaaa bbbb", "cccc"]);
        assert_eq!(chunk("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(chunk("ééééé", 2), ["éé", "éé", "é"]);
        let long = "word ".repeat(2000);
        assert!(
            chunk(&long, TEXT_LIMIT)
                .iter()
                .all(|c| c.chars().count() <= TEXT_LIMIT)
        );
    }

    #[test]
    fn a_fence_cut_by_the_limit_is_closed_and_reopened() {
        let text = "intro\n```rust\naaaa\nbbbb\ncccc\ndddd\n```\nafter";
        let pieces = chunk(text, 24);
        assert_eq!(
            pieces,
            [
                "intro\n```rust\naaaa\n```",
                "```rust\nbbbb\ncccc\n```",
                "```rust\ndddd\n```\nafter"
            ]
        );
        assert!(pieces.iter().all(|p| p.chars().count() <= 24));
    }
}
