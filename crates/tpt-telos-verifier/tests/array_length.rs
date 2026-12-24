//! `x.len()` in contracts lowers to the declared length of a fixed-size array (Phase 18).

use tpt_telos_ir::extract;
use tpt_telos_parser::parse;
use tpt_telos_verifier::verify;

fn verify_src(src: &str) -> bool {
    let modules = parse(src).expect("parse");
    let problems = extract(&modules).expect("extract");
    problems.iter().all(|p| verify(p).all_passed)
}

#[test]
fn array_length_fixture_verifies() {
    let src = std::fs::read_to_string("../../examples/array_length.telos").expect("fixture");
    assert!(
        verify_src(&src),
        "examples/array_length.telos should verify"
    );
}

#[test]
fn wrong_declared_length_is_refuted() {
    let src = r#"
module M {
    func first_four(data: [Int; 4])
        ensures data.len() == 5
    {
    }
}
"#;
    assert!(!verify_src(src));
}

#[test]
fn struct_field_length_is_used() {
    let src = r#"
module M {
    struct Frame {
        body: [Int; 6]
    }
    func f(fr: Frame)
        ensures fr.body.len() == 7
    {
    }
}
"#;
    assert!(!verify_src(src));
}

#[test]
fn len_on_slice_is_symbolic_not_rejected() {
    // A slice's length is an unknown input (Phase 20), so pinning it to a constant is
    // refuted rather than rejected: the caller may pass a slice of any length.
    let src = r#"
module M {
    func f(data: [Int])
        ensures data.len() == 4
    {
    }
}
"#;
    assert!(!verify_src(src));
}
