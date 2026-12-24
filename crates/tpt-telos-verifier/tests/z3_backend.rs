//! Runs verification through the Z3 backend. Only built with `--features z3`.
//!
//! The solver backend is process-global and set-once, so this lives in its own
//! integration-test binary, where it cannot affect other tests.

#![cfg(feature = "z3")]

use tpt_telos_verifier::{set_solver_backend, solver_backend, verify::verify, SolverBackend};

fn verify_src(src: &str) -> Vec<bool> {
    let modules = tpt_telos_parser::parse(src).expect("fixture parses");
    let problems = tpt_telos_ir::extract::extract(&modules).expect("fixture lowers");
    problems.iter().map(|p| verify(p).all_passed).collect()
}

#[test]
fn z3_backend_is_selected_and_verifies_a_valid_contract() {
    set_solver_backend(SolverBackend::Z3);
    assert_eq!(solver_backend(), SolverBackend::Z3);

    let src = "module M { func bump(c: Int, n: Int) requires n >= 0 \
               ensures c + n >= c { } }";
    assert_eq!(verify_src(src), vec![true]);
}

#[test]
fn z3_backend_rejects_a_false_contract() {
    set_solver_backend(SolverBackend::Z3);
    let src = "module M { func bump(c: Int, n: Int) requires n >= 0 \
               ensures c - n >= c { } }";
    assert_eq!(verify_src(src), vec![false]);
}

#[test]
fn z3_backend_handles_nonlinear_products_under_bounds() {
    set_solver_backend(SolverBackend::Z3);
    let src = "module M { func f(x: Int, y: Int) requires x >= 0 && x <= 10 && y >= 0 && y <= 10 \
               ensures x * y <= 100 { } }";
    assert_eq!(verify_src(src), vec![true]);
}
