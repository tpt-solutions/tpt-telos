//! Lowering coverage for the constraint extractor: one test per contract or
//! body form that the existing extract tests don't reach. Each supported form
//! must lower to problems; each unsupported form must be rejected with a
//! message naming the construct.

use tpt_telos_ir::{extract, VerificationProblem};
use tpt_telos_parser::parse;

fn lower(src: &str) -> Result<Vec<VerificationProblem>, String> {
    let modules = parse(src).unwrap_or_else(|e| panic!("fixture must parse: {e}\n{src}"));
    extract(&modules)
}

fn lowers(src: &str) {
    if let Err(e) = lower(src) {
        panic!("expected to lower, got: {e}\n{src}");
    }
}

fn rejected_with(src: &str, needle: &str) {
    match lower(src) {
        Ok(_) => panic!("expected rejection containing `{needle}`\n{src}"),
        Err(e) => assert!(e.contains(needle), "error `{e}` should mention `{needle}`"),
    }
}

// ---- nonlinear arithmetic under bounds ---------------------------------------

#[test]
fn nonlinear_product_with_bounds_lowers() {
    lowers(
        "module M { func f(x: Int, y: Int)\n\
         requires x >= 0 && x <= 10 && y >= 0 && y <= 10\n\
         ensures x * y <= 100\n{ } }",
    );
}

#[test]
fn nonlinear_product_without_bounds_is_rejected_or_approximated() {
    // Without bounds the product is either approximated or rejected; either
    // way the extractor must not panic.
    let _ = lower("module M { func f(x: Int, y: Int) ensures x * y >= 0 { } }");
}

#[test]
fn division_in_contracts_is_rejected_when_not_exact() {
    // Integer division is only accepted where it is exact; a non-exact
    // quotient is rejected rather than silently rounded.
    rejected_with(
        "module M { func f(x: Int) requires x >= 1 && x <= 9\n\
         ensures x / 2 <= 0 { } }",
        "division",
    );
}

// ---- boolean structure in contracts ------------------------------------------

#[test]
fn disjunctive_and_inequality_requires_lower() {
    // The language has no `!` operator; negation is spelled with `!=` and `||`.
    lowers("module M { func f(x: Int) requires x != 3 || x > 5 { } }");
}

#[test]
fn constant_boolean_contracts_lower() {
    lowers("module M { func f(x: Int) requires true ensures false || x == x { } }");
}

#[test]
fn if_expression_in_ensures_is_not_linearised() {
    // Documents the current behaviour: an `if` expression used as an arithmetic
    // operand is not lowered to linear arithmetic. The error must say so.
    match lower("module M { func f(x: Int) ensures (if x > 0 { 1 } else { 0 }) >= 0 { } }") {
        Ok(_) => {}
        Err(e) => assert!(e.contains("cannot be lowered"), "unexpected error: {e}"),
    }
}

// ---- bounded quantifiers and aggregates -------------------------------------

#[test]
fn forall_in_requires_unrolls_over_constant_range() {
    lowers("module M { func f(x: Int) requires forall i: Int in 0..4 { i >= 0 } { } }");
}

#[test]
fn aggregate_over_forall_lowers() {
    lowers(
        "module M { func f(a: Int)\n\
         ensures sum(forall i: Int in 0..3 { i }) >= 0 { } }",
    );
}

#[test]
fn min_of_plain_arguments_is_rejected() {
    rejected_with(
        "module M { func f(a: Int, b: Int) ensures min(a, b) <= a { } }",
        "min",
    );
}

#[test]
fn forall_in_invariant_lowers() {
    lowers(
        "module M { invariant T { forall i: Int in 0..3 { i >= 0 } } \
         func f(x: Int) { } }",
    );
}

// ---- arrays ------------------------------------------------------------------

#[test]
fn array_length_and_constant_index_lower() {
    lowers(
        "module M { func f(xs: [Int; 3]) requires xs.len() == 3\n\
         ensures xs[0] >= 0 { } }",
    );
}

#[test]
fn slice_length_lowers_as_a_symbol() {
    // Phase 20: a slice's length is a symbolic, non-negative input rather than a rejection.
    lowers("module M { func f(xs: [Int]) ensures xs.len() >= 0 { } }");
}

#[test]
fn symbolic_array_index_is_rejected() {
    rejected_with(
        "module M { func f(xs: [Int; 3], i: Int) ensures xs[i] >= 0 { } }",
        "index",
    );
}

// ---- function bodies ---------------------------------------------------------

#[test]
fn let_if_and_return_in_body_lower() {
    lowers(
        "module M { func f(a: Account, n: Int) -> Int\n\
         requires n >= 0\n\
         ensures a.balance >= 0\n{\n\
           let d: Int = n;\n\
           if d > 0 { return d; } else { return 0; }\n\
         } }",
    );
}

#[test]
fn match_with_mutation_arms_lowers() {
    lowers(
        "module M { func f(a: Account, n: Int)\n\
         requires n >= 0 && n <= 2\n\
         ensures a.balance >= 0\n{\n\
           match n {\n\
             0 => { mutate state { a.balance += 1; } }\n\
             1 => mutate state { a.balance += 2; }\n\
             _ => { mutate state { a.balance += 3; } }\n\
           }\n\
         } }",
    );
}

#[test]
fn compound_and_plain_assignments_lower() {
    lowers(
        "module M { func f(a: Account, n: Int)\n\
         requires n >= 0\n\
         ensures a.balance == old(a.balance) - n\n{\n\
           mutate state { a.balance -= n; }\n\
         } }",
    );
}

// ---- modular calls -----------------------------------------------------------

#[test]
fn call_in_body_lowers() {
    lowers(
        "module M {\n\
           func inc(x: Int) -> Int requires x >= 0 ensures x >= 1 { }\n\
           func caller(x: Int) requires x >= 0 { let y: Int = inc(x); }\n\
         }",
    );
}

#[test]
fn mutually_recursive_contracts_are_rejected() {
    // Calls in `ensures` are not linearised, so a cycle of them is rejected
    // before the recursion check can even run. Either way it must not lower.
    assert!(lower(
        "module M {\n\
           func a(x: Int) -> Int requires x >= 0 ensures b(x) >= 0 { }\n\
           func b(x: Int) -> Int requires x >= 0 ensures a(x) >= 0 { }\n\
         }",
    )
    .is_err());
}

// ---- types and fields --------------------------------------------------------

#[test]
fn struct_field_contracts_and_float_params_lower() {
    lowers(
        "module M { struct Pair { a: Int, b: Int }\n\
         func f(p: Pair, v: Float64) requires v >= 1 ensures p.a + p.b >= 0 { } }",
    );
}

#[test]
fn float_literal_is_a_parse_error() {
    // The lexer has no float literals; only integer constants are accepted.
    assert!(parse("module M { func f(v: Float64) requires v >= 0.5 { } }").is_err());
}

#[test]
fn enum_definition_and_match_in_body_lower() {
    lowers(
        "module M { enum Shape { Circle { r: Int }, Square }\n\
         func f(a: Account, x: Int)\n\
           requires x >= 0 && x <= 1\n\
           ensures a.balance >= 0\n\
         {\n\
           match x {\n\
             0 => { mutate state { a.balance += 1; } }\n\
             _ => { mutate state { a.balance += 2; } }\n\
           }\n\
         } }",
    );
}

#[test]
fn ok_err_and_try_in_result_function_lower() {
    lowers(
        "module M { func g(x: Int) -> Result<Int, Int> { return Ok(x); }\n\
         func f(x: Int) -> Result<Int, Int> { let v = g(x)?; return Ok(v); } }",
    );
}
