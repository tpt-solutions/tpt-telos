# Publishing tpt-telos to crates.io

Tracks crate publication, dry-run results, and what is blocking the next release.

## Status

- **0.2.0 is released.** Every publishable crate exists on crates.io at `0.2.0`.
  The `0.2.0` release commit is `b56d9e7`.
- **Unreleased work:** 61 commits on `master` since `b56d9e7`. Several crates no longer
  compile against the published `0.2.0` of `tpt-telos-parser` (see [Blockers](#blockers)).
- **0.3.0 is released.** All publishable crates were published to crates.io at `0.3.0` on
  2026-12-25 in dependency order (parser, ir, verifier, router, agent, codegen, lsp, prove, sdk,
  CLI `tpt-telos`, `tpt-telos-uir-bridge`). The release commit is `224d2b7`. `out-telos-wasm`
  is `publish = false` and was not published.
- Pre-publish checks: `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` passed.
- `tpt-uir-core`, `tpt-uir-dialects`, `tpt-uir-serde` are on crates.io at `0.1.0`. The bridge
  now declares those versions alongside its local `path`, so it can be packaged.
- **Publish order starts with `tpt-telos-parser` 0.3.0.** Its dry-run passes. The other crates
  can only dry-run after the parser (and then `ir`, `verifier`, ...) are published at 0.3.0,
  because their verify step compiles against the registry copies.

## Crate inventory

Workspace version: `0.2.0` (`[workspace.package]` in `Cargo.toml`).

| Crate | Package name | Publish | On crates.io at 0.2.0 | Dry-run (0.2.0 state) |
|---|---|---|---|---|
| `crates/tpt-telos-parser` | `tpt-telos-parser` | yes | yes | PASS |
| `crates/tpt-telos-ir` | `tpt-telos-ir` | yes | yes | FAIL (verify) |
| `crates/tpt-telos-verifier` | `tpt-telos-verifier` | yes | yes | FAIL (verify) |
| `crates/tpt-telos-router` | `tpt-telos-router` | yes | yes | PASS |
| `crates/tpt-telos-agent` | `tpt-telos-agent` | yes | yes | FAIL (verify) |
| `crates/tpt-telos-codegen` | `tpt-telos-codegen` | yes | yes | FAIL (verify) |
| `crates/tpt-telos-lsp` | `tpt-telos-lsp` | yes | yes | FAIL (verify) |
| `crates/tpt-telos-sdk` | `tpt-telos-sdk` | yes | yes | PASS |
| `crates/tpt-telos-prove` | `tpt-telos-prove` | yes | yes | PASS |
| `crates/tpt-telos-cli` | `tpt-telos` (binary `telos`) | yes | yes | FAIL (verify) |
| `crates/tpt-telos-uir-bridge` | `tpt-telos-uir-bridge` | yes | not checked | FAIL (manifest) |
| `crates/out-telos-wasm` | `out-telos-wasm` | **no** (`publish = false`) | n/a | n/a |

"Verify" failures are compile errors in the packaged crate's verify step. Cargo compiles the
package against the **crates.io** copies of its dependencies, not the local path copies.

Dry-run command, per crate, from the repo root:

```
cargo publish --dry-run -p <package-name>
```

Each dry-run prints `warning: crate <name>@0.2.0 already exists on crates.io index`. That warning
is expected for the `0.2.0` state and is not a failure.

## Blockers

### 1. Local parser changes are not on crates.io

The registry `tpt-telos-parser@0.2.0` lacks variants that the local source uses:

- `Expr::Bool` (added in `85f8aad parser,ir: support true and false literals`)
- `Stmt::Expr`
- `Literal::Str`

Crates that depend on the parser's AST fail to compile against the registry copy:

- `tpt-telos-ir`: `Expr::Bool`
- `tpt-telos-agent`: `Expr::Bool`, `Stmt::Expr`
- `tpt-telos-codegen`: `Expr::Bool`, `Stmt::Expr`, and `tpt_telos_ir::AccessMode`
- `tpt-telos-lsp`: `Expr::Bool`, `Stmt::Expr`, `Literal::Str`

### 2. Other registry-vs-local API drift

- `tpt-telos-verifier`: `Linear::has_products` missing, and `Conclusion::or_branch` missing.
- `tpt-telos` (CLI): `CheckResult::or_branch` missing.

These are expected to clear once `ir`/`parser` are republished and the dependents point at them.

### 3. `tpt-telos-uir-bridge` (resolved in 0.3.0 prep)

The `tpt-uir-*` dependencies were path-only, which `cargo publish` rejects. They now carry
`version = "0.1.0"` next to the local `path`, matching the published `tpt-uir` crates. The bridge
is still not a workspace member, so package it with `--manifest-path` (or `cd` into it).
Its dry-run has not been re-run: it depends on the `0.3.0` tpt-telos crates, which are not
published yet.

## Release plan

1. **Pick the version.** The unreleased changes add language features (boolean literals, enum
   codegen, slice/array lowering). Recommendation: `0.3.0`, since the project is pre-1.0 and these
   are breaking-ish AST changes. Decide before editing.
2. **Bump versions.**
   - `[workspace.package] version` in `Cargo.toml`.
   - Every inter-crate `version = "0.2.0"` requirement in each `crates/*/Cargo.toml`.
     Cargo uses these requirements to pick the registry copy when packaging, so they must be
     updated, not only the workspace version.
   - `Cargo.lock` (`cargo update -w`, or a normal build).
   - CHANGELOG.md and the `grammar.ebnf` version header (CI checks the header matches the
     workspace version).
3. **Verify locally.** `cargo fmt --all -- --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
4. **Publish in dependency order.** Wait for the index to update between steps (usually
   under a minute; retry if a dependent fails with "no matching package").

   | Step | Crate | Depends on |
   |---|---|---|
   | 1 | `tpt-telos-parser` | none |
   | 2 | `tpt-telos-ir` | parser |
   | 3 | `tpt-telos-verifier` | ir, parser |
   | 4 | `tpt-telos-router` | parser |
   | 5 | `tpt-telos-agent` | ir, parser, router, verifier |
   | 6 | `tpt-telos-codegen` | agent, ir, parser, router, verifier |
   | 7 | `tpt-telos-lsp` | agent, codegen, ir, parser, router, verifier |
   | 8 | `tpt-telos-prove` | ir, parser, verifier |
   | 9 | `tpt-telos-sdk` | agent, codegen, ir, parser, router, verifier |
   | 10 | `tpt-telos` (CLI) | agent, codegen, ir, lsp, parser, router, verifier |

   `tpt-telos-uir-bridge` is independent of this chain but is blocked on `tpt-uir` (blocker 3).

   Publish command: `cargo publish -p <package-name>`.
5. **Tag and release.** Tag the release commit (for example `v0.3.0`) and update this file.

## Dry-run log

| Date | Version state | Crate | Result |
|---|---|---|---|
| 2026-12-25 | local `master` (0.2.0 version numbers, unreleased source) | tpt-telos-parser | PASS |
| 2026-12-25 | same | tpt-telos-router | PASS |
| 2026-12-25 | same | tpt-telos-sdk | PASS |
| 2026-12-25 | same | tpt-telos-prove | PASS |
| 2026-12-25 | same | tpt-telos-ir | FAIL: `Expr::Bool` missing in registry parser |
| 2026-12-25 | same | tpt-telos-verifier | FAIL: `Linear::has_products`, `Conclusion::or_branch` missing |
| 2026-12-25 | same | tpt-telos-agent | FAIL: `Expr::Bool`, `Stmt::Expr` missing |
| 2026-12-25 | same | tpt-telos-codegen | FAIL: `AccessMode` import, `Expr::Bool`, `Stmt::Expr` |
| 2026-12-25 | same | tpt-telos-lsp | FAIL: `Expr::Bool`, `Stmt::Expr`, `Literal::Str` |
| 2026-12-25 | same | tpt-telos (CLI) | FAIL: `CheckResult::or_branch` missing |
| 2026-12-25 | same | tpt-telos-uir-bridge | FAIL: path-only `tpt-uir-*` deps |

The PASS results for `sdk` and `prove` are against registry dependencies; they may change once
`ir`/`verifier`/`agent`/`codegen` are republished.
