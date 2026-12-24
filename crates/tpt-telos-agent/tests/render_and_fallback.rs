//! Agent loop edge cases and the candidate printer.
//!
//! - `render_candidate` must print every statement form, and the output must
//!   parse back for the forms it prints faithfully.
//! - When an agent's rewrite makes no progress, the loop must fall back to a
//!   synthesized candidate and record that step.
//! - `transpile_func` rejects a non-function item.

use tpt_telos_agent::{render_candidate, transpile_func, Candidate, CodeAgent, FuncSpec};
use tpt_telos_parser::{ast::*, parse};

/// The statements of the first function in `src`.
fn body_of(src: &str) -> Vec<Stmt> {
    let modules = parse(src).expect("fixture parses");
    for item in &modules[0].items {
        if let Item::Func(f) = item {
            return f.body.clone();
        }
    }
    panic!("no function in fixture");
}

#[test]
fn render_covers_every_statement_form() {
    let stmts = body_of(
        "module M { struct Counter { hits: Int }\n\
         func f(c: Counter, n: Int) requires n >= 0 && n <= 3 ensures c.hits >= 0 {\n\
           let k: Int = n + 1;\n\
           let m = -k;\n\
           if k > 0 { c.hits += 1; } else { c.hits = 0; }\n\
           match n { 0 => { c.hits -= 1; } x => { c.hits -= 0; } }\n\
           mutate state { c.hits += k; }\n\
           return;\n\
         } }",
    );
    let text = render_candidate(&Candidate { stmts });
    for needle in [
        "let k: i64 = n + 1;",
        "let m = -k;",
        "if k > 0 {",
        "} else {",
        "c.hits = 0;",
        "match n {",
        "0 => {",
        "x => {",
        "c.hits -= 1;",
        "mutate state {",
        "c.hits += k;",
        "return;",
    ] {
        assert!(text.contains(needle), "missing `{needle}` in:\n{text}");
    }
}

#[test]
fn rendered_body_parses_back() {
    // Only forms the printer reproduces exactly; see the substring test below
    // for the ones it approximates.
    let stmts = body_of(
        "module M { struct Counter { hits: Int }\n\
         func f(c: Counter, n: Int) requires n >= 0 && n <= 3 ensures c.hits >= 0 {\n\
           let k: Int = n + 1;\n\
           if k > 0 { c.hits += 1; } else { c.hits = 0; }\n\
           match n { 0 => { c.hits -= 1; } _ => { c.hits -= 0; } }\n\
           mutate state { c.hits += k; }\n\
         } }",
    );
    let text = render_candidate(&Candidate { stmts });
    let src = format!(
        "module M {{ struct Counter {{ hits: Int }}\n\
         func f(c: Counter, n: Int) requires n >= 0 && n <= 3 ensures c.hits >= 0 {{\n{text}}} }}"
    );
    parse(&src).unwrap_or_else(|e| panic!("rendered body does not parse: {e}\n{src}"));
}

#[test]
fn expression_printer_covers_calls_indexing_and_control_expressions() {
    let stmts = body_of(
        "module M { func f(xs: Int, n: Int)\n\
         ensures n >= 0 {\n\
           let a = g(n, 2);\n\
           let b = xs[0];\n\
           let c = if n > 0 { 1 } else { 2 };\n\
           let d = n == 1 || n != 2 && n >= 0;\n\
           let e = n / 1 - 3 * n;\n\
           let g2 = n.len();\n\
         } }",
    );
    let text = render_candidate(&Candidate { stmts });
    for needle in [
        "let a = g(n, 2);",
        "let b = xs[0];",
        "let c = if n > 0 { 1 } else { 2 };",
        "||",
        "&&",
        "!=",
        "n / 1",
        "3 * n",
        "n.len()",
    ] {
        assert!(text.contains(needle), "missing `{needle}` in:\n{text}");
    }
}

#[test]
fn expression_only_forms_print_something_recognizable() {
    // Match, forall and aggregate expressions print an approximation (the
    // printer is for display, not round-tripping). Each must still show its
    // keyword so a reader can tell what was there.
    let forms = [
        Expr::Match(MatchExpr {
            scrutinee: Box::new(Expr::Var("n".into())),
            arms: vec![],
        }),
        Expr::Range {
            lo: Box::new(Expr::Int(0)),
            hi: Box::new(Expr::Int(3)),
        },
    ];
    let rendered: Vec<String> = forms
        .into_iter()
        .map(|e| {
            render_candidate(&Candidate {
                stmts: vec![Stmt::Expr(e)],
            })
        })
        .collect();
    assert!(rendered[0].starts_with("match n {"), "{}", rendered[0]);
    assert!(rendered[1].contains("0..3"), "{}", rendered[1]);
}

/// Makes an empty body and never improves on it, so the loop has to fall back.
struct Stubborn;

impl CodeAgent for Stubborn {
    fn name(&self) -> &str {
        "stubborn"
    }
    fn generate(&self, _spec: &FuncSpec) -> Result<Candidate, String> {
        Ok(Candidate { stmts: vec![] })
    }
    fn rewrite(
        &self,
        _spec: &FuncSpec,
        prev: &Candidate,
        _ce: &tpt_telos_verifier::Model,
    ) -> Result<Candidate, String> {
        Ok(prev.clone())
    }
}

#[test]
fn stalled_rewrite_falls_back_to_synthesis() {
    let modules = parse(
        "module M { struct Counter { hits: Int }\n\
         func f(c: Counter) requires c.hits >= 0 ensures c.hits >= 5 { } }",
    )
    .unwrap();
    let outcome = transpile_func(&modules[0], 1, &Stubborn).expect("transpile");
    let last = outcome.iterations.last().expect("at least one step");
    assert_eq!(last.action, "synthesize-from-ensures", "{:?}", last.action);
}

#[test]
fn transpile_func_rejects_a_non_function_item() {
    let modules = parse("module M { struct Counter { hits: Int } }").unwrap();
    let err = match transpile_func(&modules[0], 0, &Stubborn) {
        Ok(_) => panic!("a struct is not a function"),
        Err(e) => e,
    };
    assert!(err.contains("requires a function item"), "{err}");
}
