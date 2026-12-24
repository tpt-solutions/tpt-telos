//! Boolean-level `if`/`match` in `requires`. Each premise is lowered to a
//! disjunction of branches, and every branch must verify on its own. The
//! verdicts here are the ones the language semantics give.

use tpt_telos_verifier::verify::verify;

/// True if every branch problem of every function in `src` verifies.
fn all_verify(src: &str) -> bool {
    let modules = tpt_telos_parser::parse(src).expect("fixture parses");
    let problems = tpt_telos_ir::extract::extract(&modules).expect("fixture lowers");
    problems.iter().all(|p| verify(p).all_passed)
}

#[test]
fn if_premise_gives_each_arm_its_own_condition() {
    // x > 0 forces x >= 3; otherwise x <= -3. Either way |x| >= 3.
    assert!(all_verify(
        "module M { func f(x: Int)\n\
         requires if x > 0 { x >= 3 } else { x <= -3 }\n\
         ensures x >= 3 || x <= -3 { } }"
    ));
}

#[test]
fn if_premise_does_not_prove_one_sided_claim() {
    // The else arm allows x = -3, which is not `x >= 3`.
    assert!(!all_verify(
        "module M { func f(x: Int)\n\
         requires if x > 0 { x >= 3 } else { x <= -3 }\n\
         ensures x >= 3 { } }"
    ));
}

#[test]
fn catch_all_arm_excludes_the_earlier_literal() {
    // x == 0 makes the first arm `x >= 5`, which is false, so x != 0 holds.
    // The catch-all arm is taken only for x != 0, so it gives x >= 1.
    assert!(all_verify(
        "module M { func f(x: Int)\n\
         requires match x { 0 => x >= 5, _ => x >= 0 }\n\
         ensures x >= 1 { } }"
    ));
}

#[test]
fn catch_all_arm_keeps_the_literal_when_it_is_allowed() {
    // Here x = 0 satisfies the first arm, so x = 0 is a valid input and
    // `x >= 1` cannot be proven.
    assert!(!all_verify(
        "module M { func f(x: Int)\n\
         requires match x { 0 => x >= 0, _ => x >= 0 }\n\
         ensures x >= 1 { } }"
    ));
}

#[test]
fn arithmetic_if_in_requires_is_rejected_today() {
    // An `if` used inside a comparison is not lowered; it is rejected with a
    // message naming the expression instead of being approximated.
    let modules = tpt_telos_parser::parse(
        "module M { func f(x: Int)\n\
         requires (if x > 0 { x } else { 0 - x }) >= 3\n\
         ensures x >= 3 || x <= -3 { } }",
    )
    .expect("fixture parses");
    let err = tpt_telos_ir::extract::extract(&modules).expect_err("should be rejected");
    assert!(err.contains("cannot be lowered"), "{err}");
}
