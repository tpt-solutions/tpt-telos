# Changelog

All notable changes to the `tpt-telos-agent` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-25

### Added

- `LlmAgent::openai_compatible` and `LlmAgent::anthropic` constructors. `LlmAgent::from_env` now calls them, so tests run without environment variables. The HTTP layer is covered by mock-server tests (`a7fc47e`).

### Changed

- Branch-split functions are verified branch by branch. A function verifies only when every branch does. `FuncOutcome::problem` is the first branch's problem, and `FuncOutcome::result` merges all branches' checks, so proof manifests report more checks for these functions (`f7296c4`).

### Fixed

- Branch-split functions (those with problems named `name[branch i]`) failed with an internal error, because the lookup used the exact function name. `disjunction.telos` and `match_mutate.telos` now transpile (`f7296c4`).

## [0.2.0] - 2026-08-12

### Added

- `StaticAgent` now synthesizes a first-attempt body for pure inequality
  `ensures` clauses (e.g. `ensures balance >= 0`), instead of producing an
  empty body.

### Fixed

- `problem_for` returns `Result` instead of panicking on an internal
  re-extraction failure during the verify/rewrite loop.

## [0.1.1] - 2026-08-01

- Published to crates.io.

## [0.1.0] - 2026-07-16

- Initial release.
