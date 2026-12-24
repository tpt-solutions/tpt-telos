//! Functions whose premises split into several branch problems (an `if`/`match`
//! in the body, or a `||` in `requires`).
//!
//! The IR names such problems `name[branch i]`. Every branch belongs to the
//! function, and the function verifies only when every branch verifies.

use tpt_telos_agent::{transpile_func, transpile_module, StaticAgent};

fn transpile_src(src: &str) -> Result<Vec<tpt_telos_agent::FuncOutcome>, String> {
    let modules = tpt_telos_parser::parse(src)?;
    let agent = StaticAgent::new();
    let mut out = Vec::new();
    for m in &modules {
        out.extend(transpile_module(m, &agent)?);
    }
    Ok(out)
}

#[test]
fn disjunctive_requires_transpiles() {
    let src = std::fs::read_to_string("../../examples/disjunction.telos").unwrap();
    let outcomes = transpile_src(&src).expect("disjunction.telos should transpile");
    let outcome = outcomes
        .iter()
        .find(|o| o.func_name == "increment_or_clamp")
        .expect("function outcome present");
    assert!(outcome.verified, "increment_or_clamp should verify");
    // Both `requires` branches contribute checks to the merged result.
    assert!(
        outcome.result.checks.len() >= 2,
        "expected checks from every branch"
    );
}

#[test]
fn match_with_mutation_arms_transpiles() {
    let src = std::fs::read_to_string("../../examples/match_mutate.telos").unwrap();
    let outcomes = transpile_src(&src).expect("match_mutate.telos should transpile");
    let outcome = outcomes
        .iter()
        .find(|o| o.func_name == "tally")
        .expect("function outcome present");
    assert!(outcome.verified, "tally should verify");
}

#[test]
fn if_else_body_transpiles_and_verifies() {
    let src = "module M {\n\
        struct Account { balance: Int }\n\
        func f(a: Account, n: Int)\n\
            requires n >= 0\n\
            ensures a.balance >= 0\n\
        {\n\
            if n > 0 {\n\
                mutate state { a.balance += n; }\n\
            } else {\n\
                mutate state { a.balance += 0; }\n\
            }\n\
        }\n\
    }";
    let outcomes = transpile_src(src).expect("transpiles");
    let outcome = &outcomes[0];
    assert!(
        outcome.verified,
        "both branches keep the balance non-negative"
    );
    assert!(!outcome.result.checks.is_empty());
}

#[test]
fn wrong_branch_is_caught_on_the_first_iteration() {
    // The else branch leaves the balance unchanged, so `ensures` fails there.
    // The developer's own body is verified first and must be reported as
    // failing, with a counterexample, rather than being accepted because the
    // other branch passes.
    let src = "module M {\n\
        struct Account { balance: Int }\n\
        func f(a: Account, n: Int)\n\
            requires n >= 0\n\
            ensures a.balance == old(a.balance) + 1\n\
        {\n\
            if n > 0 {\n\
                mutate state { a.balance += 1; }\n\
            } else {\n\
                mutate state { a.balance += 0; }\n\
            }\n\
        }\n\
    }";
    let modules = tpt_telos_parser::parse(src).unwrap();
    let outcome = transpile_func(&modules[0], 1, &StaticAgent::new()).unwrap();
    let first = &outcome.iterations[0];
    assert!(!first.passed, "developer body must fail on the else branch");
    assert!(
        first.counterexample.is_some(),
        "a counterexample must be reported"
    );
}
