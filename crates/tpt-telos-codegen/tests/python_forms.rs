//! Python backend: `if`/`match`/`let` bodies must be rendered, not dropped.
//! Nested `mutate state` must become plain assignments, and forms with no
//! Python equivalent must raise at runtime instead of disappearing.

use std::collections::HashMap;
use std::process::Command;
use tpt_telos_codegen::python::generate_python_package;
use tpt_telos_parser::{ast::Module, parse};

fn python_for(src: &str) -> String {
    let modules = parse(src).unwrap_or_else(|e| panic!("fixture must parse: {e}"));
    let refs: Vec<&Module> = modules.iter().collect();
    generate_python_package(&refs, &HashMap::new(), false)
}

/// Body of `def <name>` up to the next top-level `def`, for focused assertions.
fn function_body<'a>(py: &'a str, name: &str) -> &'a str {
    let start = py
        .find(&format!("def {name}("))
        .unwrap_or_else(|| panic!("no def {name} in:\n{py}"));
    let rest = &py[start + 1..];
    match rest.find("\ndef ") {
        Some(end) => &py[start..start + 1 + end],
        None => &py[start..],
    }
}

/// Byte-compile generated Python when an interpreter is available. Skipped
/// (with a note) when none is on PATH, so CI without Python still passes.
fn assert_compiles(py: &str, label: &str) {
    let Some(interp) = ["python", "python3", "py"].into_iter().find(|i| {
        Command::new(i)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }) else {
        eprintln!("skipping py_compile for {label}: no Python interpreter on PATH");
        return;
    };
    let dir = std::env::temp_dir().join(format!("telos-py-{label}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("gen.py");
    std::fs::write(&file, py).unwrap();
    let out = Command::new(interp)
        .arg("-m")
        .arg("py_compile")
        .arg(&file)
        .output()
        .expect("run py_compile");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "generated Python does not compile:\n{}\n---\n{py}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn nested_mutate_in_if_becomes_plain_assignment() {
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           func bump(c: Counter, flag: Int) requires flag >= 0 ensures c.hits >= 0 {\n\
             if flag > 0 { mutate state { c.hits += flag; } }\n\
             else { mutate state { c.hits += 0; } }\n\
           } }",
    );
    let body = function_body(&py, "bump");
    assert!(
        !body.contains("mutate state"),
        "literal mutate text leaked:\n{body}"
    );
    assert!(body.contains("if flag > 0:"), "missing if:\n{body}");
    assert!(
        body.contains("c.hits += flag"),
        "missing nested assignment:\n{body}"
    );
    assert!(body.contains("else:"), "missing else:\n{body}");
    assert_compiles(&py, "nested_if");
}

#[test]
fn match_arms_become_an_if_elif_else_chain() {
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           func tally(c: Counter, code: Int) requires code >= 0 && code <= 2 ensures c.hits >= 0 {\n\
             match code {\n\
               0 => { mutate state { c.hits += 1; } }\n\
               1 => { mutate state { c.hits += 2; } }\n\
               _ => { mutate state { c.hits += 0; } }\n\
             }\n\
           } }",
    );
    let body = function_body(&py, "tally");
    assert!(body.contains("if code == 0:"), "missing first arm:\n{body}");
    assert!(
        body.contains("elif code == 1:"),
        "missing second arm:\n{body}"
    );
    assert!(body.contains("else:"), "missing wildcard arm:\n{body}");
    assert_compiles(&py, "match_chain");
}

#[test]
fn let_binding_is_rendered_before_use() {
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           func f(c: Counter, n: Int) requires n >= 0 ensures c.hits >= 0 {\n\
             let step = n + 1;\n\
             mutate state { c.hits += step; }\n\
           } }",
    );
    let body = function_body(&py, "f");
    assert!(body.contains("step = n + 1"), "let was dropped:\n{body}");
    assert!(body.contains("c.hits += step"), "missing use:\n{body}");
    assert_compiles(&py, "let_binding");
}

#[test]
fn empty_branch_gets_pass() {
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           func f(c: Counter, n: Int) requires n >= 0 ensures c.hits >= 0 {\n\
             if n > 0 { } else { mutate state { c.hits += 1; } }\n\
           } }",
    );
    let body = function_body(&py, "f");
    assert!(body.contains("pass"), "empty if-body needs pass:\n{body}");
    assert_compiles(&py, "empty_branch");
}

#[test]
fn constructor_pattern_raises_instead_of_being_dropped() {
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           enum Shape { Circle { r: Int } Square { s: Int } }\n\
           func f(c: Counter, s: Shape) ensures c.hits >= 0 {\n\
             match s {\n\
               Circle(r) => { mutate state { c.hits += r; } }\n\
               _ => { mutate state { c.hits += 0; } }\n\
             }\n\
           } }",
    );
    let body = function_body(&py, "f");
    assert!(
        body.contains("NotImplementedError") && body.contains("Circle"),
        "unsupported arm must raise, not vanish:\n{body}"
    );
    assert_compiles(&py, "constructor_raises");
}

#[test]
fn nested_return_raises_instead_of_skipping_postconditions() {
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           func f(c: Counter, n: Int) ensures c.hits >= 0 {\n\
             if n > 0 { return; }\n\
             mutate state { c.hits += 1; }\n\
           } }",
    );
    let body = function_body(&py, "f");
    assert!(
        body.contains("NotImplementedError"),
        "nested return must raise:\n{body}"
    );
    assert_compiles(&py, "nested_return");
}

#[test]
fn arm_after_catch_all_is_dropped_so_the_chain_stays_valid() {
    // `elif` after `else:` is a Python syntax error, so the unreachable literal
    // arm must not be emitted after the `_` arm.
    let py = python_for(
        "@boundary(python) module M {\n\
           struct Counter { hits: Int }\n\
           func f(c: Counter, n: Int) requires n >= 0 && n <= 2 ensures c.hits >= 0 {\n\
             match n {\n\
               _ => { mutate state { c.hits += 1; } }\n\
               0 => { mutate state { c.hits += 2; } }\n\
             }\n\
           } }",
    );
    let body = function_body(&py, "f");
    assert!(
        !body.contains("elif"),
        "no elif may follow an else:\n{body}"
    );
    assert_compiles(&py, "catch_all_first");
}
