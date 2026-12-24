//! A constant index into a slice parameter (`xs[2]`) is an obligation: the slice must be at
//! least that long (Phase 20). Fixed-size arrays need no obligation; their length is in the type.

use tpt_telos_ir::extract;
use tpt_telos_parser::parse;
use tpt_telos_verifier::verify;

fn verify_src(src: &str) -> bool {
    let modules = parse(src).expect("parse");
    let problems = extract(&modules).expect("extract");
    problems.iter().all(|p| verify(p).all_passed)
}

#[test]
fn slice_index_fixture_verifies() {
    let src = std::fs::read_to_string("../../examples/slice_index.telos").expect("fixture");
    assert!(verify_src(&src), "examples/slice_index.telos should verify");
}

#[test]
fn index_is_proved_in_bounds_from_a_length_requires() {
    let src = r#"
module M {
    func first_three(xs: [Int])
        requires xs.len() >= 3 && xs[2] >= 0
        ensures xs[2] >= 0
    {
    }
}
"#;
    assert!(verify_src(src));
}

#[test]
fn index_without_a_length_fact_is_refuted() {
    // `xs[2]` may be out of bounds for a short slice, so the obligation fails.
    let src = r#"
module M {
    func f(xs: [Int])
        requires xs[2] >= 0
        ensures xs[2] >= 0
    {
    }
}
"#;
    assert!(!verify_src(src));
}

#[test]
fn length_too_short_for_the_index_is_refuted() {
    let src = r#"
module M {
    func f(xs: [Int])
        requires xs.len() >= 2 && xs[2] >= 0
        ensures xs[2] >= 0
    {
    }
}
"#;
    assert!(!verify_src(src));
}

#[test]
fn fixed_array_index_needs_no_length_obligation() {
    // The length is part of the type, so this is an ordinary constraint with no obligation.
    let src = r#"
module M {
    func f(data: [Int; 4])
        requires data[2] >= 0
        ensures data[2] >= 0
    {
    }
}
"#;
    assert!(verify_src(src));
}
