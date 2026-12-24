//! A slice parameter `[T]` has a symbolic length (Phase 20): `xs.len()` is a variable that is
//! non-negative and otherwise unconstrained, and it passes through calls to callees' contracts.

use tpt_telos_ir::extract;
use tpt_telos_parser::parse;
use tpt_telos_verifier::verify;

fn verify_src(src: &str) -> bool {
    let modules = parse(src).expect("parse");
    let problems = extract(&modules).expect("extract");
    problems.iter().all(|p| verify(p).all_passed)
}

#[test]
fn slice_fixture_verifies() {
    let src = std::fs::read_to_string("../../examples/slice_len.telos").expect("fixture");
    assert!(verify_src(&src), "examples/slice_len.telos should verify");
}

#[test]
fn slice_length_is_non_negative() {
    let src = r#"
module M {
    func f(xs: [Int])
        ensures xs.len() >= 0
    {
    }
}
"#;
    assert!(verify_src(src));
}

#[test]
fn slice_length_equal_to_an_input_verifies() {
    let src = r#"
module M {
    func f(xs: [Int], n: Int)
        requires xs.len() == n
        ensures xs.len() == n
    {
    }
}
"#;
    assert!(verify_src(src));
}

#[test]
fn slice_length_is_not_pinned_to_a_constant() {
    let src = r#"
module M {
    func f(xs: [Int])
        ensures xs.len() == 4
    {
    }
}
"#;
    assert!(!verify_src(src));
}
