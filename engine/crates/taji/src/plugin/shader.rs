//! A layer's shader: the whole WGSL module the window compiles, generated
//! from the layer and its product (a prelude of structs and a wrapper the
//! host calls) around the plugin's `fn shade`, and held to the proposal's
//! 2.8 rules by naga before any window sees it.

use naga::front::wgsl::{ParseError, parse_str};
use naga::keywords::wgsl::RESERVED;
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{Block, Expression, Function, Module, Span, Statement, TypeInner, VectorSize};
use serde::Serialize;
use taji_plugin::{ColumnType, ProductDecl, UiLayer, WordType};

/// What the window compiles: `wgslFn(wrapper, [wgsl(module)])`; `row` its per-instance fields, `style` its uniforms.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShaderModule {
    pub wrapper: String,
    pub module: String,
    pub row: Vec<String>,
    pub style: Vec<String>,
}

pub const MAX_FUNCTIONS: usize = 16;
pub const MAX_EXPRESSIONS: usize = 2_000;
/// WebGPU binds 16 vertex attributes: position, uv, rectColour, rectSpan and three's four instanceMatrix columns leave 8 `vec4` groups, holding `t` and 31 row fields.
pub const MAX_ROW_FIELDS: usize = 31;

const WRAPPER: &str = "layer_shade";
const LOOPS: &str = "loops are not allowed: the cost of a layer shader must be static. Unroll it, or compute the value in the backend and serve it as a column.";
const HOST_OWNS: &str = "the host owns bindings, entry points and directives: write fn shade only.";
const ALONE: &str = "a layer shader reads its ShadeIn alone: no texture, atomic or barrier.";
const RECURSION: &str = "functions cannot call themselves, directly or through other functions: unroll the recursion into straight-line code.";

/// The longest shader source taken: far above `MAX_EXPRESSIONS` worth of WGSL.
pub const MAX_SOURCE: usize = 64 * 1024;
/// naga parses an expression chain by recursion, which overflows a default thread's stack at a few hundred terms; this holds `MAX_SOURCE`'s longest chain.
const STACK: usize = 256 * 1024 * 1024;

/// The layer's module from its shader `source`, held to 2.8's rules; Err the sentence, led by `line N: ` where it has one.
pub fn module(
    layer: &UiLayer,
    product: &ProductDecl,
    source: &str,
) -> Result<ShaderModule, String> {
    if source.len() > MAX_SOURCE {
        return Err(format!(
            "the shader is {} bytes (cap {MAX_SOURCE}): shorten it, or compute the value in the backend and serve it as a column.",
            source.len()
        ));
    }
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(s, || generate(layer, product, source))
            .map_err(|e| format!("the shader check could not start: {e}"))?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

fn generate(layer: &UiLayer, product: &ProductDecl, source: &str) -> Result<ShaderModule, String> {
    let row: Vec<String> = (product.columns.iter())
        .filter(|c| !c.nullable && c.name != "ts_utc" && c.name != "ts_ms")
        .filter(|c| {
            !matches!(
                c.r#type,
                ColumnType::String | ColumnType::Bool | ColumnType::Date
            )
        })
        .map(|c| c.name.clone())
        .collect();
    if row.is_empty() {
        return Err(format!(
            "product `{}` has no non-nullable number column for a shader to read: add one, or drop `shader`",
            product.name
        ));
    }
    if row.len() > MAX_ROW_FIELDS {
        return Err(format!(
            "too many row fields: {} (cap {MAX_ROW_FIELDS}): a shader reads every non-nullable number column of its product, at most {MAX_ROW_FIELDS}: serve the shaded layer a product with fewer, or combine columns in the backend.",
            row.len()
        ));
    }
    let style: Vec<String> = std::iter::once("opacity".to_owned())
        .chain(
            (layer.style.iter())
                .filter(|w| w.name != "opacity" && w.r#type != WordType::String)
                .map(|w| w.name.clone()),
        )
        .collect();
    for (kind, name) in
        (row.iter().map(|n| ("column", n))).chain(style.iter().map(|n| ("style word", n)))
    {
        if RESERVED.contains(&name.as_str()) {
            return Err(format!(
                "{kind} `{name}` is a WGSL keyword: rename it to shade this layer"
            ));
        }
        if name.starts_with("__") {
            return Err(format!(
                "{kind} `{name}` starts with __, which WGSL reserves: rename it to shade this layer"
            ));
        }
    }
    let prelude = prelude(&row, &style);
    let wrapper = wrapper(&row, &style);

    let a = format!("{source}\n{prelude}{wrapper}");
    let parsed = parse_str(&a).map_err(|e| parse_refusal(&e, &a, source, &prelude))?;
    // WGSL directives must lead the module, so only a directive parses first but not after the prelude.
    if parse_str(&format!("{prelude}{wrapper}\n{source}")).is_err() {
        return Err(HOST_OWNS.into());
    }
    rules(&parsed, source)?;
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&parsed)
        .map_err(|e| {
            let mut why = e.to_string();
            let mut cause = std::error::Error::source(&e);
            while let Some(c) = cause {
                why = format!("{why}: {c}");
                cause = c.source();
            }
            placed(e.location(&a).map(|l| l.offset as usize), &a, source, &why)
        })?;
    Ok(ShaderModule {
        wrapper,
        module: format!("{prelude}{source}"),
        row,
        style,
    })
}

fn prelude(row: &[String], style: &[String]) -> String {
    let fields = |names: &[String], ty: &str| {
        (names.iter())
            .map(|n| format!("{n}: {ty}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "struct Row {{ {} }}\n\
         struct Style {{ {} }}\n\
         struct Tokens {{ up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f }}\n\
         struct ShadeIn {{ row: Row, style: Style, tokens: Tokens, uv: vec2f, size_px: vec2f, t: f32, base: vec4f }}\n",
        fields(row, "f32"),
        fields(style, "f32"),
    )
}

fn wrapper(row: &[String], style: &[String]) -> String {
    let r: Vec<String> = row.iter().map(|n| format!("r_{n}")).collect();
    let s: Vec<String> = style.iter().map(|n| format!("s_{n}")).collect();
    let params: Vec<String> = (r.iter().chain(&s))
        .map(|p| format!("{p}: f32, "))
        .collect();
    format!(
        "fn {WRAPPER}({}quv: vec2f, size_px: vec2f, t: f32, base: vec4f, up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f) -> vec4f \
         {{ return shade(ShadeIn(Row({}), Style({}), Tokens(up, down, ink, accent, muted), quv, size_px, t, base)); }}\n",
        params.concat(),
        r.join(", "),
        s.join(", "),
    )
}

/// `why` at byte `at` of the generated text `a`, which opens with `source`.
fn placed(at: Option<usize>, a: &str, source: &str, why: &str) -> String {
    match at {
        Some(at) if at < source.len() => format!("line {}: {why}", line(a, at)),
        _ => format!("in the generated prelude: {why}"),
    }
}

fn line(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

fn parse_refusal(e: &ParseError, a: &str, source: &str, prelude: &str) -> String {
    let at = e.location(a).map(|l| l.offset as usize);
    // Past the source the parse failed in the generated text: a missing `shade` fails there.
    if at.is_none_or(|at| at >= source.len())
        && let Ok(m) = parse_str(&format!("{source}\n{prelude}"))
        && let Err(e) = shade_signature(&m)
    {
        return e;
    }
    let why = e.message();
    let mut out = placed(at, a, source, why);
    if why.contains("recursive") || why.contains("cyclic") {
        out = format!("{out}: {RECURSION}");
    }
    out
}

fn shade_signature(m: &Module) -> Result<(), String> {
    let wrong = "write exactly `fn shade(in: ShadeIn) -> vec4f`.";
    let Some((_, f)) = m
        .functions
        .iter()
        .find(|(_, f)| f.name.as_deref() == Some("shade"))
    else {
        return Err(format!("no `shade` function: {wrong}"));
    };
    let shade_in = matches!(&f.arguments[..], [a] if a.binding.is_none() && m.types[a.ty].name.as_deref() == Some("ShadeIn"));
    let vec4f = f.result.as_ref().is_some_and(|r| {
        r.binding.is_none()
            && matches!(m.types[r.ty].inner, TypeInner::Vector { size: VectorSize::Quad, scalar } if scalar == naga::Scalar::F32)
    });
    if shade_in && vec4f {
        Ok(())
    } else {
        Err(format!("`shade` has the wrong signature: {wrong}"))
    }
}

/// 2.8's rules over every function the plugin wrote.
fn rules(m: &Module, source: &str) -> Result<(), String> {
    let own: Vec<&Function> = (m.functions.iter())
        .map(|(_, f)| f)
        .filter(|f| f.name.as_deref() != Some(WRAPPER))
        .collect();
    let lined = |span: Span, why: &str| match span.to_range() {
        Some(r) if r.start < source.len() => format!("line {}: {why}", line(source, r.start)),
        _ => why.to_owned(),
    };
    for f in &own {
        statements(&f.body, &lined)?;
        for (h, e) in f.expressions.iter() {
            if matches!(
                e,
                Expression::ImageSample { .. }
                    | Expression::ImageLoad { .. }
                    | Expression::ImageQuery { .. }
                    | Expression::AtomicResult { .. }
                    | Expression::WorkGroupUniformLoadResult { .. }
            ) {
                return Err(lined(f.expressions.get_span(h), ALONE));
            }
        }
    }
    if !m.global_variables.is_empty() || !m.entry_points.is_empty() || !m.overrides.is_empty() {
        return Err(HOST_OWNS.into());
    }
    if m.types.iter().any(|(_, t)| {
        matches!(
            t.inner,
            TypeInner::Image { .. }
                | TypeInner::Sampler { .. }
                | TypeInner::Atomic(_)
                | TypeInner::AccelerationStructure { .. }
                | TypeInner::RayQuery { .. }
        )
    }) {
        return Err(ALONE.into());
    }
    let largest = own.iter().max_by_key(|f| f.expressions.len());
    let (name, most) = largest.map_or(("", 0), |f| {
        (f.name.as_deref().unwrap_or(""), f.expressions.len())
    });
    if own.len() > MAX_FUNCTIONS {
        return Err(format!(
            "too many functions: {} (cap {MAX_FUNCTIONS}); the largest is `{name}` with {most} expressions. Merge helpers or inline them.",
            own.len()
        ));
    }
    let total: usize = own.iter().map(|f| f.expressions.len()).sum();
    if total > MAX_EXPRESSIONS {
        return Err(format!(
            "too many expressions: {total} (cap {MAX_EXPRESSIONS}); the largest function is `{name}` with {most}. Shorten it, or compute the value in the backend and serve it as a column."
        ));
    }
    shade_signature(m)
}

fn statements(block: &Block, lined: &dyn Fn(Span, &str) -> String) -> Result<(), String> {
    for (s, span) in block.span_iter() {
        let why = match s {
            Statement::Loop { .. } => Some(LOOPS),
            Statement::ImageStore { .. }
            | Statement::ImageAtomic { .. }
            | Statement::Atomic { .. }
            | Statement::ControlBarrier(_)
            | Statement::MemoryBarrier(_)
            | Statement::WorkGroupUniformLoad { .. } => Some(ALONE),
            _ => None,
        };
        if let Some(why) = why {
            return Err(lined(*span, why));
        }
        match s {
            Statement::Block(b) => statements(b, lined)?,
            Statement::If { accept, reject, .. } => {
                statements(accept, lined)?;
                statements(reject, lined)?;
            }
            Statement::Switch { cases, .. } => {
                for c in cases {
                    statements(&c.body, lined)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::Manifest;

    const PLAIN: &str =
        "fn shade(in: ShadeIn) -> vec4f {\n  return in.base * in.style.opacity;\n}\n";

    fn gex() -> (UiLayer, ProductDecl) {
        let m = Manifest::parse(include_str!(
            "../../../../../plugins/taji-gex/taji-plugin.toml"
        ));
        let layer = (m.ui.unwrap().layers.into_iter())
            .find(|l| l.id == "taji-gex.profile")
            .unwrap();
        let product = m
            .products
            .into_iter()
            .find(|p| p.name == "strikes")
            .unwrap();
        (layer, product)
    }

    fn refusal(source: &str) -> String {
        let (layer, product) = gex();
        module(&layer, &product, source).unwrap_err()
    }

    #[test]
    fn a_plain_shade_passes_with_the_profiles_prelude_exactly() {
        let (layer, product) = gex();
        let m = module(&layer, &product, PLAIN).unwrap();
        let prelude = "struct Row { price: f32, value: f32, calls: f32, puts: f32, d0: f32, d1_7: f32, d8_30: f32, d31_60: f32, d61_120: f32, d121: f32 }\n\
             struct Style { opacity: f32, buckets: f32 }\n\
             struct Tokens { up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f }\n\
             struct ShadeIn { row: Row, style: Style, tokens: Tokens, uv: vec2f, size_px: vec2f, t: f32, base: vec4f }\n";
        assert_eq!(m.module, format!("{prelude}{PLAIN}"));
        assert_eq!(
            m.wrapper,
            "fn layer_shade(r_price: f32, r_value: f32, r_calls: f32, r_puts: f32, r_d0: f32, r_d1_7: f32, r_d8_30: f32, r_d31_60: f32, r_d61_120: f32, r_d121: f32, s_opacity: f32, s_buckets: f32, quv: vec2f, size_px: vec2f, t: f32, base: vec4f, up: vec4f, down: vec4f, ink: vec4f, accent: vec4f, muted: vec4f) -> vec4f \
             { return shade(ShadeIn(Row(r_price, r_value, r_calls, r_puts, r_d0, r_d1_7, r_d8_30, r_d31_60, r_d61_120, r_d121), Style(s_opacity, s_buckets), Tokens(up, down, ink, accent, muted), quv, size_px, t, base)); }\n"
        );
        assert_eq!(
            m.row,
            [
                "price", "value", "calls", "puts", "d0", "d1_7", "d8_30", "d31_60", "d61_120",
                "d121"
            ]
        );
        assert_eq!(m.style, ["opacity", "buckets"]);
    }

    #[test]
    fn a_source_that_is_more_or_less_than_one_plain_shade_is_refused_in_its_own_sentence() {
        let signature = "write exactly `fn shade(in: ShadeIn) -> vec4f`.";
        let after = |decl: &str| format!("{PLAIN}{decl}\n");
        let before = |directive: &str| format!("{directive}\n{PLAIN}");
        for (case, source, sentence) in [
            (
                "a for loop",
                "fn shade(in: ShadeIn) -> vec4f {\n  var c = in.base;\n  for (var i = 0; i < 4; i++) { c *= 0.9; }\n  return c;\n}\n".to_owned(),
                format!("line 3: {LOOPS}"),
            ),
            (
                "a while loop",
                "fn shade(in: ShadeIn) -> vec4f {\n  var c = in.base;\n  var i = 0;\n  while (i < 4) { c *= 0.9; i++; }\n  return c;\n}\n".to_owned(),
                format!("line 4: {LOOPS}"),
            ),
            (
                "a bare loop inside an if",
                "fn shade(in: ShadeIn) -> vec4f {\n  var c = in.base;\n  if (in.t > 0.5) {\n    loop { c *= 0.9; if (c.a < 0.1) { break; } }\n  }\n  return c;\n}\n".to_owned(),
                format!("line 4: {LOOPS}"),
            ),
            ("a global", after("var<private> k: f32 = 1.0;"), HOST_OWNS.to_owned()),
            (
                "a binding",
                after("@group(0) @binding(0) var<uniform> k: f32;"),
                HOST_OWNS.to_owned(),
            ),
            (
                "an entry point",
                after("@fragment fn main() -> @location(0) vec4f { return vec4f(1.0); }"),
                HOST_OWNS.to_owned(),
            ),
            ("an override", after("override k: f32 = 1.0;"), HOST_OWNS.to_owned()),
            ("enable", before("enable f16;"), HOST_OWNS.to_owned()),
            (
                "requires",
                before("requires readonly_and_readwrite_storage_textures;"),
                HOST_OWNS.to_owned(),
            ),
            (
                "diagnostic",
                before("diagnostic(off, derivative_uniformity);"),
                HOST_OWNS.to_owned(),
            ),
            (
                "a texture",
                after("fn f(t: texture_2d<f32>) -> f32 { return 0.0; }"),
                ALONE.to_owned(),
            ),
            ("an atomic", after("struct A { n: atomic<u32> }"), ALONE.to_owned()),
            (
                "a barrier",
                after("fn f() {\n  workgroupBarrier();\n}"),
                format!("line 5: {ALONE}"),
            ),
            (
                "no shade",
                "fn paint(in: ShadeIn) -> vec4f { return in.base; }\n".to_owned(),
                format!("no `shade` function: {signature}"),
            ),
            (
                "a shade of two arguments",
                "fn shade(in: ShadeIn, k: f32) -> vec4f { return in.base * k; }\n".to_owned(),
                format!("`shade` has the wrong signature: {signature}"),
            ),
        ] {
            assert_eq!(refusal(&source), sentence, "{case}");
        }
    }

    #[test]
    fn a_sources_bytes_functions_and_expressions_are_capped() {
        let source = format!("{PLAIN}//{}\n", "x".repeat(MAX_SOURCE));
        let error = refusal(&source);
        assert!(
            error.starts_with(&format!("the shader is {} bytes (cap 65536)", source.len())),
            "{error}"
        );

        let helpers: String = (0..16)
            .map(|i| format!("fn h{i}(x: f32) -> f32 {{ return x; }}\n"))
            .collect();
        let error = refusal(&format!("{PLAIN}{helpers}"));
        assert!(
            error.starts_with("too many functions: 17 (cap 16); the largest is `"),
            "{error}"
        );
        assert!(
            error.ends_with(" expressions. Merge helpers or inline them."),
            "{error}"
        );

        let sum: String = (0..500)
            .map(|i| format!("  x += in.t * {i}.0;\n"))
            .collect();
        let long = format!(
            "fn shade(in: ShadeIn) -> vec4f {{\n  var x = 0.0;\n{sum}  return in.base * x;\n}}\n"
        );
        let error = refusal(&long);
        assert!(error.starts_with("too many expressions: "), "{error}");
        assert!(
            error.contains(" (cap 2000); the largest function is `shade` with "),
            "{error}"
        );
        assert!(
            error.ends_with(
                ". Shorten it, or compute the value in the backend and serve it as a column."
            ),
            "{error}"
        );
    }

    #[test]
    fn recursion_keeps_nagas_words_and_names_the_fix() {
        let direct = format!("{PLAIN}fn f(x: f32) -> f32 {{ return f(x); }}\n");
        let error = refusal(&direct);
        assert!(error.starts_with("line 4: "), "{error}");
        assert!(error.ends_with(&format!(": {RECURSION}")), "{error}");
        let mutual = format!(
            "{PLAIN}fn f(x: f32) -> f32 {{ return g(x); }}\nfn g(x: f32) -> f32 {{ return f(x); }}\n"
        );
        let error = refusal(&mutual);
        assert!(error.starts_with("line "), "{error}");
        assert!(error.ends_with(&format!(": {RECURSION}")), "{error}");
    }

    #[test]
    fn a_long_chain_is_refused_not_a_stack_overflow() {
        // A default test thread (2 MB) aborts on 700 terms parsed in place.
        let chain = |terms: usize| {
            let sum = vec!["in.t"; terms].join(" + ");
            format!("fn shade(in: ShadeIn) -> vec4f {{\n  return in.base * ({sum});\n}}\n")
        };
        let (layer, product) = gex();
        module(&layer, &product, &chain(700)).unwrap();
        let longest = (MAX_SOURCE - 100) / 7;
        let error = refusal(&chain(longest));
        assert!(error.starts_with("too many expressions: "), "{error}");
    }

    #[test]
    fn a_product_whose_columns_cannot_be_a_shaders_row_is_refused() {
        let (layer, product) = gex();
        let mut keyword = product.clone();
        keyword.columns[2].name = "loop".into();
        let mut unreadable = product.clone();
        for c in &mut unreadable.columns {
            c.r#type = ColumnType::String;
        }
        let mut wide = product.clone();
        wide.columns = (0..=MAX_ROW_FIELDS)
            .map(|i| {
                let mut c = product.columns[0].clone();
                c.name = format!("c{i}");
                c
            })
            .collect();
        let mut at_cap = wide.clone();
        at_cap.columns.truncate(MAX_ROW_FIELDS);
        assert_eq!(
            module(&layer, &at_cap, PLAIN).unwrap().row.len(),
            MAX_ROW_FIELDS
        );
        for (case, product, sentence) in [
            (
                "a keyword column",
                keyword,
                "column `loop` is a WGSL keyword: rename it to shade this layer",
            ),
            (
                "nothing to read",
                unreadable,
                "product `strikes` has no non-nullable number column for a shader to read: add one, or drop `shader`",
            ),
            (
                "one over the cap",
                wide,
                "too many row fields: 32 (cap 31): a shader reads every non-nullable number column of its product, at most 31: serve the shaded layer a product with fewer, or combine columns in the backend.",
            ),
        ] {
            assert_eq!(
                module(&layer, &product, PLAIN).unwrap_err(),
                sentence,
                "{case}"
            );
        }
    }
}
