use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use swc_common::errors::{DiagnosticBuilder, Emitter, Handler};
use swc_common::sync::Lrc;
use swc_common::{SourceMap, Span};
use swc_ts_fast_strip::{Mode, Options, operate};

/// `line` and `column` are 1-based, `column` in characters; line 0 means no position.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct Diagnostic {
    /// The line of the fault, 1-based; 0 is no position.
    pub line: u32,
    /// The column of the fault, 1-based, in characters.
    pub column: u32,
    /// What the stripper found wrong.
    pub message: String,
}

type Found = Arc<Mutex<Vec<(Option<Span>, String)>>>;

struct Collect {
    spans: Found,
}

impl Emitter for Collect {
    fn emit(&mut self, db: &mut DiagnosticBuilder<'_>) {
        let found = (db.span.primary_span(), db.message());
        self.spans.lock().unwrap().push(found);
    }
}

/// Blanks the types with whitespace, so every remaining token keeps its line and column.
/// Never type-checks.
pub fn strip(file: &str, source: &str) -> Result<String, Vec<Diagnostic>> {
    let cm: Lrc<SourceMap> = Default::default();
    let found = Arc::new(Mutex::new(Vec::new()));
    let handler = Handler::with_emitter(
        true,
        false,
        Box::new(Collect {
            spans: found.clone(),
        }),
    );
    let options = Options {
        module: Some(true),
        filename: Some(file.into()),
        mode: Mode::StripOnly,
        source_map: false,
        ..Default::default()
    };
    let ran = catch_unwind(AssertUnwindSafe(|| {
        operate(&cm, &handler, source.to_owned(), options)
    }));
    let message = match ran {
        Ok(Ok(out)) => return Ok(out.code),
        Ok(Err(e)) => e.message,
        Err(_) => "the TypeScript stripper crashed on this source".to_owned(),
    };
    let mut diagnostics: Vec<Diagnostic> = found
        .lock()
        .unwrap()
        .iter()
        .map(|(span, message)| {
            let (line, column) = span.map_or((0, 0), |s| position(&cm, s));
            Diagnostic {
                line,
                column,
                message: message.clone(),
            }
        })
        .collect();
    if diagnostics.is_empty() {
        diagnostics.push(Diagnostic {
            line: 0,
            column: 0,
            message,
        });
    }
    Err(diagnostics)
}

fn position(cm: &SourceMap, span: Span) -> (u32, u32) {
    if span.is_dummy() {
        return (0, 0);
    }
    cm.try_lookup_char_pos(span.lo)
        .map_or((0, 0), |loc| (loc.line as u32, loc.col.0 as u32 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos_of(src: &str, needle: &str) -> (usize, usize) {
        let at = src.find(needle).unwrap();
        let before = &src[..at];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        (line, column)
    }

    #[test]
    fn types_blank_and_positions_stay() {
        let src = "import { a } from \"@taji/indicators\";\n\
interface P { n: number }\n\
type T<U> = U[];\n\
export function f<U>(x: U, p: P | null): number {\n\
  const y = (x as unknown as number)!;\n\
  const z = { k: 1 } satisfies { k: number };\n\
  return y + z.k + p!.n;\n\
}\n";
        let out = strip("a.ts", src).unwrap();
        assert_eq!(out.lines().count(), src.lines().count());
        assert_eq!(pos_of(&out, "return"), pos_of(src, "return"));
        assert!(!out.contains("interface") && !out.contains("satisfies"));
        assert!(out.contains("import { a } from \"@taji/indicators\";"));
    }

    #[test]
    fn non_ascii_keeps_columns() {
        let src = "function f() { const é: string = \"日本\"; return é; }";
        let out = strip("a.ts", src).unwrap();
        assert_eq!(pos_of(&out, "return"), pos_of(src, "return"));
        let err = strip("a.ts", "const é = \"日本\"; let = ;").unwrap_err();
        assert_eq!((err[0].line, err[0].column), (1, 23));
    }

    #[test]
    fn enum_is_refused_at_its_position() {
        let err = strip("a.ts", "enum E { A }").unwrap_err();
        assert_eq!(err.len(), 1);
        assert_eq!((err[0].line, err[0].column), (1, 1));
        assert!(err[0].message.contains("enum"), "{}", err[0].message);
    }

    #[test]
    fn namespace_and_parameter_property_are_refused() {
        assert!(strip("a.ts", "namespace N { export const a = 1 }").is_err());
        assert!(strip("a.ts", "class C { constructor(private x: number) {} }").is_err());
    }

    #[test]
    fn syntax_error_has_line_and_column() {
        let err = strip("a.ts", "const a = 1;\nlet = ;").unwrap_err();
        assert_eq!(err[0].line, 2);
        assert!(err[0].column >= 1, "{err:?}");
    }

    #[test]
    fn type_imports_vanish_value_imports_stay() {
        let out = strip(
            "a.ts",
            "import type { X } from \"y\";\nimport { a } from \"@taji/indicators\";\n",
        )
        .unwrap();
        assert!(!out.contains("\"y\""));
        assert!(out.contains("import { a } from \"@taji/indicators\";"));
    }

    #[test]
    fn empty_source_is_empty() {
        assert_eq!(strip("a.ts", ""), Ok(String::new()));
    }
}
