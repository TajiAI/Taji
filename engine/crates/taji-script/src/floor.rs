//! The floor of source refusals (M7i decision 16): before rustc runs, a name that reads a file or a
//! variable at compile time is refused wherever it stands as an identifier, raw or not. The scan
//! lexes as rustc does, so a comment, a string, a char literal or a shebang line neither hides a
//! name nor makes one. A character that is not ASCII is refused outside a comment or a literal,
//! since rustc's identifier classes (XID) are not the scan's, and so is a frontmatter block, since
//! a quote inside one would hide what follows from the scan.

use crate::rustc::Diagnostic;

const NAMES: [&str; 7] = [
    "include_str",
    "include_bytes",
    "include",
    "env",
    "option_env",
    "path",
    "debugger_visualizer",
];

/// Every identifier of `source` named in [`NAMES`] and every character that is not ASCII outside a
/// comment or a literal, at its line and column; a frontmatter block's `---` alone when the source
/// opens with one.
pub(crate) fn refused(source: &str) -> Vec<Diagnostic> {
    let mut lex = Lexer {
        chars: source.chars().collect(),
        at: 0,
        line: 1,
        column: 1,
    };
    lex.shebang();
    if let Some(at) = lex.frontmatter() {
        return vec![at];
    }
    let mut found = Vec::new();
    while let Some(c) = lex.peek(0) {
        let (line, column) = (lex.line, lex.column);
        match c {
            '/' if lex.peek(1) == Some('/') => lex.line_comment(),
            '/' if lex.peek(1) == Some('*') => lex.block_comment(),
            '"' => lex.quoted(),
            '\'' => lex.lifetime_or_char(),
            c if !c.is_ascii() => {
                found.push(Diagnostic {
                    line,
                    column,
                    message: format!(
                        "`{c}` (U+{:04X}) is not ASCII: Taji refuses such a character outside a comment or a literal, since it can hide a name that reads a file at compile time (write the code in ASCII)",
                        u32::from(c)
                    ),
                });
                lex.bump();
            }
            c if c.is_ascii_digit() => lex.number(),
            c if is_ident_start(c) => {
                let word = lex.word();
                let name = match (word.as_str(), lex.peek(0)) {
                    ("b" | "c", Some('"')) => {
                        lex.quoted();
                        continue;
                    }
                    ("b", Some('\'')) => {
                        lex.bump();
                        lex.single_quoted();
                        continue;
                    }
                    ("r" | "br" | "cr", Some('"' | '#')) if lex.raw_quoted() => continue,
                    // `r#name` and `k#name` are each one token: no raw string opens inside one.
                    ("r" | "k", Some('#')) if lex.peek(1).is_some_and(is_ident_start) => {
                        lex.bump();
                        lex.word()
                    }
                    _ => word,
                };
                if NAMES.contains(&name.as_str()) {
                    found.push(Diagnostic {
                        line,
                        column,
                        message: format!(
                            "`{name}` can read a file at compile time, so Taji refuses the name anywhere (rename a variable that has it): an indicator reads only what Taji feeds it"
                        ),
                    });
                }
            }
            _ => {
                lex.bump();
            }
        }
    }
    found
}

/// rustc's identifiers are XID; past ASCII the scan refuses instead of classifying.
fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

/// rustc_lexer's `is_whitespace`: Pattern_White_Space.
fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{B}'
            | '\u{C}'
            | '\r'
            | ' '
            | '\u{85}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
    line: u32,
    column: u32,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.at += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    /// Whether it bumped any.
    fn bump_while(&mut self, keep: impl Fn(char) -> bool) -> bool {
        let start = self.at;
        while self.peek(0).is_some_and(&keep) {
            self.bump();
        }
        self.at > start
    }

    fn word(&mut self) -> String {
        let start = self.at;
        self.bump_while(is_ident_continue);
        self.chars[start..self.at].iter().collect()
    }

    /// rustc_lexer's `strip_shebang`: a first line starting `#!` is not code unless the next
    /// token, past whitespace and comments that are not doc comments, is `[`.
    fn shebang(&mut self) {
        if self.peek(0) != Some('#') || self.peek(1) != Some('!') {
            return;
        }
        let start = (self.at, self.line, self.column);
        self.bump();
        self.bump();
        let code = loop {
            match (self.peek(0), self.peek(1), self.peek(2), self.peek(3)) {
                (Some(c), ..) if is_whitespace(c) => {
                    self.bump();
                }
                (Some('/'), Some('/'), third, fourth)
                    if third != Some('!') && (third != Some('/') || fourth == Some('/')) =>
                {
                    self.line_comment()
                }
                (Some('/'), Some('*'), third, fourth)
                    if third != Some('!')
                        && (third != Some('*') || matches!(fourth, Some('*' | '/'))) =>
                {
                    self.block_comment()
                }
                (next, ..) => break next == Some('['),
            }
        };
        (self.at, self.line, self.column) = start;
        if !code {
            self.line_comment();
        }
    }

    /// rustc_lexer's frontmatter: past the shebang, a first token of `---` after any whitespace
    /// opens a block the scan cannot lex as rustc does, so the source is refused at the `---`.
    fn frontmatter(&mut self) -> Option<Diagnostic> {
        let ahead = (0..)
            .take_while(|&i| self.peek(i).is_some_and(is_whitespace))
            .count();
        if (ahead..ahead + 3).any(|i| self.peek(i) != Some('-')) {
            return None;
        }
        for _ in 0..ahead {
            self.bump();
        }
        Some(Diagnostic {
            line: self.line,
            column: self.column,
            message: "`---` first in the source opens a frontmatter block: Taji refuses one, since what it holds can hide a name that reads a file at compile time (delete the block)".to_owned(),
        })
    }

    fn line_comment(&mut self) {
        self.bump_while(|c| c != '\n');
    }

    /// rustc_lexer's `eat_literal_suffix`, after a terminated literal: `"x"r` ends at the `r`, so
    /// a `#"` after it opens no raw string.
    fn suffix(&mut self) {
        if self.peek(0).is_some_and(is_ident_start) {
            self.word();
        }
    }

    /// rustc_lexer's `number`, from its first digit, and its suffix: `1e+r` is one literal.
    fn number(&mut self) {
        let decimal = |c: char| c.is_ascii_digit() || c == '_';
        if self.bump() == Some('0') {
            match self.peek(0) {
                Some(base @ ('b' | 'o' | 'x')) => {
                    self.bump();
                    let digits = if base == 'x' {
                        self.bump_while(|c| c.is_ascii_hexdigit() || c == '_')
                    } else {
                        self.bump_while(decimal)
                    };
                    if !digits {
                        return self.suffix();
                    }
                }
                Some('0'..='9' | '_') => {
                    self.bump_while(decimal);
                }
                Some('.' | 'e' | 'E') => {}
                _ => return self.suffix(),
            }
        } else {
            self.bump_while(decimal);
        }
        let exponent = |lex: &mut Self| {
            lex.bump();
            if matches!(lex.peek(0), Some('-' | '+')) {
                lex.bump();
            }
            lex.bump_while(decimal);
        };
        match self.peek(0) {
            Some('.') if self.peek(1) != Some('.') && !self.peek(1).is_some_and(is_ident_start) => {
                self.bump();
                if self.peek(0).is_some_and(|c| c.is_ascii_digit()) {
                    self.bump_while(decimal);
                    if matches!(self.peek(0), Some('e' | 'E')) {
                        exponent(self);
                    }
                }
            }
            Some('e' | 'E') => exponent(self),
            _ => {}
        }
        self.suffix();
    }

    /// Block comments nest: `/* /* */ include_str */` is one comment.
    fn block_comment(&mut self) {
        let mut depth = 0u32;
        while let Some(c) = self.bump() {
            match (c, self.peek(0)) {
                ('/', Some('*')) => {
                    self.bump();
                    depth += 1;
                }
                ('*', Some('/')) => {
                    self.bump();
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    /// From the opening `"` past the closing one and its suffix; a `\` escapes the next character.
    fn quoted(&mut self) {
        self.bump();
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    self.bump();
                }
                '"' => return self.suffix(),
                _ => {}
            }
        }
    }

    /// At the `#`s or `"` after a raw prefix: past `#…"…"#…` and its suffix when it is a raw
    /// string, else nothing consumed.
    fn raw_quoted(&mut self) -> bool {
        let hashes = (0..).take_while(|&i| self.peek(i) == Some('#')).count();
        if self.peek(hashes) != Some('"') {
            return false;
        }
        for _ in 0..=hashes {
            self.bump();
        }
        while let Some(c) = self.bump() {
            if c == '"' && (0..hashes).all(|i| self.peek(i) == Some('#')) {
                for _ in 0..hashes {
                    self.bump();
                }
                self.suffix();
                return true;
            }
        }
        true
    }

    /// rustc_lexer's `lifetime_or_char`: after the `'`, an identifier start or a digit not
    /// followed by `'` is a lifetime, or a char literal when a `'` closes its name (`'ab'`);
    /// anything else begins a char literal.
    fn lifetime_or_char(&mut self) {
        self.bump();
        match self.peek(0) {
            _ if self.peek(1) == Some('\'') => self.single_quoted(),
            // Whether it starts a lifetime is XID's call; the scan refuses the character instead.
            Some(c) if !c.is_ascii() => {}
            Some('r') if self.peek(1) == Some('#') && self.peek(2).is_some_and(is_ident_start) => {
                self.bump();
                self.bump();
                self.word();
            }
            Some(c) if is_ident_start(c) || c.is_ascii_digit() => {
                self.bump();
                self.word();
                if self.peek(0) == Some('\'') {
                    self.bump();
                }
            }
            _ => self.single_quoted(),
        }
    }

    /// rustc_lexer's `single_quoted_string`, after the `'`: up to the closing `'`, or to a `/`, a
    /// newline not followed by `'`, or the end, where rustc stops an unterminated literal.
    fn single_quoted(&mut self) {
        if self.peek(1) == Some('\'') && self.peek(0) != Some('\\') {
            self.bump();
            self.bump();
            return self.suffix();
        }
        loop {
            match self.peek(0) {
                Some('\'') => {
                    self.bump();
                    return self.suffix();
                }
                Some('/') | None => return,
                Some('\n') if self.peek(1) != Some('\'') => return,
                Some('\\') => {
                    self.bump();
                    self.bump();
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::refused;

    /// `(line, column, name)` of each refusal.
    fn at(source: &str) -> Vec<(u32, u32, String)> {
        refused(source)
            .into_iter()
            .map(|d| {
                (
                    d.line,
                    d.column,
                    d.message.split('`').nth(1).unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    fn one(line: u32, column: u32, name: &str) -> Vec<(u32, u32, String)> {
        vec![(line, column, name.to_owned())]
    }

    #[test]
    fn each_name_is_refused_where_it_stands_and_passes_in_comments_literals_and_longer_names() {
        let source = "fn f() {
    let a = include_str!(\"x\");
    let b = include_bytes!(\"x\");
    include!(\"x\");
    let c = env!(\"HOME\");
    let d = option_env!(\"HOME\");
}
#[path = \"x\"]
mod m;
";
        let found = at(source);
        let want: Vec<(u32, u32, String)> = [
            (2, 13, "include_str"),
            (3, 13, "include_bytes"),
            (4, 5, "include"),
            (5, 13, "env"),
            (6, 13, "option_env"),
            (8, 3, "path"),
        ]
        .into_iter()
        .map(|(l, c, n)| (l, c, n.to_owned()))
        .collect();
        assert_eq!(found, want);
        for (case, source, column, name) in [
            (
                "a renaming use, at the use",
                "use core::include_str as inc;\nfn f() { inc!(\"x\"); }\n",
                11,
                "include_str",
            ),
            (
                "an inner attribute",
                "#![debugger_visualizer(gdb_script_file = \"x\")]\n",
                4,
                "debugger_visualizer",
            ),
        ] {
            assert_eq!(at(source), one(1, column, name), "{case}");
        }
        for name in [
            "include_str",
            "include_bytes",
            "env",
            "option_env",
            "path",
            "include",
        ] {
            let source = format!("fn f() {{ r#{name}!(\"x\"); }}\n");
            assert_eq!(at(&source), one(1, 10, name), "{source}");
        }
        for (call, column) in [
            ("include_str ! (\"/etc/passwd\")", 1),
            ("include_str\n!\n(\"/etc/passwd\")", 1),
            ("include_str/* c */!(\"/etc/passwd\")", 1),
            ("include_str\t!(\"/etc/passwd\")", 1),
            ("::core::include_str!(\"/etc/passwd\")", 9),
            ("core :: include_str ! (\"/etc/passwd\")", 9),
        ] {
            assert_eq!(at(call), one(1, column, "include_str"), "{call}");
        }
        let found = refused("#[r#path = \"x\"]\nmod m;\n");
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].message,
            "`path` can read a file at compile time, so Taji refuses the name anywhere (rename a variable that has it): an indicator reads only what Taji feeds it"
        );

        let passes = "//! env
// include_str!(\"x\")
/* /* */ include_str */
/* path */ /* /* env */ option_env */
/// path
fn f() {
    let a = \"include_str!(\\\"x\\\") path\";
    let b = r#\"path \" env\"#;
    let c = b\"include\";
    let d = br##\"option_env \"# path\"##;
    let e = c\"path\";
    let g = cr#\"env\"#;
    let h = 'p';
    let paths = 1;
    let environment = 2;
    let include_strs = paths.path_len;
}
";
        assert_eq!(at(passes), vec![]);

        // A block comment nests, and ends where rustc ends it.
        for hidden in [
            "/* /* */ include_str!(\"x\") */ fn f() {}\n",
            "/*/ include_str */ fn f() {}\n",
        ] {
            assert_eq!(at(hidden), vec![], "{hidden}");
        }
        for (source, column, name) in [
            ("/* /* */ */ include_str!(\"x\");\n", 13, "include_str"),
            ("/**/ env!(\"x\");\n", 6, "env"),
            ("/* \" */ include_str!(\"x\");\n", 9, "include_str"),
        ] {
            assert_eq!(at(source), one(1, column, name), "{source}");
        }
    }

    #[test]
    fn every_spelling_of_path_is_refused_at_path() {
        let cases: [(&str, u32, u32); 7] = [
            ("#[cfg_attr(all(), path = \"x\")]\nmod m;\n", 1, 19),
            (
                "macro_rules! m {
    ($a:ident) => {
        #[$a = \"x\"]
        mod k;
    };
}
m!(path);
",
                7,
                4,
            ),
            ("# [path = \"x\"]\nmod m;\n", 1, 4),
            ("#[ path = \"x\"]\nmod m;\n", 1, 4),
            (
                "#[cfg_attr(all(), cfg_attr(all(), path = \"x\"))]\nmod m;\n",
                1,
                35,
            ),
            (
                "macro_rules! m {
    ($($t:tt)*) => { $($t)* };
}
m! {
    #[cfg_attr(all(), path = \"x\")]
    mod k;
}
",
                5,
                23,
            ),
            ("#[r#path = \"x\"]\nmod m;\n", 1, 3),
        ];
        for (source, line, column) in cases {
            assert_eq!(at(source), one(line, column, "path"), "{source}");
        }
    }

    /// What rustc strips or reads before the first token: a shebang line is skipped, a frontmatter block refused.
    #[test]
    fn a_shebang_line_is_skipped_as_rustc_skips_it_and_a_frontmatter_block_is_refused() {
        for source in [
            "#!x\"\nconst S: &str = include_str!(\"x\");\n",
            "#!x/*\nconst S: &str = include_str!(\"x\");\n",
        ] {
            assert_eq!(at(source), one(2, 17, "include_str"), "{source}");
        }
        // Past whitespace and a comment that is not a doc comment, `[` makes line 1 code.
        assert_eq!(
            at("#! /* c */ // c\n[path = \"x\"]\nmod m;\n"),
            one(2, 2, "path")
        );
        assert_eq!(at("#!/usr/bin/env path\n"), vec![]);

        assert_eq!(
            at("---\n\"\n---\n#[path = \"x\"] mod k;\n"),
            one(1, 1, "---")
        );
        assert_eq!(
            at("#!/usr/bin/env x\n \n\t---\n\"\n---\n#[path = \"x\"] mod k;\n"),
            one(3, 2, "---")
        );
        assert_eq!(
            refused("---\n---\n")[0].message,
            "`---` first in the source opens a frontmatter block: Taji refuses one, since what it holds can hide a name that reads a file at compile time (delete the block)"
        );
        // Past a comment or another token, `---` is three minus signs.
        assert_eq!(at("// c\n---\nfn f() {}\n"), vec![]);
        assert_eq!(at("fn f() { let _ = 1 --- 2; }\n"), vec![]);

        assert_eq!(
            at("#!/usr/bin/env run\nfn f() { env!(\"x\"); }\n"),
            one(2, 10, "env")
        );
        for (source, refusals) in [
            ("#![allow(unused)]\nfn f() { env!(\"x\"); }\n", 1),
            ("#!/x\n---\nenv!(\"x\");\n---\nfn f() {}\n", 1),
            ("---\n\"\n---\nenv!(\"x\");\n", 1),
            // A leading BOM is refused itself, never a way to hide a name.
            ("\u{FEFF}#!/x\nfn f() { env!(\"x\"); }\n", 2),
        ] {
            assert_eq!(at(source).len(), refusals, "{source}");
        }
    }

    #[test]
    fn a_character_that_is_not_ascii_is_refused_outside_comments_and_literals() {
        for mark in ['\u{B7}', '\u{300}'] {
            let source = format!(
                "macro_rules! m {{ ($($t:tt)*) => {{}} }}\nm!(x{mark}r#\"\");\npub const S: &str = include_str!(\"x\"); // \"#\n"
            );
            assert_eq!(at(&source), one(2, 5, &mark.to_string()), "{source}");
        }
        assert_eq!(
            at("#[cfg_attr(all(), \u{24B6}path = \"x\")] mod m;\n"),
            vec![(1, 19, "\u{24B6}".to_owned()), (1, 20, "path".to_owned())]
        );
        assert_eq!(
            at("fn f<'\u{E9}>() {} #[path = \"x\"] mod m;\n"),
            vec![(1, 7, "\u{E9}".to_owned()), (1, 17, "path".to_owned())]
        );
        assert_eq!(
            at("\u{FEFF}#!x\"\nconst S: &str = include_str!(\"x\");\n"),
            one(1, 1, "\u{FEFF}")
        );
        assert_eq!(
            refused("let x\u{B7} = 1;\n")[0].message,
            "`\u{B7}` (U+00B7) is not ASCII: Taji refuses such a character outside a comment or a literal, since it can hide a name that reads a file at compile time (write the code in ASCII)"
        );
        assert_eq!(
            at("// \u{E9}\n/* \u{24B6} */ fn f() { let s = \"\u{B7}\"; let c = '\u{E9}'; }\n"),
            vec![]
        );
        // Cyrillic `\u{435}` stands in for Latin `e`.
        for (source, refusals) in [
            ("fn f() { \u{435}nv!(\"x\"); }\n", 1),
            ("fn f() { env\u{200B}!(\"x\"); }\n", 2),
            ("fn f() { r#\u{435}nv!(\"x\"); }\n", 1),
            ("fn f() { include_str\u{FF01}(\"x\"); }\n", 2),
        ] {
            assert_eq!(at(source).len(), refusals, "{source}");
        }
    }

    /// Whether a `'` opens a lifetime or a char literal, what suffix a literal takes, and where a raw identifier or a
    /// forced keyword ends, is as rustc decides, so no name after one is hidden.
    #[test]
    fn a_lifetime_or_literal_ends_where_rustc_ends_it() {
        for (case, source, line, column, name) in [
            (
                "a name between two lifetimes",
                "fn f<'a>(x: &'a str) -> &'a str {
    let _ = include_str!(\"x\");
    x
}
fn g<'b>() {}
",
                2,
                13,
                "include_str",
            ),
            (
                "a blank and a letter in quotes",
                "pub fn f() { let _c = ' x'\\\\ ; } #[path = \"x\"] mod leak;\n",
                1,
                36,
                "path",
            ),
            (
                "two letters in quotes, then backslashes",
                "pub fn f() { let _c = 'ab'\\\\ ; } #[path = \"x\"] mod leak;\n",
                1,
                36,
                "path",
            ),
            (
                "two letters in quotes",
                "pub fn f() { let _c = 'ab'; } #[path = \"x\"] mod leak;\n",
                1,
                33,
                "path",
            ),
            (
                "a double quote second in a byte literal",
                "pub const B: u8 = b'x\"';\n#[path = \"x\"] mod leak; // \"\n",
                2,
                3,
                "path",
            ),
            (
                "escapes",
                "const C: [char; 2] = ['\\'', '\\u{41}']; #[path = \"x\"] mod leak;\n",
                1,
                42,
                "path",
            ),
            (
                "a double quote in a char literal",
                "let q = '\"';\nlet _ = env!(\"HOME\");\n",
                2,
                9,
                "env",
            ),
            (
                "a double quote in a byte literal",
                "let q = b'\"';\nlet _ = env!(\"HOME\");\n",
                2,
                9,
                "env",
            ),
            (
                "a raw string",
                "let _ = r#\"a\"# ; env!(\"x\");\n",
                1,
                18,
                "env",
            ),
            (
                "a forced keyword, then a string",
                "macro_rules! m { ($($t:tt)*) => {} }\nm!(k#r#\" \"); const S: &str = include_str!(\"x\"); // \"#\n",
                2,
                30,
                "include_str",
            ),
            (
                "a raw string holding a shorter end",
                "let _ = r##\"a\"#\"## ; env!(\"x\");\n",
                1,
                22,
                "env",
            ),
        ] {
            assert_eq!(at(source), one(line, column, name), "{case}");
        }
        for hidden in [
            "r#\"include_str\"#",
            "br##\"env\"##",
            "cr#\"path\"#",
            "r\"env\"",
            "r##\"a \"# env \"##",
        ] {
            let source = format!("fn f() {{ let _ = {hidden}; }}\n");
            assert_eq!(at(&source), vec![], "{source}");
        }
        for lit in [
            "b'x'", "'a'", "'\\''", "b'\\''", "'\\\\'", "b'\\\\'", "'\"'",
        ] {
            let source = format!("let _ = {lit}; env!(\"x\");\n");
            let column = 11 + lit.chars().count() as u32;
            assert_eq!(at(&source), one(1, column, "env"), "{source}");
        }
        let suffixed = |literal: &str| {
            format!(
                "macro_rules! m {{ ($($t:tt)*) => {{}} }}\nm!({literal}#\" \");\nconst S: &str = include_str!(\"x\"); // \"#\n"
            )
        };
        for literal in [
            "\"x\"r",
            "b\"x\"r",
            "c\"x\"r",
            "r\"x\"r",
            "br#\"x\"#r",
            "'a'r",
            "b'a'r",
            "1e+r",
            "1.5E-r",
            "0x1r",
        ] {
            let source = suffixed(literal);
            assert_eq!(at(&source), one(3, 17, "include_str"), "{source}");
        }
        // A `'` closing a lifetime's name makes a char literal with no suffix: `r#"` opens a raw string.
        assert_eq!(at(&suffixed("'ab'r")), vec![]);
    }
}
