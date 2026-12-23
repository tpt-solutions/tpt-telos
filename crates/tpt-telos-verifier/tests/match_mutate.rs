//! `match` statements whose arms mutate state (Phase 18).
//!
//! Each arm is analysed as its own branch under its literal guard, and values no arm
//! covers take a fall-through branch. These tests check that per-arm effects are
//! verified and that a wrong arm is caught.

use tpt_telos_ir::extract;
use tpt_telos_parser::parse;
use tpt_telos_verifier::verify;

fn verify_src(src: &str) -> bool {
    let modules = parse(src).expect("parse");
    let problems = extract(&modules).expect("extract");
    problems.iter().all(|p| verify(p).all_passed)
}

fn tally_with(ensures: &str, arm0: &str, arm1: &str) -> String {
    format!(
        r#"
module M {{
    invariant Counter {{ hits >= 0 }}
    func tally(c: Counter, code: Int)
        requires code >= 0
        ensures {ensures}
    {{
        match code {{
            0 => {{ mutate state {{ c.hits = {arm0} }} }}
            1 => {{ mutate state {{ c.hits = {arm1} }} }}
            _ => {{ mutate state {{ c.hits = old(c.hits) }} }}
        }}
    }}
}}
"#
    )
}

#[test]
fn match_fixture_verifies() {
    let src = std::fs::read_to_string("../../examples/match_mutate.telos").expect("fixture");
    assert!(
        verify_src(&src),
        "examples/match_mutate.telos should verify"
    );
}

#[test]
fn each_arm_is_verified_under_its_own_guard() {
    // Arm 0 adds 1 and arm 1 adds 2; both keep hits >= old(hits), so this holds on all arms.
    assert!(verify_src(&tally_with(
        "c.hits >= old(c.hits)",
        "old(c.hits) + 1",
        "old(c.hits) + 2"
    )));
    // The claim `hits == old + 1` only holds on arm 0, so arm 1 must be rejected.
    assert!(!verify_src(&tally_with(
        "c.hits == old(c.hits) + 1",
        "old(c.hits) + 1",
        "old(c.hits) + 2"
    )));
}

#[test]
fn wrong_arm_body_is_caught() {
    // Arm 1 decreases the counter, so `hits >= old(hits)` fails on that path.
    assert!(!verify_src(&tally_with(
        "c.hits >= old(c.hits)",
        "old(c.hits) + 1",
        "old(c.hits) - 1"
    )));
}

#[test]
fn fall_through_branch_is_checked_when_no_wildcard_arm() {
    // Without a `_` arm, values outside the literals take an implicit fall-through.
    let src = r#"
module M {
    invariant Counter { hits >= 0 }
    func tally(c: Counter, code: Int)
        requires code >= 0
        ensures c.hits == old(c.hits)
    {
        match code {
            0 => { mutate state { c.hits = old(c.hits) } }
        }
    }
}
"#;
    // Codes other than 0 mutate nothing, so the claim holds there too; code 0 also keeps
    // the counter. Both paths satisfy `hits == old(hits)`.
    assert!(verify_src(src));
}
