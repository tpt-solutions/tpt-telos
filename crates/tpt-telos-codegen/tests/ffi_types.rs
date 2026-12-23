//! FFI boundary types: `Float64` cells carry IEEE-754 bit patterns and nested structs are
//! flattened one cell per leaf (Phase 19). Uses `examples/ffi_types.telos`.

use tpt_telos_agent::{transpile_module, StaticAgent};
use tpt_telos_codegen::generate_project;
use tpt_telos_parser::parse;

fn project_files() -> std::collections::HashMap<String, String> {
    let src = std::fs::read_to_string("../../examples/ffi_types.telos").unwrap();
    let modules = parse(&src).unwrap();
    let agent = StaticAgent::new();
    let mut outcomes = Vec::new();
    for m in &modules {
        outcomes.extend(transpile_module(m, &agent).unwrap());
    }
    let project = generate_project(&modules, &outcomes).unwrap();
    project
        .files
        .into_iter()
        .map(|f| (f.path, f.contents))
        .collect()
}

#[test]
fn header_uses_uint64_cells_for_floats_and_flattens_nested_fields() {
    let files = project_files();
    let header = &files["go/telos_ffi.h"];
    // Mutated struct: every leaf is a pointer, and the float leaf is a uint64 bit pattern.
    assert!(
        header.contains(
            "void telos_Pricing_credit(int64_t* acct_balance, uint64_t* acct_rate_percent, int64_t amount);"
        ),
        "{header}"
    );
    // Value-only struct and a Float64 scalar: no pointers, the scalar is a bit pattern.
    assert!(
        header.contains(
            "void telos_Pricing_quote(int64_t acct_balance, uint64_t acct_rate_percent, uint64_t factor);"
        ),
        "{header}"
    );
}

#[test]
fn rust_export_reconstructs_nested_struct_from_bit_patterns() {
    let files = project_files();
    let rust = &files["rust/src/ffi.rs"];
    assert!(
        rust.contains(
            "let mut acct = Account { balance: unsafe { *acct_balance }, rate: Rate { percent: f64::from_bits(unsafe { *acct_rate_percent }) } };"
        ),
        "{rust}"
    );
    // The float leaf is written back as its bit pattern.
    assert!(
        rust.contains("unsafe { *acct_rate_percent = acct.rate.percent.to_bits(); }"),
        "{rust}"
    );
}

#[test]
fn rust_wrapper_for_go_function_passes_floats_as_cells() {
    let files = project_files();
    let rust = &files["rust/src/ffi.rs"];
    // Go writes both mutated leaves of `inv`, so the float one is a `&mut f64` temporary.
    assert!(
        rust.contains(
            "pub fn call_go_bill(inv_total: &mut i64, inv_tariff_percent: &mut f64, rate: f64)"
        ),
        "{rust}"
    );
    assert!(
        rust.contains("let mut __c_inv_tariff_percent: u64 = (*inv_tariff_percent).to_bits();"),
        "{rust}"
    );
    assert!(
        rust.contains("*inv_tariff_percent = f64::from_bits(__c_inv_tariff_percent);"),
        "{rust}"
    );
    assert!(rust.contains("rate.to_bits()"), "{rust}");
}

#[test]
fn go_side_converts_floats_with_math_bits() {
    let files = project_files();
    let go = &files["go/ffi.go"];
    assert!(go.contains("import \"math\""), "{go}");
    // Calling Rust: the nested float is copied out as its bit pattern and back.
    assert!(
        go.contains("c_acct_rate_percent := C.uint64_t(math.Float64bits(acct.Rate.Percent))"),
        "{go}"
    );
    assert!(
        go.contains("acct.Rate.Percent = math.Float64frombits(uint64(c_acct_rate_percent))"),
        "{go}"
    );
    // Exporting Go to Rust: the cells are rebuilt into a nested Go struct literal.
    assert!(
        go.contains("Tariff: Tariff{Percent: math.Float64frombits(uint64(*inv_tariff_percent))}"),
        "{go}"
    );
}
