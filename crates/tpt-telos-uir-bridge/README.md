# tpt-telos-uir-bridge

The **Prover Bridge** for [`tpt-uir`](https://github.com/tpt-solutions/tpt-uir), Phase 4 of that
project. It proves that a model's memory allocations fit within a physical-memory budget for every
value of its symbolic dimensions.

`tpt-telos-uir-bridge` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) project
but is built as a standalone crate, outside the main workspace.

## Overview

The bridge reads a TPT-UIR `Region` (serialized as a `.tptuir` file) and checks each memory scope:

1. Every `mem.alloc` inside a `tpt_memory` scope has a byte size, derived from its tensor type.
2. The symbolic dimensions (such as a batch size `B`) are collected from the region.
3. For each scope, the bridge asks whether `sum(alloc sizes) > budget` has a solution.
   - **No solution:** the scope fits the budget for every assignment, so it is proved valid.
   - **A solution exists:** the solver returns a concrete counterexample binding of the dimensions
     that overflows the budget.

The proof reuses tpt-telos' solver core ([`tpt-telos-verifier`](../tpt-telos-verifier/README.md))
and its constraint types ([`tpt-telos-ir`](../tpt-telos-ir/README.md)).

## Engines

- **Default (Fourier–Motzkin).** The built-in solver. It is sound over integers and needs no external
  dependency. It decides allocations that are linear in their dimensions.
- **`z3` feature.** Routes nonlinear sizes, such as a tensor with two symbolic dimensions (a product of
  variables), through Z3 for exact integer arithmetic.

## Installation

The crate depends on a sibling checkout of `tpt-uir`, so it is not published with the rest of the
workspace. Clone `tpt-uir` next to this repository, then use this crate as a path dependency:

```toml
[dependencies]
tpt-telos-uir-bridge = { path = "path/to/tpt-telos/crates/tpt-telos-uir-bridge", features = ["uir"] }
```

## Quick start

```rust
use tpt_telos_uir_bridge::{prove_memory_bounds, MemoryLimits, ProofResult};

let limits = MemoryLimits::with_default(4096); // 4 KiB budget per scope
match prove_memory_bounds(&region, &limits) {
    ProofResult::Valid => {
        // Every scope fits its budget for every assignment of its dimensions.
    }
    ProofResult::Counterexample { scope, model, total_bytes, limit_bytes } => {
        // `model` binds the symbolic dimensions to a concrete overflow.
        eprintln!("scope {scope}: {total_bytes} > {limit_bytes} with {model:?}");
    }
    ProofResult::Inconclusive { reason } => {
        // The current engine cannot decide this, for example a nonlinear size without `z3`.
        eprintln!("inconclusive: {reason}");
    }
}
```

`prove_tptuir_bytes` and `prove_tptuir_file` accept serialized `.tptuir` input directly.

## Public API

| Item | Description |
|------|-------------|
| `prove_memory_bounds(&Region, &MemoryLimits) -> ProofResult` | The main proof |
| `prove_tptuir_bytes(&[u8], &MemoryLimits) -> Result<ProofResult, postcard::Error>` | The same proof, from serialized `.tptuir` bytes |
| `prove_tptuir_file(path, &MemoryLimits) -> Result<ProofResult, Box<dyn Error>>` | The same proof, from a `.tptuir` file |
| `MemoryLimits` | `unbounded()`, `with_default(bytes)`, and `with_scope(name, bytes)` |
| `ProofResult` | `Valid`, `Counterexample { scope, model, total_bytes, limit_bytes }`, or `Inconclusive { reason }` |
| `extract_allocs`, `extract_scopes` | Collect allocations and scopes from a region |
| `extract_symbolic_dims`, `extract_bounded_dims` | Collect dimension variables (symbolic and bounded) |
| `tensor_byte_expr` | Byte-size expression for a tensor type |
| `run_cli` | The CLI's entry point, reusable from other tools |

## CLI

```sh
telos-uir-prove model.tptuir --default-limit 1048576 --scope weights 262144
```

| Option | Description |
|--------|-------------|
| `--default-limit BYTES` | Budget applied to every scope without its own limit |
| `--scope NAME BYTES` | Budget for one named scope. Repeatable. |

Exit codes: `0` valid, `1` counterexample (over budget), `2` inconclusive or error.

## Features

| Feature | Default | Effect |
|---------|---------|--------|
| `uir` | off | Enables the `tpt-uir` crates and the tpt-telos solver. Without it the crate compiles to a stub, so `cargo test --workspace` does not need the sibling repository. |
| `z3` | off | Exact nonlinear solving through Z3. Implies `uir`. Requires `libz3`. |

## Testing

```sh
cargo test -p tpt-telos-uir-bridge --features uir
cargo test -p tpt-telos-uir-bridge --features uir,z3   # requires Z3
```

The CI job for this crate builds it with `--manifest-path crates/tpt-telos-uir-bridge/Cargo.toml`
after cloning `tpt-uir` to the sibling path.

## Related crates

- [`tpt-telos-verifier`](../tpt-telos-verifier/README.md): the solver core.
- [`tpt-telos-ir`](../tpt-telos-ir/README.md): the constraint types.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
