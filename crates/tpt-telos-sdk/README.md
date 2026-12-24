# tpt-telos-sdk

A programmatic API over the whole [tpt-telos](https://github.com/tpt-solutions/tpt-telos) pipeline,
for integration harnesses and tools that want the compiler as a library.

`tpt-telos-sdk` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace.

## Overview

The library crates (`parser`, `ir`, `verifier`, `router`, `agent`, `codegen`) each do one stage well,
but a consumer has to wire them together. `tpt-telos-sdk` provides that wiring as a few calls:

- `compile` and `compile_static` run parse → transpile → codegen → attest and return a
  `VerifiedArtifact`.
- `format_hint` and `format_outcome_hints` turn a failing check into readable text for people or LLMs.
- `compile_project` and `compile_project_tempdir` write the generated project to disk, build it, and
  read back the compiled bytes.
- `check_contradictions` checks named groups of linear constraints for conflicts. It does not need a
  `.telos` source at all.

## Installation

```toml
[dependencies]
tpt-telos-sdk = "0.2"

# Optional
# tpt-telos-sdk = { version = "0.2", features = ["llm"] }   # LLM-backed agent
# tpt-telos-sdk = { version = "0.2", features = ["z3"] }    # exact nonlinear arithmetic
```

## Quick start

```rust
use tpt_telos_sdk::{compile, format_outcome_hints, StaticAgent};

let src = r#"
module Bank {
    invariant Wallet { balance >= 0 }
    func deposit(w: Wallet, amount: PositiveInt)
        ensures w.balance == old(w.balance) + amount
    ;
}
"#;

// One call: parse -> agentic transpile -> codegen -> attest.
let artifact = compile(src, &StaticAgent::new())?;

if !artifact.all_verified {
    // A verification failure is not an error. Surface the hints instead.
    for outcome in &artifact.outcomes {
        eprintln!("{}", format_outcome_hints(outcome));
    }
}

// Available on the artifact:
//   artifact.modules      parsed AST
//   artifact.outcomes     per-function transpilation results
//   artifact.project      generated Rust / Go / FFI sources
//   artifact.manifest     attestation manifest (source hash + per-function record)
//   artifact.all_verified true when every function verified
```

To build the generated project, pass the artifact to `compile_project(&artifact, out_dir)` or
`compile_project_tempdir(&artifact)`. Both need `cargo` and, for Go modules, `go` on `PATH`.

## Errors

`SdkError` separates pipeline failures from verification results:

| Variant | Meaning |
|---------|---------|
| `Parse(String)` | The source did not parse |
| `Transpile(String)` | The agent rejected the source |
| `Codegen(String)` | Code generation failed, for example an unsupported type crossing an FFI boundary |
| `Io(std::io::Error)` | Writing the project or reading artifacts failed |
| `ToolNotFound(String)` | `cargo` or `go` was not found on `PATH` |

A verification failure is **not** an `Err`. It shows up as `all_verified == false` on the returned
`VerifiedArtifact`, so the caller can still inspect the code and the hints.

## Generic contradiction checking

[`check_contradictions`] works on any set of linear constraints, so it fits rule engines, alert
definitions, and similar systems. Each group is a labelled list of `Constraint`s.

```rust
use tpt_telos_sdk::{check_contradictions, NamedConstraints};
use tpt_telos_ir::{Constraint, Linear, Relation};

// Two threshold rules on the same metric: "value <= 200" and "value >= 500".
let low = NamedConstraints {
    label: "latency_ok".to_string(),
    constraints: vec![Constraint(
        Linear::var("value").sub(&Linear::constant_only(200)),
        Relation::Le,
    )],
};
let high = NamedConstraints {
    label: "latency_critical".to_string(),
    constraints: vec![Constraint(
        Linear::var("value").sub(&Linear::constant_only(500)),
        Relation::Ge,
    )],
};

let report = check_contradictions(&[low, high]);
assert_eq!(report.overall_unsat, Some(true));
assert_eq!(report.pairs[0].a, "latency_ok");
assert_eq!(report.pairs[0].b, "latency_critical");
```

The check reasons over linear arithmetic only. A rule with a nonlinear term, such as an area or a
product, has to be bounded into a linear over-approximation before it is passed in.

For a command-line version that reads JSON groups, use the standalone
[`tpt-telos-prove`](../tpt-telos-prove/README.md) crate (`cargo install tpt-telos-prove`). It has no
library API of its own, so library callers use `check_contradictions` from this crate.

## Public API

| Item | Description |
|------|-------------|
| `compile(&str, &dyn CodeAgent) -> Result<VerifiedArtifact, SdkError>` | Full pipeline from source text |
| `compile_static(&[u8], &dyn CodeAgent) -> Result<VerifiedArtifact, SdkError>` | Same, from raw bytes |
| `VerifiedArtifact` | `{ source, modules, outcomes, project, manifest, all_verified }` |
| `compile_project(&VerifiedArtifact, &Path) -> Result<BuildOutput, SdkError>` | Write and build the project in a directory |
| `compile_project_tempdir(&VerifiedArtifact) -> Result<BuildOutput, SdkError>` | Same, in a temporary directory |
| `format_hint(&CheckResult) -> String` | Readable text for one check, including its counterexample |
| `format_outcome_hints(&FuncOutcome) -> String` | Readable text for every check of one function |
| `check_contradictions(&[NamedConstraints]) -> ContradictionReport` | Pairwise and joint conflict check |
| `build_report`, `parse_groups`, `ProveReport` | Helpers for the JSON contradiction format |
| `parse_json`, `JsonValue`, `JsonError` | Minimal JSON reader used by the helpers |
| `SdkError` | Pipeline error type (see above) |

The crate also re-exports `CodeAgent`, `StaticAgent`, `FuncOutcome`, `Module`, `Target`,
`ProofManifest`, `Project`, `Constraint`, `Linear`, `Relation`, and the verifier types, so most
consumers do not need the wrapped crates as direct dependencies. `LlmAgent` is re-exported when the
`llm` feature is enabled.

## Feature flags

| Feature | Default | Effect |
|---------|---------|--------|
| `llm` | off | Enables `LlmAgent` (via `tpt-telos-agent/llm`) |
| `z3` | off | Routes nonlinear verification through Z3 (requires Z3 at build time) |

## Testing

```sh
cargo test -p tpt-telos-sdk
```

`tests/sdk.rs` covers the pipeline entry points, error conversions and display, hint formatting, and
the contradiction checker. The `examples/` directory has runnable programs.

## Related crates

- [`tpt-telos-prove`](../tpt-telos-prove/README.md): the standalone contradiction-checker CLI.
- [`tpt-telos`](../tpt-telos-cli/README.md): the `telos` command-line tool, built on the same pipeline.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
