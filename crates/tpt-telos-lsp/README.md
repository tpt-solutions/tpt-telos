# tpt-telos-lsp

A Language Server Protocol server for [tpt-telos](https://github.com/tpt-solutions/tpt-telos)
`.telos` files. It gives editors live parse errors, contract verification results, counterexamples,
and quick fixes.

`tpt-telos-lsp` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace.

## Overview

The server speaks JSON-RPC 2.0 over stdio with `Content-Length` framing, so any LSP-capable editor can
use it. On each change it runs the pipeline (parse → IR → verify → route → agent → codegen) and
publishes the results:

- **Diagnostics.** Parse errors and unsatisfied `requires` / `ensures` contracts, with source spans
  and, where the solver found one, a counterexample. Ejected (`@eject`) functions are reported as an
  informational note, since they are trusted and guarded at the boundary.
- **Hover.** The function's signature, routing target (Rust, Go, or Python), contracts, and
  verification status.
- **Code actions.** For each failing check that has a counterexample, a quick fix adds a `requires`
  clause that excludes that witness, for example `requires a != 3 || b != 0`. The language has no `!`
  operator, so the clause is written as a disjunction of inequalities. It is a starting point to refine,
  not a general fix.
- **Navigation.** Go to definition, find references, and symbol completion, backed by a workspace
  symbol index.
- **Formatting and hints.** Canonical formatting (the same formatter as `telos fmt`) and inlay hints
  showing each module's routing target and marking `old(...)` references.

The `Server` message handler is separate from stdio I/O, so it can be unit-tested by feeding it
JSON values directly.

## Features

- Diagnostics, hover, code actions, formatting, definition, references, completion, and inlay hints.
- A workspace-wide symbol index covering every `.telos` file in the workspace, capped at
  `MAX_INDEXED_FILES` (5,000) to bound memory on very large trees.
- Two custom requests: `telos/verify` returns a verification summary for the open file, and
  `telos/eject` returns a preview of the generated Rust or Go with its contract guards.

## Installation

Most users run the server through the CLI:

```sh
cargo install tpt-telos   # provides the `telos` binary
telos lsp
```

To embed the server in another tool:

```toml
[dependencies]
tpt-telos-lsp = "0.2"
serde_json = "1"   # for building and reading JSON-RPC messages
```

For editors, see the VS Code extension in [`vscode-telos/`](https://github.com/tpt-solutions/tpt-telos/tree/master/vscode-telos)
and the setup notes in [`docs/editors.md`](https://github.com/tpt-solutions/tpt-telos/blob/master/docs/editors.md).

## Quick start

```rust
use tpt_telos_lsp::{Server, run_stdio};

// A standalone stdio server, as used by `telos lsp`
run_stdio()?;

// Or drive the message handler directly, e.g. in tests
let mut server = Server::new();
let replies = server.handle(&serde_json::json!({
    "jsonrpc": "2.0",
    "id": 1,
    "method": "initialize",
    "params": { "capabilities": {} }
}));
```

The text-level helpers are also public, so they can be used without a running server:

```rust
use tpt_telos_lsp::{diagnostics, code_actions, hover_markdown, format_source};

let diags = diagnostics(text);
let fixes = code_actions(text);
let hover = hover_markdown(text, /* line */ 4, /* character */ 8);
let formatted = format_source(text)?;
```

## Handled JSON-RPC methods

| Method | Description |
|--------|-------------|
| `initialize`, `initialized`, `shutdown`, `exit` | Lifecycle |
| `textDocument/didOpen`, `didChange`, `didSave`, `didClose` | Document synchronization |
| `textDocument/hover` | Signature, routing, contracts, and verification status |
| `textDocument/codeAction` | Quick fixes from failing checks' counterexamples |
| `textDocument/formatting` | Canonical reformatting |
| `textDocument/definition`, `textDocument/references` | Navigation over the workspace index |
| `textDocument/completion` | Symbol completion from the workspace index |
| `textDocument/inlayHint` | Routing target and `old(...)` hints |
| `telos/verify` | Verification summary (custom) |
| `telos/eject` | Preview of ejected code with contract guards (custom) |

## Public API

| Item | Description |
|------|-------------|
| `Server` | The stateful message handler: `Server::new()`, `handle(&Value) -> Vec<Value>` |
| `run_stdio() -> io::Result<()>` | Run the server on stdin and stdout |
| `analyze(text) -> Result<Vec<FuncReport>, String>` | Per-function verification report |
| `diagnostics(text) -> Vec<Diagnostic>` | LSP diagnostics for one document |
| `hover_markdown(text, line, character) -> Option<String>` | Hover contents at a position |
| `code_actions(text) -> Vec<QuickFix>` | Quick fixes for failing checks |
| `format_source(text) -> Result<String, String>` | Canonical formatting |
| `build_index(&[(String, String)]) -> SymbolIndex` | Build the symbol index from `(uri, text)` pairs |
| `definition_at`, `references_at`, `completion_items` | Queries over a `SymbolIndex` |
| `inlay_hints(text, uri) -> Vec<InlayHint>` | Inlay hints for one document |
| `SEVERITY_ERROR`, `SEVERITY_WARNING`, `SEVERITY_INFO` | LSP severity constants |

## Testing

```sh
cargo test -p tpt-telos-lsp
```

Tests are in `src/` and `tests/`: `lsp.rs` (protocol handling), `quick_fix.rs` (code actions, including
checks that a fix applied to a failing file makes the function verify), and `workspace.rs` (the symbol
index).

## Related crates

- [`tpt-telos`](../tpt-telos-cli/README.md): the `telos lsp` entry point.
- [`tpt-telos-verifier`](../tpt-telos-verifier/README.md): the checks behind every diagnostic.
- [`tpt-telos-codegen`](../tpt-telos-codegen/README.md): the source behind the `telos/eject` preview.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
