# tpt-telos

The `telos` command-line tool for [tpt-telos](https://github.com/tpt-solutions/tpt-telos), a
verification-first language that compiles to Rust and Go behind an automatic FFI bridge.

`tpt-telos` is the workspace's binary crate. It is a thin layer over the library crates, which do
the real work.

## Overview

Every `func` carries `requires` and `ensures` contracts. The contracts are extracted to QF_LRA linear
arithmetic and discharged by a self-contained Fourier–Motzkin solver, so no external Z3 is needed.
Verified functions are then transpiled, routed to a backend, and emitted as Rust, Go, or Python code.

```
parser → IR / constraint extraction → SMT-style verifier → agentic transpiler
       → context router → Rust / Go / Python codegen → FFI bridge → eject hatch → LSP
```

## Installation

```sh
cargo install tpt-telos
```

This installs the `telos` binary. To build from this workspace:

```sh
cargo build --release -p tpt-telos
```

## Commands

| Command | Purpose |
|---------|---------|
| `init` | Scaffold a starter `.telos` file. Templates: `simple`, `dual-backend`, `eject`, `real-time`, `python-ml`, `cross-module`. |
| `new` | Scaffold a project directory (a `.telos` module and a README) that `telos project --check` accepts directly. |
| `parse` | Parse a file and print its AST. Supports `--json`. |
| `verify` | Verify the contracts and report pass or fail, with a counterexample on failure. Supports `--json`, `--watch`, and `--solver`. |
| `transpile` | Run the agentic transpiler and print the generated Rust, or write it with `--out`. |
| `build` | Transpile and compile the generated Rust crate into `--out-dir`, writing `telos-proof.json`. |
| `project` | Generate a Rust + Go (+ Python) project with the FFI bridge. `--check` also runs `cargo` and `go`. |
| `eject` | Emit `@eject` functions as opaque Rust or Go blocks, each guarded by its contract. |
| `verify-manifest` | Check a `telos-proof.json` against the current source, to detect drift. |
| `fmt` | Reformat a `.telos` file canonically. Supports `--check` and `--stdout`. |
| `doctor` | Check for the optional tools some commands use: `go`, `gofmt`, and Z3. |
| `completions` | Print shell completions for bash, zsh, fish, PowerShell, or elvish. |
| `lsp` | Run the language server over stdio. See [`tpt-telos-lsp`](../tpt-telos-lsp/README.md). |

Run `telos <command> --help` for the full option list.

## Usage

```sh
# Start a new module
telos init --module MyModule --out my_module.telos
telos init --template dual-backend --out service.telos

# Inspect and check
telos parse examples/wallet.telos
telos verify examples/wallet.telos
telos verify examples/wallet.telos --json      # machine-readable, for CI and editors
telos verify examples/wallet.telos --watch     # re-verify on every change
telos verify examples/wallet.telos --solver z3 # exact nonlinear arithmetic (needs --features z3)

# Generate code
telos transpile examples/wallet.telos --out wallet.rs
telos build examples/wallet.telos --out-dir ./gen
telos project examples/microservice.telos --out-dir ./gen-project --check
telos project examples/microservice.telos --check --strict-rt   # fail on real-time/Go conflicts
telos eject examples/eject.telos --func withdraw

# Keep generated code honest
telos verify-manifest gen/telos-proof.json examples/wallet.telos

# Tooling
telos fmt examples/wallet.telos --check
telos doctor
telos completions bash > telos.bash
```

### LLM-backed agent

By default the transpiler uses the offline `StaticAgent`. To use a language model, build with the
`llm` feature and pass `--llm`:

```sh
cargo run -p tpt-telos --features llm -- transpile examples/intent.telos --llm
```

At runtime it reads these environment variables:

| Variable | Required | Purpose |
|----------|----------|---------|
| `TELAS_LLM_KEY` | yes | API key |
| `TELAS_LLM_PROVIDER` | no | `openai` (default), `ollama`, `openrouter`, `grok`, or `anthropic` |
| `TELAS_LLM_MODEL` | no | Model identifier |
| `TELAS_LLM_URL` | no | Endpoint override |
| `TELAS_LLM_MAX_TOKENS` | no | Token cap (Anthropic only) |

Each candidate the model proposes goes through the same verifier as the offline agent's output, and
each function's result records whether it passed.

## Feature flags

| Feature | Effect |
|---------|--------|
| `llm` | Enables `--llm` on `transpile`, `build`, `project`, and `eject` |
| `z3` | Enables `--solver z3` for exact nonlinear arithmetic. Requires Z3 at build time. |

## Crates in the workspace

| Crate | Purpose |
|-------|---------|
| [`tpt-telos-parser`](../tpt-telos-parser/README.md) | Lexer, parser, and AST |
| [`tpt-telos-ir`](../tpt-telos-ir/README.md) | AST lowering and QF_LRA constraint extraction |
| [`tpt-telos-verifier`](../tpt-telos-verifier/README.md) | Fourier–Motzkin solver, with an optional Z3 backend |
| [`tpt-telos-router`](../tpt-telos-router/README.md) | Routes modules to Rust, Go, or Python from `@boundary` and `@state` |
| [`tpt-telos-agent`](../tpt-telos-agent/README.md) | The `CodeAgent` trait, `StaticAgent`, and `LlmAgent` |
| [`tpt-telos-codegen`](../tpt-telos-codegen/README.md) | Rust, Go, and Python backends, FFI bridge, eject, and proof manifest |
| [`tpt-telos-lsp`](../tpt-telos-lsp/README.md) | Language server over stdio |
| [`tpt-telos-sdk`](../tpt-telos-sdk/README.md) | Library API over the whole pipeline |
| [`tpt-telos-prove`](../tpt-telos-prove/README.md) | Standalone contradiction checker for constraint groups |
| [`out-telos-wasm`](../out-telos-wasm/README.md) | WebAssembly bindings for the browser playground |

## Changelog

See [CHANGELOG.md](CHANGELOG.md) for this crate. The workspace-wide history is in the repository's
[CHANGELOG.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
