//! The `requires` quick-fix must produce telos that parses, and must exclude
//! the counterexample it was derived from. The language has no `!` operator,
//! so the negated witness is written with `!=` and `||`.

use tpt_telos_lsp::analysis::{analyze, code_actions};

/// Insert a quick-fix's text before its 0-based line, as an editor would.
fn apply(src: &str, line: usize, new_text: &str) -> String {
    let mut lines: Vec<&str> = src.lines().collect();
    lines.insert(line, new_text.trim_end_matches('\n'));
    lines.join("\n")
}

#[test]
fn single_variable_witness_is_excluded_and_function_verifies() {
    let src = "module M {\n    func f(x: Int)\n        ensures x != 3\n    { }\n}\n";
    let fixes = code_actions(src);
    assert_eq!(fixes.len(), 1, "expected one suggestion: {fixes:?}");
    let fix = &fixes[0];
    assert!(fix.new_text.contains("requires x != 3"), "{}", fix.new_text);
    assert!(!fix.new_text.contains('!') || fix.new_text.contains("!="));

    let fixed = apply(src, fix.line, &fix.new_text);
    let reports = analyze(&fixed).expect("fixed source must parse");
    assert!(
        reports[0].verified,
        "fixed function should verify:\n{fixed}"
    );
}

#[test]
fn multi_variable_witness_is_negated_with_or_of_inequalities() {
    // Use a counterexample with two variables and check the suggested clause
    // is a disjunction of inequalities that parses and verifies as a premise.
    let src = "module M {\n    func g(a: Int, b: Int)\n        ensures a + b != 7\n    { }\n}\n";
    let fixes = code_actions(src);
    assert!(!fixes.is_empty(), "expected a suggestion");
    let text = &fixes[0].new_text;
    assert!(text.contains("requires"), "{text}");
    assert!(
        !text.contains("!("),
        "no `!(...)` negation may be emitted: {text}"
    );
    assert!(
        !text.contains("&&"),
        "negated conjunction must be a disjunction: {text}"
    );
    assert!(
        text.contains("||") || text.matches("!=").count() == 1,
        "{text}"
    );

    let fixed = apply(src, fixes[0].line, text);
    let before = analyze(src).expect("original source parses");
    let after = analyze(&fixed).expect("suggested clause must parse");

    // The fix only promises to exclude the witness it came from. Every
    // counterexample it was derived from must be gone after the clause is added.
    for (desc, witness) in &before[0].counterexamples {
        let still_present = after[0]
            .counterexamples
            .iter()
            .any(|(d, ce)| d == desc && ce == witness);
        assert!(
            !still_present,
            "witness {witness:?} for `{desc}` survived the quick-fix:\n{fixed}"
        );
    }
}

#[test]
fn multi_variable_fix_removes_witness_but_not_every_failure() {
    // `a + b != 7` fails on many points, so one excluded point is not a proof.
    // The fix must narrow the failure, not claim the function now verifies.
    let src = "module M {\n    func g(a: Int, b: Int)\n        ensures a + b != 7\n    { }\n}\n";
    let fixes = code_actions(src);
    let fixed = apply(src, fixes[0].line, &fixes[0].new_text);
    let after = analyze(&fixed).expect("fixed source parses");
    assert!(
        !after[0].verified,
        "one excluded point should not make `a + b != 7` verify:\n{fixed}"
    );
}
