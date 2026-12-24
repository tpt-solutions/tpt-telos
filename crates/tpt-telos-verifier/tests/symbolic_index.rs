//! A symbolic index `arr[i]` is allowed when `requires` bounds `i` to a small constant range
//! (Phase 20). The clause is split into one case per value of `i` (see `expand_symbolic_indices`).

use tpt_telos_ir::extract;
use tpt_telos_parser::parse;
use tpt_telos_verifier::verify;

fn verify_src(src: &str) -> bool {
    let modules = parse(src).expect("parse");
    let problems = extract(&modules).expect("extract");
    problems.iter().all(|p| verify(p).all_passed)
}

fn extract_err(src: &str) -> String {
    let modules = parse(src).expect("parse");
    extract(&modules).expect_err("extraction should fail")
}

#[test]
fn symbolic_index_fixture_verifies() {
    let src = std::fs::read_to_string("../../examples/symbolic_index.telos").expect("fixture");
    assert!(
        verify_src(&src),
        "examples/symbolic_index.telos should verify"
    );
}

#[test]
fn bounded_symbolic_index_verifies_when_every_element_is_known() {
    let src = r#"
module M {
    func f(arr: [Int; 4], i: Int)
        requires i >= 0 && i < 4
        requires arr[0] >= 0 && arr[1] >= 0 && arr[2] >= 0 && arr[3] >= 0
        ensures arr[i] >= 0
    {
    }
}
"#;
    assert!(verify_src(src));
}

#[test]
fn symbolic_index_is_refuted_when_one_element_is_unknown() {
    let src = r#"
module M {
    func f(arr: [Int; 4], i: Int)
        requires i >= 0 && i < 4
        requires arr[0] >= 0 && arr[1] >= 0 && arr[2] >= 0
        ensures arr[i] >= 0
    {
    }
}
"#;
    assert!(!verify_src(src));
}

#[test]
fn bounded_symbolic_index_into_a_slice_needs_the_full_length() {
    let src = r#"
module M {
    func f(xs: [Int], i: Int)
        requires i >= 0 && i < 3 && xs.len() >= 3
        requires xs[0] >= 0 && xs[1] >= 0 && xs[2] >= 0
        ensures xs[i] >= 0
    {
    }
}
"#;
    assert!(verify_src(src));

    // Only two elements are guaranteed, so `i == 2` could be out of bounds.
    let short = src.replace("xs.len() >= 3", "xs.len() >= 2");
    assert!(!verify_src(&short));
}

#[test]
fn unbounded_symbolic_index_is_still_rejected() {
    let src = r#"
module M {
    func f(arr: [Int; 4], i: Int)
        requires i >= 0
        ensures arr[i] >= 0
    {
    }
}
"#;
    let err = extract_err(src);
    assert!(
        err.contains("non-constant array index"),
        "unexpected error: {err}"
    );
}

#[test]
fn range_over_the_cap_is_still_rejected() {
    let src = r#"
module M {
    func f(arr: [Int; 100], i: Int)
        requires i >= 0 && i < 100
        ensures arr[i] >= 0
    {
    }
}
"#;
    let err = extract_err(src);
    assert!(
        err.contains("non-constant array index"),
        "unexpected error: {err}"
    );
}

#[test]
fn two_symbolic_indices_over_eight_elements_verify() {
    // Regression: a conclusion split into per-value disjunctions was refuted even though every
    // element is known. Each ensures is now stated per value, so this verifies.
    let elems = |name: &str| -> String {
        (0..8)
            .map(|k| format!("{name}[{k}] >= 0"))
            .collect::<Vec<_>>()
            .join(" && ")
    };
    let src = format!(
        r#"
module M {{
    func f(arr: [Int; 8], brr: [Int; 8], i: Int, j: Int)
        requires i >= 0 && i < 8 && j >= 0 && j < 8
        requires {}
        requires {}
        ensures arr[i] >= 0
        ensures brr[j] >= 0
    {{
    }}
}}
"#,
        elems("arr"),
        elems("brr")
    );
    assert!(verify_src(&src));
}

#[test]
fn symbolic_slice_index_in_requires_without_a_length_is_refuted() {
    // The premise reads `xs[i]` for some i in 0..3, which may be out of bounds for a short slice.
    let src = r#"
module M {
    func f(xs: [Int], i: Int)
        requires i >= 0 && i < 3 && xs[i] >= 0
        ensures xs[i] >= 0
    {
    }
}
"#;
    assert!(!verify_src(src));
}
