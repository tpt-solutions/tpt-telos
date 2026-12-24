# Changelog

All notable changes to the `tpt-telos-parser` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-25

### Added

- `true` and `false` boolean literals in the lexer, parser, and AST (`85f8aad`).
- `@resource(class = "...")` attributes on invariant and struct items, and string literals (`7d2f62c`).

### Changed

- `grammar.ebnf` header bumped to v0.2.0, with notes on booleans, match mutation, and array lengths (`7c42ae6`, `107c1b0`).

### Fixed

- A bare expression statement, including a function's trailing value, is now a `Stmt::Expr` with no effect on state. It was previously parsed as an assignment of `0` to its target, which added a false equation to the post-state (`980a92f`).

## [0.2.0] - 2026-08-12

### Added

- Source spans (`span.rs`): line/col tracking threaded through the lexer and
  parser, powering caret/underline diagnostics in the CLI and LSP.
- Expanded lexer/parser/span integration test suites.

### Fixed

- Synced `grammar.ebnf`'s version comment and its `@state(persistent|ephemeral)`
  note (previously said "parsed only"; storage class is implemented in the
  router/codegen).

## [0.1.1] - 2026-08-01

- Published to crates.io.

## [0.1.0] - 2026-07-16

- Initial release.
