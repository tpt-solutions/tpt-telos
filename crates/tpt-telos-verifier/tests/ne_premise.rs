//! `requires a != b` must be usable as a premise. The solver ignores `!=`
//! facts directly, so the IR rewrites them to `a < b || a > b` before lowering.

use tpt_telos_verifier::verify::verify;

/// True if every branch problem of every function in `src` verifies.
fn all_verify(src: &str) -> bool {
    let modules = tpt_telos_parser::parse(src).expect("fixture parses");
    let problems = tpt_telos_ir::extract::extract(&modules).expect("fixture lowers");
    problems.iter().all(|p| verify(p).all_passed)
}

#[test]
fn ne_premise_proves_the_same_inequality() {
    assert!(all_verify(
        "module M { func f(x: Int) requires x != 3 ensures x != 3 { } }"
    ));
}

#[test]
fn ne_premise_does_not_prove_a_different_value() {
    // x != 3 does not rule out x == 4, so this must still fail.
    assert!(!all_verify(
        "module M { func f(x: Int) requires x != 3 ensures x != 4 { } }"
    ));
}

#[test]
fn ne_inside_a_disjunctive_requires_is_expanded() {
    assert!(all_verify(
        "module M { func f(x: Int, y: Int) requires x != 3 || y != 4 ensures x != 3 || y != 4 { } }"
    ));
}
