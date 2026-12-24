# Changelog

All notable changes to the `tpt-telos-codegen` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-25

### Added

- Rust `enum` declarations with struct-like variants. Persistent modules derive `serde` (`ff08696`).
- The FFI bridge carries `Float64` parameters and nested struct fields, as IEEE-754 bit patterns. Go enums are emitted as tagged unions (`6c3a956`).
- `@resource` accesses are included in the `telos-proof.json` manifest (`7d2f62c`).

### Changed

- The Python backend raises `NotImplementedError` for statements it cannot express, instead of silently dropping them. `match` becomes an `if` / `elif` / `else` chain (`613271d`).
- The Go backend honours a declared `-> T` return type. The `int64` default applies only when no type is declared (`350ed33`).

### Fixed

- `mutate state` inside `if` and `match` arms is lowered. It was previously emitted as literal text, so such functions did not compile. Parameter mutability is also inferred across branches (`863ad18`).
- A function declaring `-> i64` returns its trailing expression (`bfa9637`).

## [0.2.0] - 2026-08-12

### Added

- Promoted the hardcoded `"generated_rust"` literal in `rust_cargo_toml()` to a
  `pub const RUST_CRATE_NAME`, mirroring the existing `pub const GO_PACKAGE`.

### Fixed

- FFI codegen (`ffi.rs`) now rejects non-integer types (floats/strings/bools/
  arrays/nested structs) crossing an FFI-routed boundary with a clear error,
  instead of silently coercing every field to `int64_t`/`i64`.

## [0.1.1] - 2026-08-01

- Published to crates.io.

## [0.1.0] - 2026-07-16

- Initial release.
