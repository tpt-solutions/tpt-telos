# tpt-telos-codegen

Code generation for [tpt-telos](https://github.com/tpt-solutions/tpt-telos): Rust, Go, and Python
backends, a C-ABI FFI bridge between Rust and Go, `@eject` guards, and the `telos-proof.json`
attestation manifest.

`tpt-telos-codegen` is the final emission stage of the
[tpt-telos](https://github.com/tpt-solutions/tpt-telos) pipeline and is part of its workspace.

## Overview

The crate consumes the verified `FuncOutcome`s from [`tpt-telos-agent`](../tpt-telos-agent/README.md)
and emits readable, compilable source. Each function's verification outcome is carried into the
proof manifest, so the generated output records what was and was not verified.

| Entry point | Output |
|-------------|--------|
| `generate_program` | One self-contained Rust library file |
| `generate_project` | A complete project tree: Rust crate, Go module, Python package, and FFI glue, routed per module |
| `generate_manifest` | A `telos-proof.json` attestation of the source and each function's outcome |

Routing follows [`tpt-telos-router`](../tpt-telos-router/README.md). `cpu_bound`, `crypto`, and
similar modules go to Rust. `network_io` and similar go to Go. `ml_training`, `python`, and `jax`
go to Python.

## Features

- **Rust backend.** Structs with `satisfies_invariants()` methods, Rust `enum`s with struct-like
  variants, contracts as doc comments, and `&mut` only on parameters that are actually mutated.
  Persistent modules derive `serde` traits.
- **Go backend.** A Go package (`GO_PACKAGE = "gosvc"`) that mirrors the Rust output. Enums become
  tagged unions: a discriminant plus one struct per variant. A declared `-> T` is honored as the
  result type.
- **Python backend.** `@dataclass` structs with runtime `assert` guards for each contract. The
  `jax` flag adds `jnp.int64` annotations. Statements the backend cannot express raise
  `NotImplementedError` instead of being dropped silently.
- **FFI bridge.** A C-ABI bridge between Rust and Go. Integer and `Float64` parameters, plus structs
  of them, cross the boundary. Float values are carried as their IEEE-754 bit patterns, so they
  round-trip exactly. Types the bridge cannot represent are rejected with an error rather than
  coerced.
- **Eject hatch.** An `@eject` function becomes a trusted opaque `f_impl` / `fImpl`. A generated guard
  still enforces `requires` and `ensures` at runtime with `assert!` / `panic`.
- **Mutation in branches.** `mutate state` inside `if` and `match` arms is lowered correctly, and
  parameter mutability is inferred across branches.
- **Proof manifest.** `telos-proof.json` holds the SHA-256 of the source, the verification outcome of
  each function, and a tamper-evident `manifest_hash`. The Rust output embeds the manifest as
  `#[used] static TELOS_PROOF_MANIFEST`.
- **Drift detection.** `verify_manifest` re-hashes a source file against a saved manifest and reports
  whether the source and manifest hashes still match.

## Installation

```toml
[dependencies]
tpt-telos-codegen = "0.2"
```

## Quick start

```rust
use tpt_telos_codegen::{generate_program, generate_project, proof};

// A single Rust file
let rust_src = generate_program(&modules, &outcomes);
std::fs::write("output.rs", rust_src)?;

// A full dual-backend project tree
let project = generate_project(&modules, &outcomes)?;
project.write(std::path::Path::new("gen-project"))?;
println!("rust={} go={} ffi={}", project.has_rust, project.has_go, project.has_ffi);

// Attestation
let manifest = proof::generate_manifest(source.as_bytes(), &outcomes);
std::fs::write("telos-proof.json", proof::to_json(&manifest))?;

// Later: detect drift against the saved manifest
let check = proof::verify_manifest(&std::fs::read_to_string("telos-proof.json")?, source.as_bytes());
assert!(check.source_hash_valid);
```

## Public API

| Item | Description |
|------|-------------|
| `generate_program(&[Module], &[FuncOutcome]) -> String` | Single Rust library source |
| `generate_project(&[Module], &[FuncOutcome]) -> Result<Project, String>` | Full project tree |
| `Project` | `{ files: Vec<GeneratedFile>, has_rust, has_go, has_ffi }`, with `write(&Path)` |
| `GeneratedFile` | `{ path: String, contents: String }` |
| `generate_go_package(...)` (`go` module) | Go backend emitter |
| `generate_python_package(&[&Module], &HashMap<String, Vec<Stmt>>, use_jax: bool) -> String` (`python` module) | Python / JAX backend emitter |
| `generate_bridge(...) -> FfiBridge` (`ffi` module) | C-ABI bridge: `header`, `rust`, `go`, `go_package` |
| `proof::generate_manifest(&[u8], &[FuncOutcome]) -> ProofManifest` | Build the attestation |
| `proof::to_json(&ProofManifest) -> String` | Serialize the manifest |
| `proof::verify_manifest(&str, &[u8]) -> ManifestVerification` | Check source and manifest hashes |
| `proof::render_rust_proof_static(&ProofManifest) -> String` | Rust static embedding the manifest |
| `GO_PACKAGE`, `RUST_CRATE_NAME` | Names used for the generated Go package and Rust crate |

The `eject` module is used internally by `generate_program` and `generate_project`, so it is not a
separate entry point.

## Testing

```sh
cargo test -p tpt-telos-codegen
```

Tests live in `tests/`: `gen.rs` (Rust output), `go_forms.rs` and `go_paths.rs` (Go output),
`python_forms.rs` (Python output), `ffi_types.rs` (FFI types), and `nested_mutate.rs` (mutation in
branches). Generated Rust and Go are compiled by the CLI integration tests, so they need `rustc` and
`go` on `PATH` for those tests to run.

## Related crates

- [`tpt-telos-agent`](../tpt-telos-agent/README.md): produces the `FuncOutcome`s this crate consumes.
- [`tpt-telos-router`](../tpt-telos-router/README.md): decides which backend each module goes to.
- [`tpt-telos`](../tpt-telos-cli/README.md): the `telos build`, `project`, and `eject` commands.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
