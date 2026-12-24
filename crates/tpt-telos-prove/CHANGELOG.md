# Changelog

All notable changes to the `tpt-telos-prove` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-25

### Added

- Initial release as a standalone crate. It provides the `telos-prove` binary, which checks named
  groups of linear constraints for self-contradiction, pairwise conflicts, and joint
  unsatisfiability. Input is JSON from a file or stdin (`617999d`).
- `--json` for machine-readable output and `--strict` for a non-zero exit on any conflict or
  undecided result (`617999d`).
- The crate depends only on `tpt-telos-verifier`, `tpt-telos-ir`, and `tpt-telos-parser`, so it
  installs without the code generators, the agent, or the LSP (`617999d`).

### Changed

- The binary and its tests moved from `tpt-telos-sdk` into this crate. The release workflow now
  publishes this crate before the crates that depend on it (`8f662ce`).
