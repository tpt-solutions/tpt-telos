//! Coverage for the StaticAgent's synthesis and counter-example repair paths
//! that the existing tests don't reach: equality/inequality synthesis from
//! `ensures`, the "cannot synthesize" error, the empty-counter-example
//! fallback, and field-level repair driven by a concrete model.

use std::collections::HashMap;

use tpt_telos_agent::static_agent::synthesize_from_ensures;
use tpt_telos_agent::{render_candidate, Candidate, CodeAgent, FuncSpec, StaticAgent};
use tpt_telos_parser::ast::Item;

fn spec(src: &str) -> FuncSpec {
    let modules = tpt_telos_parser::parse(src).expect("fixture parses");
    let module = &modules[0];
    let func = module
        .items
        .iter()
        .find_map(|i| match i {
            Item::Func(f) => Some(f.clone()),
            _ => None,
        })
        .expect("fixture has a func");
    FuncSpec::new(module.attributes.clone(), func)
}

fn render(c: &Candidate) -> String {
    render_candidate(c)
}

const EQ_BODYLESS: &str = "module M { func deposit(a: Account, amount: Int)\n\
    requires amount >= 0\n\
    ensures a.balance == old(a.balance) + amount\n\
    ; }";

const INEQ_BODYLESS: &str = "module M { func floor(a: Account, amount: Int)\n\
    ensures a.balance >= old(a.balance)\n\
    ; }";

const UNSYNTH_BODYLESS: &str = "module M { func odd(a: Account)\n\
    ensures a.balance * a.balance < 3\n\
    ; }";

#[test]
fn equality_ensures_synthesises_a_mutation() {
    let c = synthesize_from_ensures(&spec(EQ_BODYLESS));
    let text = render(&c);
    assert!(!c.stmts.is_empty(), "expected a synthesized body");
    assert!(
        text.contains("balance"),
        "expected balance mutation:\n{text}"
    );
}

#[test]
fn inequality_ensures_synthesises_a_bounded_mutation() {
    let c = synthesize_from_ensures(&spec(INEQ_BODYLESS));
    assert!(!c.stmts.is_empty(), "inequality should still yield a body");
}

#[test]
fn bodyless_unsupported_ensures_is_an_error_from_generate() {
    let err = StaticAgent::new()
        .generate(&spec(UNSYNTH_BODYLESS))
        .err()
        .expect("unsupported ensures should be rejected");
    assert!(err.contains("cannot synthesize a body for 'odd'"), "{err}");
}

#[test]
fn bodyless_function_without_ensures_yields_empty_body() {
    let src = "module M { func noop(a: Account) ; }";
    let c = StaticAgent::new()
        .generate(&spec(src))
        .expect("empty is fine");
    assert!(c.stmts.is_empty());
}

#[test]
fn generate_uses_the_developer_body_when_present() {
    let src = "module M { func f(a: Account, n: Int)\n\
        requires n >= 0\n\
        ensures a.balance == old(a.balance) + n\n\
        { mutate state { a.balance += n; } } }";
    let c = StaticAgent::new().generate(&spec(src)).expect("generate");
    assert_eq!(
        c.stmts.len(),
        1,
        "should keep the developer's single statement"
    );
}

/// A counter-example that breaks exactly one postcondition field must repair
/// that field: the expected post-value is `old(a.balance) + amount`.
#[test]
fn rewrite_repairs_the_field_the_counterexample_breaks() {
    let src = "module M { func f(a: Account, amount: Int)\n\
        requires amount >= 0\n\
        ensures a.balance == old(a.balance) + amount\n\
        { mutate state { a.balance += 0; } } }";
    let s = spec(src);
    // Repair only rewrites assignments that already exist, so seed the
    // previous attempt with the developer's (wrong) `a.balance += 0`.
    let prev = StaticAgent::new().generate(&s).expect("body is present");
    assert!(render(&prev).contains("+= 0"), "fixture should start wrong");

    // Pre-state balance 5, amount 3: the post-state must be 8, but the
    // counter-example reports 10 for `a.balance'`.
    let mut ce: HashMap<String, i64> = HashMap::new();
    ce.insert("a.balance".to_string(), 5);
    ce.insert("a.balance'".to_string(), 10);
    ce.insert("amount".to_string(), 3);

    let repaired = StaticAgent::new()
        .rewrite(&s, &prev, &ce)
        .expect("rewrite succeeds");
    let text = render(&repaired);
    assert!(
        text.contains("a.balance") && text.contains("amount") && !text.contains("+= 0"),
        "expected the balance assignment to be replaced:\n{text}"
    );
}

#[test]
fn rewrite_with_consistent_counterexample_resynthesises() {
    let s = spec(EQ_BODYLESS);
    let prev = Candidate { stmts: vec![] };
    // Every postcondition already holds in the model, so no field is isolated.
    let mut ce: HashMap<String, i64> = HashMap::new();
    ce.insert("a.balance".to_string(), 5);
    ce.insert("a.balance'".to_string(), 8);
    ce.insert("amount".to_string(), 3);
    let c = StaticAgent::new().rewrite(&s, &prev, &ce).expect("rewrite");
    assert!(!c.stmts.is_empty());
}

#[test]
fn rewrite_with_empty_counterexample_falls_back_to_synthesis() {
    let s = spec(EQ_BODYLESS);
    let prev = Candidate { stmts: vec![] };
    let c = StaticAgent::new()
        .rewrite(&s, &prev, &HashMap::new())
        .expect("rewrite");
    assert!(!c.stmts.is_empty());
}

#[test]
fn counterexample_with_negation_and_division_is_evaluated() {
    // Exercises the Neg / Div arms of the counterexample evaluator.
    let src = "module M { func f(a: Account, amount: Int)\n\
        ensures a.balance == -(old(a.balance) / 2) + amount\n\
        { mutate state { a.balance += 0; } } }";
    let s = spec(src);
    let prev = Candidate { stmts: vec![] };
    let mut ce: HashMap<String, i64> = HashMap::new();
    ce.insert("a.balance".to_string(), 10);
    ce.insert("a.balance'".to_string(), 0);
    ce.insert("amount".to_string(), 1);
    assert!(StaticAgent::new().rewrite(&s, &prev, &ce).is_ok());
}
