//! Boolean literal (`true` / `false`) lowering and verification.
//!
//! `true` lowers to the empty conjunction (it always holds), and `false` to a branch
//! containing the unsatisfiable constraint `1 <= 0`. These tests check that both
//! behave as propositions in premises and conclusions.

use tpt_telos_ir::extract;
use tpt_telos_parser::parse;
use tpt_telos_verifier::verify;

fn verify_src(src: &str) -> bool {
    let modules = parse(src).expect("parse");
    let problems = extract(&modules).expect("extract");
    problems.iter().all(|p| verify(p).all_passed)
}

fn func_with(clauses: &str) -> String {
    format!(
        r#"
module M {{
    invariant Valve {{ level >= 0 }}
    func f(v: Valve)
{clauses}
    {{ }}
}}
"#
    )
}

#[test]
fn true_ensures_holds_and_false_ensures_fails() {
    assert!(verify_src(&func_with("ensures true")));
    assert!(!verify_src(&func_with("ensures false")));
}

#[test]
fn false_inside_disjunction_does_not_hide_a_true_branch() {
    // `v.level >= 0 || false` is the same claim as `v.level >= 0`, which the invariant
    // already guarantees on entry.
    assert!(verify_src(&func_with("ensures v.level >= 0 || false")));
    // `false || v.level < 0` is the negation of the invariant, so it must fail.
    assert!(!verify_src(&func_with("ensures false || v.level < 0")));
}

#[test]
fn false_requires_makes_the_function_vacuously_verified() {
    // A `requires false` premise is unsatisfiable, so no execution reaches the body.
    assert!(verify_src(&func_with("requires false\n    ensures false")));
}

#[test]
fn true_requires_adds_no_assumption() {
    // Without the `true` premise this claim is not provable, so `true` must not add one.
    assert!(!verify_src(&func_with(
        "requires true\n    ensures v.level == 7"
    )));
}

#[test]
fn booleans_fixture_verifies() {
    let src = std::fs::read_to_string("../../examples/booleans.telos").expect("fixture");
    assert!(verify_src(&src), "examples/booleans.telos should verify");
}
