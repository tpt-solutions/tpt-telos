//! `if x != c` guards in a function body must constrain the arm they guard.
//! The solver drops `!=` premises, so the IR splits such a guard into `< c` and
//! `> c` branches. Each arm is verified under its own guard.

use tpt_telos_verifier::verify::verify;

/// True if every branch problem of every function in `src` verifies.
fn all_verify(src: &str) -> bool {
    let modules = tpt_telos_parser::parse(src).expect("fixture parses");
    let problems = tpt_telos_ir::extract::extract(&modules).expect("fixture lowers");
    problems.iter().all(|p| verify(p).all_passed)
}

/// `balance = x` is at least 1 only when `x != 0` holds, since `x >= 0`
/// alone allows `x == 0`. The `else` arm sets the balance to 1 directly.
const GUARDED: &str = "module M { func f(a: Account, x: Int)\n\
    requires x >= 0 && x <= 5\n\
    ensures a.balance >= 1\n\
    {\n\
      if x != 0 { mutate state { a.balance = x; } }\n\
      else { mutate state { a.balance = 1; } }\n\
    } }";

#[test]
fn ne_guard_is_known_inside_its_arm() {
    assert!(all_verify(GUARDED));
}

#[test]
fn ne_guard_does_not_prove_a_stronger_bound() {
    // With `x == 1` the then-arm gives balance 1, so `>= 2` must still fail.
    let src = GUARDED.replace("a.balance >= 1", "a.balance >= 2");
    assert!(!all_verify(&src));
}

#[test]
fn negated_ne_guard_is_known_in_the_else_arm() {
    // `if x == 0 { ... } else { ... }`: the else arm runs with `x != 0`, so
    // its assignment `balance = x` is at least 1 there.
    let src = "module M { func f(a: Account, x: Int)\n\
        requires x >= 0 && x <= 5\n\
        ensures a.balance >= 1\n\
        {\n\
          if x == 0 { mutate state { a.balance = 1; } }\n\
          else { mutate state { a.balance = x; } }\n\
        } }";
    assert!(all_verify(src));
}

#[test]
fn ne_guard_arm_still_fails_when_the_arm_is_wrong() {
    // Here the then-arm is the wrong one: `x != 0` allows `x == 1`, which
    // gives balance 1, but `x == 0` is excluded so it is not reached with 0.
    let src = "module M { func f(a: Account, x: Int)\n\
        requires x >= 0 && x <= 5\n\
        ensures a.balance >= 1\n\
        {\n\
          if x != 0 { mutate state { a.balance = 0; } }\n\
          else { mutate state { a.balance = 1; } }\n\
        } }";
    assert!(!all_verify(src));
}
