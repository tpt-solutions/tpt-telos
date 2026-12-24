//! Go backend paths not reached by `go_forms.rs`: persistent storage tags,
//! struct sharing across modules, every expression form, the statement
//! forms, and a `go build` of a generated `match` (skipped when Go is absent).

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

use tpt_telos_codegen::go::generate_go_package;
use tpt_telos_parser::{ast::Module, ast::Stmt, parse};

/// Render a package with each function's own body, as `go_forms.rs` does.
fn go_for(src: &str) -> String {
    let modules: Vec<Module> = parse(src).expect("fixture parses");
    let mut bodies: HashMap<String, Vec<Stmt>> = HashMap::new();
    for m in &modules {
        for item in &m.items {
            if let tpt_telos_parser::ast::Item::Func(f) = item {
                bodies.insert(f.name.clone(), f.body.clone());
            }
        }
    }
    let refs: Vec<&Module> = modules.iter().collect();
    generate_go_package(&refs, &bodies, "gen")
}

fn go_available() -> bool {
    Command::new("go")
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn persistent_storage_adds_json_tags_to_struct_fields() {
    let go = go_for(
        "@state(persistent) @boundary(network_io) module Store {\n\
           struct Item { qty: Int }\n\
           func touch(i: Item) requires i.qty >= 0 ensures i.qty >= 0 { }\n\
         }",
    );
    assert!(go.contains("storage: persistent"), "{go}");
    assert!(go.contains("`json:\"qty\"`"), "missing json tag:\n{go}");
}

#[test]
fn ephemeral_storage_has_no_json_tags() {
    let go = go_for(
        "@boundary(network_io) module Store {\n\
           struct Item { qty: Int }\n\
           func touch(i: Item) requires i.qty >= 0 ensures i.qty >= 0 { }\n\
         }",
    );
    assert!(go.contains("storage: ephemeral"), "{go}");
    assert!(!go.contains("`json:"), "unexpected json tag:\n{go}");
}

#[test]
fn struct_shared_by_two_modules_is_declared_once() {
    let go = go_for(
        "@boundary(network_io) module A {\n\
           struct Item { qty: Int }\n\
           func fa(i: Item) requires i.qty >= 0 ensures i.qty >= 0 { }\n\
         }\n\
         @boundary(network_io) module B {\n\
           struct Item { qty: Int }\n\
           func fb(i: Item) requires i.qty >= 0 ensures i.qty >= 0 { }\n\
         }",
    );
    let decls = go.matches("type Item struct").count();
    assert_eq!(decls, 1, "Item should be declared once:\n{go}");
}

#[test]
fn expression_forms_render_as_go() {
    let go = go_for(
        "module M {\n\
           struct Box { size: Int }\n\
           func g(n: Int) -> Int requires n >= 0 && n <= 3 ensures n >= 0 { return n; }\n\
           func f(b: Box, n: Int, xs: Int) -> Int\n\
             requires n >= 0 && n <= 3\n\
             ensures b.size >= 0\n\
           {\n\
             let a: Int = g(n);\n\
             let i: Int = xs[0];\n\
             let neg: Int = -n;\n\
             let c: Int = if n > 0 { 1 } else { 2 };\n\
             let ok: Bool = n >= 0 && n != 2;\n\
             let w: Int = b.size * 2 - (n / 1);\n\
             let t: Int = g(n)?;\n\
             return a;\n\
           } }",
    );
    for needle in [
        "a := int64(G(n))",
        "i := int64(xs[0])",
        "neg := int64(-n)",
        "(func() int64 { if n > 0 { return 1 } return 2 })()",
        "b.Size * 2 - n / 1",
        "(func() int64 { v, err := G(n); if err != nil { panic(err) }; return v })()",
        "return a",
    ] {
        assert!(go.contains(needle), "missing `{needle}` in:\n{go}");
    }
}

#[test]
fn statement_forms_render_as_go() {
    let go = go_for(
        "module M {\n\
           struct Box { size: Int }\n\
           func f(b: Box, n: Int) -> Int requires n >= 0 && n <= 3 ensures b.size >= 0 {\n\
             b.size = n;\n\
             if n > 1 { b.size += 1; } else { b.size -= 1; }\n\
             match n {\n\
               0 => { return 0; }\n\
               x => { return 1; }\n\
             }\n\
           } }",
    );
    assert!(go.contains("switch n {"), "{go}");
    assert!(go.contains("case 0:"), "{go}");
    assert!(go.contains("} else {"), "{go}");
}

#[test]
fn bare_return_renders_without_a_value() {
    let go = go_for(
        "module M {\n\
           struct Box { size: Int }\n\
           func f(b: Box, n: Int) requires n >= 0 && n <= 3 ensures b.size >= 0 {\n\
             if n > 2 { return; }\n\
             b.size = n;\n\
           } }",
    );
    assert!(go.contains("\treturn\n"), "bare return missing:\n{go}");
}

/// `match` with a wildcard arm must compile as Go: the wildcard is the
/// `default:` case. `case _:` is not valid Go.
#[test]
fn wildcard_match_compiles_as_go() {
    if !go_available() {
        eprintln!("skipping: go not on PATH");
        return;
    }
    let go = go_for(
        "module M {\n\
           func pick(n: Int) -> Int requires n >= 0 && n <= 2 ensures n >= 0 {\n\
             match n {\n\
               0 => { return 10; }\n\
               1 => { return 11; }\n\
               _ => { return 12; }\n\
             }\n\
           }\n\
           func bind(n: Int) -> Int requires n >= 0 && n <= 2 ensures n >= 0 {\n\
             match n {\n\
               x => { return x; }\n\
               0 => { return 5; }\n\
             }\n\
           } }",
    );
    assert!(!go.contains("case _:"), "`case _:` is not valid Go:\n{go}");
    assert!(go.contains("default:"), "{go}");
    let dir: PathBuf = std::env::temp_dir().join(format!("telos-go-wild-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("go.mod"), "module gen\n\ngo 1.21\n").unwrap();
    std::fs::write(dir.join("gen.go"), &go).unwrap();
    let out = Command::new("go")
        .args(["build", "./..."])
        .current_dir(&dir)
        .output()
        .expect("run go build");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "generated Go does not compile:\n{}\n---\n{go}",
        String::from_utf8_lossy(&out.stderr)
    );
}
