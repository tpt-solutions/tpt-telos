# Changelog

All notable changes to the `out-telos-wasm` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- Development toward the 0.2.0 workspace release. (Not yet published to crates.io.)

### Changed

- The playground logic lives in `parse_summary` and `verify_summary`, which are unit-tested natively. The `#[wasm_bindgen]` exports are thin wrappers (`a3e8bf5`).

### Removed

- The unused `js-sys` dependency (`7e2f089`).
