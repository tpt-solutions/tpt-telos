//! Lowering of the Phase 20 fixtures: checks the IR shape each construct produces, not just
//! whether it lowers. Verdicts are covered by the verifier tests and the CLI tests.

use std::collections::BTreeSet;
use tpt_telos_ir::{extract, Relation, VerificationProblem};
use tpt_telos_parser::parse;

fn lower_fixture(path: &str) -> Vec<VerificationProblem> {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let modules = parse(&src).unwrap_or_else(|e| panic!("parse {path}: {e}"));
    extract(&modules).unwrap_or_else(|e| panic!("extract {path}: {e}"))
}

fn problems_for<'a>(
    problems: &'a [VerificationProblem],
    func: &str,
) -> Vec<&'a VerificationProblem> {
    problems.iter().filter(|p| p.func_name == func).collect()
}

fn has_conclusion_starting(problems: &[&VerificationProblem], prefix: &str) -> bool {
    problems
        .iter()
        .flat_map(|p| p.conclusions.iter())
        .any(|c| c.description.starts_with(prefix))
}

#[test]
fn slice_length_becomes_a_non_negative_symbol() {
    let problems = lower_fixture("../../examples/slice_len.telos");
    let non_negative = problems_for(&problems, "non_negative");
    assert!(!non_negative.is_empty(), "non_negative should lower");
    let has_fact = non_negative.iter().any(|p| {
        p.premises.iter().any(|constraint| {
            let lin = &constraint.0;
            matches!(constraint.1, Relation::Ge)
                && lin.terms.len() == 1
                && lin.terms[0].0 == "xs#len"
                && lin.terms[0].1 == 1
                && lin.constant == 0
        })
    });
    assert!(has_fact, "expected the premise `xs#len >= 0`");
}

#[test]
fn slice_index_produces_a_bounds_obligation_only_for_the_slice() {
    let problems = lower_fixture("../../examples/slice_index.telos");
    let first_three = problems_for(&problems, "first_three");
    assert!(
        has_conclusion_starting(&first_three, "index `xs[2]` is within the slice"),
        "first_three should carry the obligation for xs[2]"
    );
    let fixed_third = problems_for(&problems, "fixed_third");
    assert!(
        !has_conclusion_starting(&fixed_third, "index "),
        "a fixed-size array index needs no obligation"
    );
}

#[test]
fn symbolic_index_is_split_into_one_case_per_value() {
    let problems = lower_fixture("../../examples/symbolic_index.telos");
    let all_known = problems_for(&problems, "all_known");
    assert!(!all_known.is_empty(), "all_known should lower");
    // Each case assumes `i == k` for one value k of the bounded range 0..4.
    let cases: BTreeSet<i64> = all_known
        .iter()
        .flat_map(|p| p.premises.iter())
        .filter(|c| matches!(c.1, Relation::Eq) && c.0.terms.len() == 1)
        .filter(|c| c.0.terms[0].0 == "i" && c.0.terms[0].1 == 1)
        .map(|c| -c.0.constant)
        .collect();
    assert_eq!(cases, (0..4).collect::<BTreeSet<i64>>());
}

#[test]
fn broken_slice_index_fixture_lowers_to_a_failing_obligation() {
    let problems = lower_fixture("../../examples/slice_index_broken.telos");
    let third = problems_for(&problems, "third");
    assert!(
        has_conclusion_starting(&third, "index `xs[2]` is within the slice"),
        "the broken fixture should carry the obligation"
    );
}

#[test]
fn broken_symbolic_index_fixture_states_the_failing_case() {
    let problems = lower_fixture("../../examples/symbolic_index_broken.telos");
    let partial = problems_for(&problems, "partial");
    assert!(
        has_conclusion_starting(&partial, "ensures: arr[3] >= 0"),
        "the case i == 3 should be stated with the index substituted"
    );
}
