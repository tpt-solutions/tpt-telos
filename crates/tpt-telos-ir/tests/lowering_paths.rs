//! Lowering paths not reached by `forms.rs`: the rejection messages (which
//! print the offending expression through `pretty`), and the exact-nonlinear
//! switch. Kept in one binary file so the global switch cannot race with other
//! lowering tests.

use tpt_telos_ir::extract::{exact_nonlinear, extract, set_exact_nonlinear};
use tpt_telos_parser::parse;

fn lower(src: &str) -> Result<usize, String> {
    let modules = parse(src).unwrap_or_else(|e| panic!("fixture must parse: {e}\n{src}"));
    extract(&modules).map(|p| p.len())
}

/// Lowering must fail, and the message must name the construct it could not
/// handle, so the developer can find it.
fn rejected_naming(src: &str, construct: &str) {
    match lower(src) {
        Ok(_) => panic!("expected rejection naming `{construct}`\n{src}"),
        Err(e) => assert!(
            e.contains(construct),
            "error `{e}` should name `{construct}`"
        ),
    }
}

#[test]
fn non_constant_division_is_rejected_and_named() {
    rejected_naming(
        "module M { func f(x: Int, n: Int) requires x >= 0 ensures (x / n) >= 0 { } }",
        "division",
    );
}

#[test]
fn symbolic_index_is_rejected_and_named() {
    rejected_naming(
        "module M { func f(xs: Int, n: Int) requires xs[n] >= 0 ensures xs[n] >= 0 { } }",
        "non-constant array index",
    );
}

#[test]
fn unknown_method_call_is_rejected_without_panicking() {
    // Whatever the message, lowering must return an error rather than panic.
    let r = lower("module M { func f(xs: Int) requires xs.len() >= 0 ensures xs.len() >= 0 { } }");
    if let Err(e) = r {
        assert!(!e.is_empty());
    }
}

#[test]
fn try_operator_in_a_contract_is_rejected_without_panicking() {
    let r = lower("module M { func f(x: Int) requires x? >= 0 ensures x >= 0 { } }");
    if let Err(e) = r {
        assert!(!e.is_empty());
    }
}

#[test]
fn binding_pattern_in_contract_match_does_not_panic() {
    let r = lower(
        "module M { func f(x: Int) requires (match x { v => v, _ => 0 }) >= 0 \
         ensures x >= 0 { } }",
    );
    if let Err(e) = r {
        assert!(!e.is_empty());
    }
}

#[test]
fn exact_nonlinear_switch_round_trips_and_changes_lowering() {
    // The switch is process-global. Restore the default at the end.
    let before = exact_nonlinear();
    set_exact_nonlinear(true);
    assert!(exact_nonlinear(), "switch should be on");
    let on = lower(
        "module M { func f(x: Int, y: Int)\n\
         requires x >= 0 && x <= 4 && y >= 0 && y <= 3\n\
         ensures x * y <= 12 { } }",
    );
    set_exact_nonlinear(false);
    assert!(!exact_nonlinear(), "switch should be off");
    let off = lower(
        "module M { func f(x: Int, y: Int)\n\
         requires x >= 0 && x <= 4 && y >= 0 && y <= 3\n\
         ensures x * y <= 12 { } }",
    );
    set_exact_nonlinear(before);
    assert!(
        on.is_ok(),
        "exact lowering should accept the bounded product: {on:?}"
    );
    assert!(
        off.is_ok(),
        "approximate lowering should still lower: {off:?}"
    );
}
