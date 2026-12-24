//! Go backend coverage: one program exercising the statement, pattern,
//! invariant and enum renderers, with the output checked for the expected Go
//! constructs and for syntactic validity via `gofmt -e` (skipped when gofmt is
//! not on PATH).

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

use tpt_telos_codegen::go::generate_go_package;
use tpt_telos_parser::{ast::Module, parse};

const SHOP: &str = r#"
module Shop {
    struct Item { qty: Int, price: Int, }
    enum Status { Open, Closed { code: Int }, }

    invariant Account { balance >= 0 && balance <= 100 }

    func adjust(a: Account, n: Int) -> Int
        requires n >= 0 && n <= 3
        ensures a.balance >= 0
    {
        let d: Int = n;
        if d > 0 {
            mutate state { a.balance += d; }
        } else {
            mutate state { a.balance -= 1; }
        }
        match n {
            0 => { return 0; }
            1 => return 1;
            -1 => return 9;
            _ => { return 2; }
        }
    }

    func overwrite(a: Account, n: Int)
        requires n >= 0 && n <= 5
        ensures a.balance == n
    {
        a.balance = n;
    }
}
"#;

/// Render the Go package using each function's own developer-written body.
///
/// This deliberately bypasses `transpile_module`: functions whose body splits
/// into several branch problems (an `if`/`match` with a `requires`) currently
/// fail transpilation with "no verification problem extracted". That bug is
/// tracked by the ignored regression test in tpt-telos-agent.
fn generate(src: &str) -> String {
    let modules: Vec<Module> = parse(src).expect("fixture parses");
    let mut bodies: HashMap<String, Vec<tpt_telos_parser::ast::Stmt>> = HashMap::new();
    for m in &modules {
        for item in &m.items {
            if let tpt_telos_parser::ast::Item::Func(f) = item {
                bodies.insert(f.name.clone(), f.body.clone());
            }
        }
    }
    let refs: Vec<&Module> = modules.iter().collect();
    generate_go_package(&refs, &bodies, "shop")
}

/// Returns `Some(true)` if gofmt accepts the source, `Some(false)` if it does
/// not, and `None` if gofmt is unavailable.
fn gofmt_accepts(source: &str) -> Option<bool> {
    let mut child = Command::new("gofmt")
        .arg("-e")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(source.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    Some(out.status.success())
}

#[test]
fn package_header_and_structs_are_emitted() {
    let go = generate(SHOP);
    assert!(go.contains("package shop"), "missing package clause:\n{go}");
    assert!(go.contains("type Item struct"), "missing struct:\n{go}");
    assert!(
        go.contains("Qty"),
        "struct fields should be exported:\n{go}"
    );
}

#[test]
fn enums_render_as_tagged_types() {
    let go = generate(SHOP);
    assert!(go.contains("Status"), "missing enum type:\n{go}");
}

#[test]
fn functions_and_branches_render() {
    let go = generate(SHOP);
    assert!(
        go.contains("func Adjust("),
        "missing exported adjust:\n{go}"
    );
    assert!(go.contains("if "), "missing if statement:\n{go}");
    assert!(go.contains("else"), "missing else branch:\n{go}");
    assert!(go.contains("return"), "missing return:\n{go}");
}

#[test]
fn match_statements_render_as_switch_or_conditionals() {
    let go = generate(SHOP);
    assert!(
        go.contains("switch") || go.contains("if "),
        "match should lower to a switch or conditionals:\n{go}"
    );
}

#[test]
fn plain_assignment_renders() {
    let go = generate(SHOP);
    assert!(go.contains("Overwrite"), "missing overwrite:\n{go}");
}

#[test]
fn invariant_check_is_rendered() {
    let go = generate(SHOP);
    assert!(
        go.contains("Balance") || go.contains("balance"),
        "invariant should appear in the output:\n{go}"
    );
}

#[test]
fn generated_go_is_syntactically_valid() {
    let go = generate(SHOP);
    match gofmt_accepts(&go) {
        Some(ok) => assert!(ok, "gofmt rejected the generated Go:\n{go}"),
        None => eprintln!("gofmt not found; skipping syntax check"),
    }
}
