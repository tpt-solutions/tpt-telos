//! Integration tests for the `telos` CLI binary.
//!
//! Drives the compiled binary (`CARGO_BIN_EXE_telos`) for `verify`, `transpile`,
//! and `build`, covering success, verification-failure, and malformed-file exit
//! codes and output.

use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_telos");
const WALLET: &str = "../../examples/wallet.telos";
const BROKEN: &str = "../../examples/broken.telos";

fn run(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(BIN)
        .args(args)
        .output()
        .expect("failed to run telos");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    (out.status.success(), stdout, stderr)
}

fn write_temp(name: &str, contents: &str) -> PathBuf {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, contents).unwrap();
    path
}

#[test]
fn verify_succeeds_on_valid_module() {
    let (ok, stdout, _) = run(&["verify", WALLET]);
    assert!(ok, "verify should exit 0 on a valid module");
    assert!(
        stdout.contains("PASS"),
        "expected PASS in output:\n{stdout}"
    );
    assert!(
        stdout.contains("all constraints satisfied"),
        "expected success summary:\n{stdout}"
    );
}

#[test]
fn verify_fails_on_broken_module() {
    let (ok, stdout, _) = run(&["verify", BROKEN]);
    assert!(!ok, "verify should exit non-zero on a failing module");
    assert!(
        stdout.contains("FAIL"),
        "expected FAIL in output:\n{stdout}"
    );
    assert!(
        stdout.contains("verification failed"),
        "expected failure summary:\n{stdout}"
    );
}

#[test]
fn verify_reports_error_on_malformed_file() {
    let path = write_temp(
        "telos_cli_malformed.telos",
        "module M { func f(x: T) requires @ }",
    );
    let (ok, _, stderr) = run(&["verify", path.to_str().unwrap()]);
    assert!(!ok, "verify should exit non-zero on a malformed file");
    assert!(
        stderr.contains("error"),
        "expected an error on stderr:\n{stderr}"
    );
}

#[test]
fn transpile_emits_rust_to_stdout() {
    let (ok, stdout, stderr) = run(&["transpile", WALLET]);
    assert!(ok, "transpile should exit 0: {stderr}");
    assert!(
        stdout.contains("pub fn transfer"),
        "expected generated Rust:\n{stdout}"
    );
}

#[test]
fn transpile_writes_to_output_file() {
    let path = std::env::temp_dir().join("telos_cli_transpile_out.rs");
    let (ok, _, stderr) = run(&["transpile", WALLET, "--out", path.to_str().unwrap()]);
    assert!(ok, "transpile --out should exit 0: {stderr}");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.contains("pub fn transfer"),
        "output file missing generated Rust:\n{written}"
    );
}

#[test]
fn build_compiles_generated_rust() {
    // Use a unique temp dir so parallel test runs don't collide.
    let dir = std::env::temp_dir().join(format!("telos_cli_build_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&["build", WALLET, "--out-dir", dir.to_str().unwrap()]);
    assert!(ok, "build should exit 0:\n{stderr}");
    assert!(
        stdout.contains("compiles successfully"),
        "expected successful compile:\n{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_reports_error_on_malformed_file() {
    let path = write_temp("telos_cli_malformed2.telos", "module M { func f(@) }");
    let (ok, _, stderr) = run(&["parse", path.to_str().unwrap()]);
    assert!(!ok, "parse should exit non-zero on a malformed file");
    assert!(stderr.contains("error"), "expected an error: {stderr}");
}

#[test]
fn project_generates_dual_backend_tree() {
    let dir = std::env::temp_dir().join(format!("telos_cli_project_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "project",
        "../../examples/microservice.telos",
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    assert!(ok, "project should exit 0: {stderr}");
    assert!(
        stdout.contains("Backends: rust=true go=true"),
        "expected dual-backend summary:\n{stdout}"
    );
    assert!(dir.join("rust/src/lib.rs").exists(), "missing rust lib.rs");
    assert!(dir.join("go/service.go").exists(), "missing go service.go");
    assert!(dir.join("go/go.mod").exists(), "missing go.mod");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eject_writes_manifest_and_project() {
    let dir = std::env::temp_dir().join(format!("telos_cli_eject_{}", std::process::id()));
    let (ok, _, stderr) = run(&[
        "eject",
        "../../examples/microservice.telos",
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    assert!(ok, "eject should exit 0: {stderr}");
    let manifest = std::fs::read_to_string(dir.join("telos-eject.json")).unwrap();
    assert!(
        manifest.contains("ejected"),
        "manifest should list ejected fns"
    );
    assert!(dir.join("rust/src/lib.rs").exists(), "missing rust lib.rs");
    assert!(dir.join("go/service.go").exists(), "missing go service.go");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- --strict-rt tests ----

#[test]
fn strict_rt_fails_on_real_time_go_conflict() {
    let path = write_temp(
        "telos_cli_strict_rt_conflict.telos",
        "@boundary(real_time, network_io) module Ctrl { func tick(x: Int) { } }",
    );
    let dir = std::env::temp_dir().join(format!("telos_cli_strict_rt_{}", std::process::id()));
    let (ok, _, stderr) = run(&[
        "project",
        path.to_str().unwrap(),
        "--out-dir",
        dir.to_str().unwrap(),
        "--strict-rt",
    ]);
    assert!(
        !ok,
        "project --strict-rt should exit non-zero on real_time+Go conflict"
    );
    assert!(
        stderr.contains("strict-rt"),
        "expected strict-rt error message:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn strict_rt_passes_without_conflict() {
    let path = write_temp(
        "telos_cli_strict_rt_clean.telos",
        "@boundary(real_time) module Ctrl { func tick(x: Int) { } }",
    );
    let dir =
        std::env::temp_dir().join(format!("telos_cli_strict_rt_clean_{}", std::process::id()));
    let (ok, _, stderr) = run(&[
        "project",
        path.to_str().unwrap(),
        "--out-dir",
        dir.to_str().unwrap(),
        "--strict-rt",
    ]);
    assert!(
        ok,
        "project --strict-rt should pass when no conflict:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn verify_shows_interval_bounded_tag() {
    let (ok, stdout, _) = run(&["verify", "../../examples/interval.telos"]);
    assert!(ok, "verify should exit 0 on interval.telos");
    assert!(
        stdout.contains("[interval-bounded]"),
        "expected [interval-bounded] tag:\n{stdout}"
    );
}

#[test]
fn init_creates_scaffold_file() {
    let path = std::env::temp_dir().join(format!("telos_cli_init_{}.telos", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "init",
        "--module",
        "Ledger",
        "--out",
        path.to_str().unwrap(),
    ]);
    assert!(ok, "init should exit 0: {stderr}");
    assert!(
        stdout.contains("Scaffolded"),
        "expected scaffold message:\n{stdout}"
    );
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(
        content.contains("module Ledger"),
        "generated file should contain module Ledger:\n{content}"
    );
    assert!(
        content.contains("func increment"),
        "generated file should contain a func:\n{content}"
    );
    let _ = std::fs::remove_file(&path);
}

/// All `init --template` options must produce a parseable, verifiable module.
#[test]
fn init_templates_all_verify() {
    for template in [
        "simple",
        "dual-backend",
        "eject",
        "real-time",
        "python-ml",
        "cross-module",
    ] {
        let path = std::env::temp_dir().join(format!(
            "telos_cli_init_{}_{}.telos",
            template,
            std::process::id()
        ));
        let (ok, _, stderr) = run(&[
            "init",
            "--module",
            "Demo",
            "--template",
            template,
            "--out",
            path.to_str().unwrap(),
        ]);
        assert!(ok, "init --template {template} should exit 0: {stderr}");
        let (vok, _, vstderr) = run(&["verify", path.to_str().unwrap()]);
        assert!(
            vok,
            "init --template {template} output should verify:\n{vstderr}"
        );
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn init_rejects_unknown_template() {
    let path =
        std::env::temp_dir().join(format!("telos_cli_init_bad_{}.telos", std::process::id()));
    let (ok, _, stderr) = run(&[
        "init",
        "--module",
        "Demo",
        "--template",
        "nope",
        "--out",
        path.to_str().unwrap(),
    ]);
    assert!(!ok, "init should exit non-zero on unknown template");
    assert!(
        stderr.contains("unknown template"),
        "expected unknown-template error:\n{stderr}"
    );
    let _ = std::fs::remove_file(&path);
}

/// `telos new` scaffolds a project directory (module + README) that verifies.
#[test]
fn new_scaffolds_verifiable_project() {
    let dir = std::env::temp_dir().join(format!("telos_cli_new_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (ok, _, stderr) = run(&[
        "new",
        "--name",
        "MyProj",
        "--out-dir",
        dir.to_str().unwrap(),
        "--template",
        "simple",
    ]);
    assert!(ok, "new should exit 0: {stderr}");
    let telos = dir.join("MyProj.telos");
    let readme = dir.join("README.md");
    assert!(telos.exists(), "expected {telos:?}");
    assert!(readme.exists(), "expected {readme:?}");
    let (vok, _, vstderr) = run(&["verify", telos.to_str().unwrap()]);
    assert!(vok, "scaffolded project should verify:\n{vstderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- --json output tests ----

#[test]
fn verify_json_outputs_valid_json() {
    let (ok, stdout, _) = run(&["verify", WALLET, "--json"]);
    assert!(ok, "verify --json should exit 0 on valid module");
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("stdout should be valid JSON");
    assert_eq!(v["passed"], true, "passed should be true");
    assert!(
        v["functions"].is_array(),
        "functions should be an array:\n{stdout}"
    );
    let funcs = v["functions"].as_array().unwrap();
    assert!(
        !funcs.is_empty(),
        "should have at least one function result"
    );
    assert!(
        funcs[0]["func_name"].is_string(),
        "func_name should be a string"
    );
    assert!(funcs[0]["checks"].is_array(), "checks should be an array");
}

#[test]
fn verify_json_on_broken_module() {
    let (ok, stdout, _) = run(&["verify", BROKEN, "--json"]);
    assert!(!ok, "verify --json should exit non-zero on broken module");
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("stdout should be valid JSON");
    assert_eq!(v["passed"], false, "passed should be false");
    let funcs = v["functions"].as_array().unwrap();
    let has_fail = funcs
        .iter()
        .any(|f| !f["all_passed"].as_bool().unwrap_or(true));
    assert!(
        has_fail,
        "at least one function should have all_passed=false"
    );
}

#[test]
fn build_json_outputs_proof_hash() {
    let dir = std::env::temp_dir().join(format!("telos_cli_build_json_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "build",
        WALLET,
        "--out-dir",
        dir.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok, "build --json should exit 0:\n{stderr}");
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("stdout should be valid JSON");
    assert!(v["proof_hash"].is_string(), "proof_hash should be a string");
    assert!(
        v["proof_hash"].as_str().unwrap().starts_with("sha256:"),
        "proof_hash should start with sha256:"
    );
    assert!(v["out_dir"].is_string(), "out_dir should be a string");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn verify_manifest_passes_for_intact_build() {
    let dir =
        std::env::temp_dir().join(format!("telos_cli_verify_manifest_{}", std::process::id()));
    // First build to generate the proof manifest.
    let (ok, _, stderr) = run(&["build", WALLET, "--out-dir", dir.to_str().unwrap()]);
    assert!(ok, "build should exit 0:\n{stderr}");
    let manifest_path = dir.join("telos-proof.json");
    assert!(manifest_path.exists(), "telos-proof.json should exist");

    // Now verify-manifest against the same source.
    let (ok, stdout, stderr) = run(&["verify-manifest", manifest_path.to_str().unwrap(), WALLET]);
    assert!(ok, "verify-manifest should exit 0:\n{stderr}");
    assert!(
        stdout.contains("MANIFEST OK"),
        "expected MANIFEST OK:\n{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmt_stdout_is_idempotent() {
    // Formatting an already-formatted file should be a no-op: fmt(fmt(x)) == fmt(x).
    let (ok, once, stderr) = run(&["fmt", WALLET, "--stdout"]);
    assert!(ok, "fmt --stdout should exit 0:\n{stderr}");
    assert!(!once.is_empty(), "formatted output should not be empty");

    let path = write_temp(
        &format!("telos_fmt_once_{}.telos", std::process::id()),
        &once,
    );
    let (ok, twice, stderr) = run(&["fmt", path.to_str().unwrap(), "--stdout"]);
    assert!(ok, "fmt --stdout (pass 2) should exit 0:\n{stderr}");
    assert_eq!(once, twice, "formatting should be idempotent");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn fmt_check_reports_changes_needed_then_passes_after_writing() {
    let (_, stdout, stderr) = run(&["fmt", WALLET, "--stdout"]);
    assert!(
        stderr.is_empty(),
        "fmt --stdout should not error:\n{stderr}"
    );
    let path = write_temp(
        &format!("telos_fmt_check_{}.telos", std::process::id()),
        &stdout,
    );

    // Already-canonical file: --check should pass (exit 0) and not modify it.
    let (ok, _, stderr) = run(&["fmt", path.to_str().unwrap(), "--check"]);
    assert!(
        ok,
        "fmt --check on canonical input should exit 0:\n{stderr}"
    );

    // Reformat in place, then re-run --check: still exit 0.
    let (ok, _, stderr) = run(&["fmt", path.to_str().unwrap()]);
    assert!(ok, "fmt (write) should exit 0:\n{stderr}");
    let (ok, _, stderr) = run(&["fmt", path.to_str().unwrap(), "--check"]);
    assert!(ok, "fmt --check after formatting should exit 0:\n{stderr}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn fmt_check_fails_on_malformed_file() {
    let path = write_temp(
        &format!("telos_fmt_malformed_{}.telos", std::process::id()),
        "this is not valid telos source {{{",
    );
    let (ok, _, stderr) = run(&["fmt", path.to_str().unwrap(), "--check"]);
    assert!(!ok, "fmt --check on malformed input should exit non-zero");
    assert!(!stderr.is_empty(), "expected a parse error message");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn doctor_runs_and_reports_json() {
    let (ok, stdout, stderr) = run(&["doctor", "--json"]);
    assert!(ok, "doctor --json should exit 0:\n{stderr}");
    let v: serde_json::Value = serde_json::from_str(&stdout).expect("stdout should be valid JSON");
    let checks = v.as_array().expect("doctor --json should output an array");
    let tools: Vec<&str> = checks.iter().map(|c| c["tool"].as_str().unwrap()).collect();
    assert!(tools.contains(&"go"));
    assert!(tools.contains(&"gofmt"));
    assert!(tools.contains(&"z3"));
    for c in checks {
        assert!(c["found"].is_boolean(), "found should be a bool: {c}");
    }
}

#[test]
fn doctor_runs_human_readable() {
    let (ok, stdout, stderr) = run(&["doctor"]);
    assert!(ok, "doctor should exit 0:\n{stderr}");
    assert!(
        stdout.contains("go"),
        "expected `go` in doctor output:\n{stdout}"
    );
    assert!(
        stdout.contains("gofmt"),
        "expected `gofmt` in doctor output:\n{stdout}"
    );
    assert!(
        stdout.contains("z3"),
        "expected `z3` in doctor output:\n{stdout}"
    );
}

// ---------------------------------------------------------------------------
// Phase 17: equality-substitution example fixtures
// ---------------------------------------------------------------------------

const LEDGER: &str = "../../examples/ledger.telos";
const RATE_LIMITER: &str = "../../examples/rate_limiter.telos";
const QUOTA: &str = "../../examples/quota.telos";

#[test]
fn verify_ledger_passes() {
    let (ok, stdout, _) = run(&["verify", LEDGER]);
    assert!(ok, "ledger.telos should verify cleanly:\n{stdout}");
    assert!(
        stdout.contains("all constraints satisfied"),
        "expected success summary:\n{stdout}"
    );
}

#[test]
fn verify_rate_limiter_passes() {
    let (ok, stdout, _) = run(&["verify", RATE_LIMITER]);
    assert!(ok, "rate_limiter.telos should verify cleanly:\n{stdout}");
    assert!(
        stdout.contains("all constraints satisfied"),
        "expected success summary:\n{stdout}"
    );
}

#[test]
fn verify_quota_passes() {
    let (ok, stdout, _) = run(&["verify", QUOTA]);
    assert!(ok, "quota.telos should verify cleanly:\n{stdout}");
    assert!(
        stdout.contains("all constraints satisfied"),
        "expected success summary:\n{stdout}"
    );
}

#[test]
fn go_enum_fixture_generates_tagged_unions_that_compile() {
    // Enums are emitted as Go tagged unions; `--check` compiles the generated Go.
    let dir = std::env::temp_dir().join(format!("telos_cli_go_enum_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "project",
        "../../examples/go_enum.telos",
        "--out-dir",
        dir.to_str().unwrap(),
        "--check",
    ]);
    assert!(ok, "project --check should succeed:\n{stdout}\n{stderr}");
    let go = std::fs::read_to_string(dir.join("go/service.go")).expect("service.go");
    assert!(
        go.contains("type EventKind int"),
        "missing discriminant:\n{go}"
    );
    assert!(
        go.contains("type EventDisconnected struct{}"),
        "missing unit variant:\n{go}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rust_enum_fixture_generates_rust_enums_that_compile() {
    // Enums are emitted as Rust enums; `--check` compiles the generated Rust.
    let dir = std::env::temp_dir().join(format!("telos_cli_rust_enum_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "project",
        "../../examples/rust_enum.telos",
        "--out-dir",
        dir.to_str().unwrap(),
        "--check",
    ]);
    assert!(ok, "project --check should succeed:\n{stdout}\n{stderr}");
    let rs = std::fs::read_to_string(dir.join("rust/src/lib.rs")).expect("lib.rs");
    assert!(rs.contains("pub enum Entry {"), "missing Rust enum:\n{rs}");
    assert!(
        rs.contains("Deposit {\n        amount: i64,"),
        "missing struct-like variant:\n{rs}"
    );
    assert!(rs.contains("    Closed,"), "missing unit variant:\n{rs}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// `telos parse`: human and JSON output, and the pretty-printer round trip.
// ---------------------------------------------------------------------------

#[test]
fn parse_human_output_renders_module_and_contracts() {
    let (ok, stdout, stderr) = run(&["parse", WALLET]);
    assert!(ok, "parse should exit 0:\n{stderr}");
    assert!(
        stdout.contains("module PaymentGateway"),
        "expected module header:\n{stdout}"
    );
    assert!(stdout.contains("func transfer"), "expected func:\n{stdout}");
    assert!(stdout.contains("requires"), "expected requires:\n{stdout}");
    assert!(stdout.contains("ensures"), "expected ensures:\n{stdout}");
    assert!(
        stdout.contains("mutate state"),
        "expected mutate:\n{stdout}"
    );
}

#[test]
fn parse_json_outputs_module_and_function_names() {
    let (ok, stdout, stderr) = run(&["parse", WALLET, "--json"]);
    assert!(ok, "parse --json should exit 0:\n{stderr}");
    let v: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("parse --json is not valid JSON ({e}):\n{stdout}"));
    assert!(
        stdout.contains("PaymentGateway"),
        "missing module:\n{stdout}"
    );
    assert!(stdout.contains("transfer"), "missing function:\n{stdout}");
    assert!(!v.is_null(), "expected a JSON value");
}

/// Pretty-printing a parsed module and parsing it again must be a fixed point.
/// This exercises the renderer over the full range of expression, statement
/// and item forms present in the example fixtures.
#[test]
fn parse_pretty_print_is_idempotent_across_fixtures() {
    let fixtures = [
        "../../examples/wallet.telos",
        "../../examples/disjunction.telos",
        "../../examples/match_mutate.telos",
        "../../examples/nested.telos",
        "../../examples/go_enum.telos",
        "../../examples/rust_enum.telos",
        "../../examples/cryptocurrency.telos",
        "../../examples/ffi_types.telos",
        "../../examples/slice_len.telos",
        "../../examples/slice_index.telos",
        "../../examples/symbolic_index.telos",
    ];
    for fixture in fixtures {
        let (ok, first, stderr) = run(&["parse", fixture]);
        assert!(ok, "parse {fixture} failed:\n{stderr}");
        let tmp = write_temp(
            &format!(
                "telos_cli_roundtrip_{}_{}.telos",
                std::process::id(),
                fixture.replace(['/', '.'], "_")
            ),
            &first,
        );
        let (ok, second, stderr) = run(&["parse", tmp.to_str().unwrap()]);
        let _ = std::fs::remove_file(&tmp);
        assert!(
            ok,
            "re-parse of pretty-printed {fixture} failed:\n{stderr}\n{first}"
        );
        assert_eq!(
            first, second,
            "pretty-printer is not idempotent for {fixture}"
        );
    }
}

// ---------------------------------------------------------------------------
// `telos verify`: disjunction groups in JSON output.
// ---------------------------------------------------------------------------

#[test]
fn verify_json_reports_or_groups_for_disjunctions() {
    let (_ok, stdout, stderr) = run(&["verify", "../../examples/disjunction.telos", "--json"]);
    let _ = stderr;
    let v: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("verify --json is not valid JSON ({e}):\n{stdout}"));
    assert!(
        stdout.contains("or_group"),
        "expected or_group entries for disjunctive contracts:\n{stdout}"
    );
    assert!(!v.is_null());
}

#[test]
fn verify_rejects_unknown_solver() {
    let (ok, _stdout, stderr) = run(&["verify", WALLET, "--solver", "bogus"]);
    assert!(!ok, "unknown solver should fail");
    assert!(
        stderr.to_lowercase().contains("solver"),
        "expected solver error:\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// `telos verify-manifest`: source drift must be detected.
// ---------------------------------------------------------------------------

#[test]
fn verify_manifest_detects_source_drift() {
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("telos_cli_drift_{pid}"));
    let src = std::env::temp_dir().join(format!("telos_cli_drift_src_{pid}.telos"));
    std::fs::write(&src, std::fs::read_to_string(WALLET).unwrap()).unwrap();

    let (ok, _, stderr) = run(&[
        "build",
        src.to_str().unwrap(),
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    assert!(ok, "build should exit 0:\n{stderr}");
    let manifest = dir.join("telos-proof.json");

    // Edit the source after the manifest was written.
    std::fs::write(
        &src,
        std::fs::read_to_string(&src).unwrap() + "\n// drifted\n",
    )
    .unwrap();

    let (ok, stdout, stderr) = run(&[
        "verify-manifest",
        manifest.to_str().unwrap(),
        src.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&src);
    assert!(
        !ok,
        "verify-manifest should fail on drifted source:\n{stdout}"
    );
    assert!(
        stderr.contains("TAMPERED") && stderr.contains("source hash MISMATCH"),
        "expected source-hash mismatch report:\n{stderr}"
    );
}

#[test]
fn verify_manifest_reports_missing_manifest() {
    let (ok, _stdout, stderr) = run(&["verify-manifest", "does/not/exist.json", WALLET]);
    assert!(!ok, "missing manifest should fail");
    assert!(
        stderr.contains("cannot read"),
        "expected read error:\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// `telos eject --func`: unknown function names are rejected up front.
// ---------------------------------------------------------------------------

#[test]
fn eject_rejects_unknown_function_name() {
    let dir = std::env::temp_dir().join(format!("telos_cli_eject_missing_{}", std::process::id()));
    let (ok, _stdout, stderr) = run(&[
        "eject",
        WALLET,
        "--func",
        "no_such_function",
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!ok, "eject with unknown --func should fail");
    assert!(
        stderr.contains("no_such_function"),
        "expected the missing name in the error:\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// `telos completions`.
// ---------------------------------------------------------------------------

#[test]
fn completions_emit_script_for_bash() {
    let (ok, stdout, stderr) = run(&["completions", "bash"]);
    assert!(ok, "completions bash should exit 0:\n{stderr}");
    assert!(
        stdout.contains("telos"),
        "completion script should name the binary:\n{stdout}"
    );
}

// ---------------------------------------------------------------------------
// `telos eject`: JSON output, eject-all, and the strict-rt gate.
// ---------------------------------------------------------------------------

#[test]
fn eject_json_outputs_valid_json() {
    let dir = std::env::temp_dir().join(format!("telos_cli_eject_json_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "eject",
        "../../examples/eject.telos",
        "--out-dir",
        dir.to_str().unwrap(),
        "--json",
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "eject --json should exit 0:\n{stderr}");
    let _: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("eject --json is not valid JSON ({e}):\n{stdout}"));
    assert!(
        stdout.contains("withdraw"),
        "expected ejected function:\n{stdout}"
    );
}

#[test]
fn eject_without_func_ejects_every_function() {
    let dir = std::env::temp_dir().join(format!("telos_cli_eject_all_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&["eject", WALLET, "--out-dir", dir.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "eject without --func should exit 0:\n{stderr}");
    assert!(
        stdout.contains("Ejected 1 function(s)"),
        "expected one function ejected:\n{stdout}"
    );
    assert!(
        stdout.contains("transfer"),
        "expected transfer listed:\n{stdout}"
    );
}

#[test]
fn eject_strict_rt_fails_on_real_time_go_conflict() {
    let path = write_temp(
        "telos_cli_eject_strict_rt.telos",
        "@boundary(real_time, network_io) module Ctrl { func tick(x: Int) { } }",
    );
    let dir = std::env::temp_dir().join(format!("telos_cli_eject_rt_{}", std::process::id()));
    let (ok, _, stderr) = run(&[
        "eject",
        path.to_str().unwrap(),
        "--out-dir",
        dir.to_str().unwrap(),
        "--strict-rt",
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !ok,
        "eject --strict-rt should fail on real_time+Go conflict"
    );
    assert!(
        stderr.contains("strict-rt"),
        "expected strict-rt error:\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// `telos project --json`.
// ---------------------------------------------------------------------------

#[test]
fn project_json_outputs_valid_json() {
    let dir = std::env::temp_dir().join(format!("telos_cli_project_json_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "project",
        WALLET,
        "--out-dir",
        dir.to_str().unwrap(),
        "--json",
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "project --json should exit 0:\n{stderr}");
    let _: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("project --json is not valid JSON ({e}):\n{stdout}"));
}

// ---------------------------------------------------------------------------
// `telos verify`: a disjunction whose post-condition cannot hold must fail.
// ---------------------------------------------------------------------------

#[test]
fn verify_fails_on_unsatisfiable_disjunction_ensures() {
    let path = write_temp(
        &format!("telos_cli_bad_disjunction_{}.telos", std::process::id()),
        "module Bad {\n    invariant Counter { v >= 0 }\n    \
         func bump(c: Counter, flag: Int)\n        requires flag == 1 || flag == 2\n        \
         ensures c.v >= 50 || c.v == 77\n    {\n        mutate state {\n            c.v += flag\n        }\n    }\n}\n",
    );
    let (ok, stdout, stderr) = run(&["verify", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert!(
        !ok,
        "verify should fail:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("bump") || stdout.contains("counterexample"),
        "expected failure details:\n{stdout}"
    );
}

// ---------------------------------------------------------------------------
// `telos verify --watch`: re-runs after the source changes, then is stopped.
// ---------------------------------------------------------------------------

#[test]
fn verify_watch_reruns_after_source_change() {
    use std::io::Read;
    use std::time::{Duration, Instant};

    let dir = std::env::temp_dir().join(format!("telos_cli_watch_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("watched.telos");
    std::fs::write(&src, std::fs::read_to_string(WALLET).unwrap()).unwrap();

    let mut child = Command::new(BIN)
        .args(["verify", src.to_str().unwrap(), "--watch"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn telos --watch");

    // Let the watcher take its baseline, then modify the file.
    std::thread::sleep(Duration::from_millis(800));
    std::fs::write(
        &src,
        std::fs::read_to_string(&src).unwrap() + "\n// touched\n",
    )
    .unwrap();

    // Wait until the re-run is reported, with a generous deadline.
    let mut stdout_pipe = child.stdout.take().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut collected = String::new();
    let mut buf = [0u8; 4096];
    // Read in a helper thread so the deadline can be enforced.
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || loop {
        match stdout_pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        }
    });
    while Instant::now() < deadline && !collected.contains("change detected") {
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(200)) {
            collected.push_str(&String::from_utf8_lossy(&chunk));
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        collected.contains("change detected"),
        "expected a re-run after the edit, got:\n{collected}"
    );
}

// ---------------------------------------------------------------------------
// `telos transpile --llm`: error paths that do not need a live API.
// ---------------------------------------------------------------------------

/// Run the binary with selected LLM env vars cleared or set for this child only.
fn run_with_env(args: &[&str], env: &[(&str, &str)], remove: &[&str]) -> (bool, String, String) {
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    for k in remove {
        cmd.env_remove(k);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("failed to run telos");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

#[test]
fn transpile_llm_without_key_fails_clearly() {
    let (ok, _stdout, stderr) = run_with_env(
        &["transpile", WALLET, "--llm"],
        &[],
        &["TELAS_LLM_KEY", "TELAS_LLM_PROVIDER", "TELAS_LLM_URL"],
    );
    assert!(!ok, "transpile --llm without a key should fail");
    if cfg!(feature = "llm") {
        assert!(
            stderr.contains("TELAS_LLM_KEY"),
            "expected missing-key error:\n{stderr}"
        );
    } else {
        assert!(
            stderr.contains("llm` feature"),
            "expected feature error:\n{stderr}"
        );
    }
}

#[test]
fn transpile_llm_rejects_unknown_provider() {
    let (ok, _stdout, stderr) = run_with_env(
        &["transpile", WALLET, "--llm"],
        &[("TELAS_LLM_KEY", "k"), ("TELAS_LLM_PROVIDER", "bogus")],
        &["TELAS_LLM_URL"],
    );
    assert!(!ok, "unknown provider should fail");
    if cfg!(feature = "llm") {
        assert!(
            stderr.contains("unknown TELAS_LLM_PROVIDER 'bogus'"),
            "expected provider error:\n{stderr}"
        );
    } else {
        assert!(
            stderr.contains("llm` feature"),
            "expected feature error:\n{stderr}"
        );
    }
}

// ---------------------------------------------------------------------------
// `telos project`: Go toolchain steps.
// ---------------------------------------------------------------------------

#[test]
fn project_check_builds_dual_backend_with_go_and_cargo() {
    let dir = std::env::temp_dir().join(format!("telos_cli_check_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "project",
        "../../examples/microservice.telos",
        "--out-dir",
        dir.to_str().unwrap(),
        "--check",
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "project --check should succeed:\n{stdout}\n{stderr}");
    assert!(
        stdout.contains("builds successfully"),
        "expected success banner:\n{stdout}"
    );
}

#[test]
fn project_without_gofmt_warns_but_succeeds() {
    let dir = std::env::temp_dir().join(format!("telos_cli_nogofmt_{}", std::process::id()));
    let empty_path =
        std::env::temp_dir().join(format!("telos_cli_empty_path_{}", std::process::id()));
    std::fs::create_dir_all(&empty_path).unwrap();
    // An empty PATH means gofmt cannot be found for this child process only.
    let (ok, _stdout, stderr) = run_with_env(
        &[
            "project",
            "../../examples/microservice.telos",
            "--out-dir",
            dir.to_str().unwrap(),
        ],
        &[("PATH", empty_path.to_str().unwrap())],
        &[],
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty_path);
    assert!(ok, "project should still succeed without gofmt:\n{stderr}");
    assert!(
        stderr.contains("gofmt not found"),
        "expected gofmt fallback note:\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// `telos build`: mutation inside branches must produce compilable Rust.
// ---------------------------------------------------------------------------

#[test]
fn build_compiles_match_with_mutation_arms() {
    let dir = std::env::temp_dir().join(format!("telos_cli_match_build_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "build",
        "../../examples/match_mutate.telos",
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        ok,
        "build of match_mutate.telos should exit 0:\n{stdout}\n{stderr}"
    );
    assert!(stdout.contains("compiles successfully"), "{stdout}");
}

#[test]
fn build_compiles_disjunctive_requires() {
    let dir = std::env::temp_dir().join(format!("telos_cli_disj_build_{}", std::process::id()));
    let (ok, stdout, stderr) = run(&[
        "build",
        "../../examples/disjunction.telos",
        "--out-dir",
        dir.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        ok,
        "build of disjunction.telos should exit 0:\n{stdout}\n{stderr}"
    );
    assert!(stdout.contains("compiles successfully"), "{stdout}");
}

#[test]
fn transpile_succeeds_on_branch_split_examples() {
    for fixture in [
        "../../examples/disjunction.telos",
        "../../examples/match_mutate.telos",
    ] {
        let (ok, _stdout, stderr) = run(&["transpile", fixture]);
        assert!(ok, "transpile {fixture} should succeed:\n{stderr}");
    }
}

// ---------------------------------------------------------------------------
// Phase 20: slice length, slice index obligations, bounded symbolic indices
// ---------------------------------------------------------------------------

const SLICE_LEN: &str = "../../examples/slice_len.telos";
const SLICE_INDEX: &str = "../../examples/slice_index.telos";
const SYMBOLIC_INDEX: &str = "../../examples/symbolic_index.telos";
const SLICE_LEN_BROKEN: &str = "../../examples/slice_len_broken.telos";
const SLICE_INDEX_BROKEN: &str = "../../examples/slice_index_broken.telos";
const SYMBOLIC_INDEX_BROKEN: &str = "../../examples/symbolic_index_broken.telos";

#[test]
fn verify_slice_len_passes() {
    let (ok, stdout, _) = run(&["verify", SLICE_LEN]);
    assert!(ok, "slice_len.telos should verify cleanly:\n{stdout}");
    assert!(stdout.contains("all constraints satisfied"), "{stdout}");
}

#[test]
fn verify_slice_index_passes() {
    let (ok, stdout, _) = run(&["verify", SLICE_INDEX]);
    assert!(ok, "slice_index.telos should verify cleanly:\n{stdout}");
    assert!(stdout.contains("all constraints satisfied"), "{stdout}");
}

#[test]
fn verify_symbolic_index_passes() {
    let (ok, stdout, _) = run(&["verify", SYMBOLIC_INDEX]);
    assert!(ok, "symbolic_index.telos should verify cleanly:\n{stdout}");
    assert!(stdout.contains("all constraints satisfied"), "{stdout}");
}

#[test]
fn verify_slice_len_broken_fails_on_pinned_length() {
    // A slice's length is unknown, so pinning it to a constant must be refuted.
    let (ok, stdout, _) = run(&["verify", SLICE_LEN_BROKEN]);
    assert!(!ok, "slice_len_broken.telos should fail:\n{stdout}");
    assert!(
        stdout.contains("xs#len == 4"),
        "expected the pinned length:\n{stdout}"
    );
}

#[test]
fn verify_slice_index_broken_fails_on_the_bounds_obligation() {
    let (ok, stdout, _) = run(&["verify", SLICE_INDEX_BROKEN]);
    assert!(!ok, "slice_index_broken.telos should fail:\n{stdout}");
    assert!(
        stdout.contains("index `xs[2]` is within the slice (length >= 3)"),
        "expected the bounds obligation to be named:\n{stdout}"
    );
}

#[test]
fn verify_symbolic_index_broken_fails_on_the_failing_case() {
    // The failure must name the case i == 3, with the index substituted.
    let (ok, stdout, _) = run(&["verify", SYMBOLIC_INDEX_BROKEN]);
    assert!(!ok, "symbolic_index_broken.telos should fail:\n{stdout}");
    assert!(
        stdout.contains("arr[3] >= 0"),
        "expected the case i == 3:\n{stdout}"
    );
}
