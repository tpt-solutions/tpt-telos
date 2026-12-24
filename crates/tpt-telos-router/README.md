# tpt-telos-router

Context routing for [tpt-telos](https://github.com/tpt-solutions/tpt-telos): decides, from
`@boundary(...)` and `@state(...)` metadata, which backend each module or function is compiled to.

`tpt-telos-router` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace.

## Overview

The router is a pure classifier. It has no side effects and depends only on
[`tpt-telos-parser`](../tpt-telos-parser/README.md) for the `Attribute` type. It reads the attributes
on a module or function and returns a `Route`: a target backend, a storage class, and a
human-readable reason. The agent records the target in each `FuncOutcome`, and the code generators
use it to choose the Rust, Go, or Python output.

## Routing rules

| Boundary flag | Target |
|---------------|--------|
| `ml_training`, `python`, `jax` | Python (with optional JAX/NumPy annotations) |
| `network_io`, `high_concurrency`, `distributed`, `high_latency` | Go |
| `cpu_bound`, `zero_allocation`, `crypto`, `real_time` | Rust |

Precedence: Python wins over everything, since it is an explicit opt-in for ML workloads. Otherwise
Go wins when any Go flag is present. Rust is the default when no flag matches.

Storage comes from `@state(...)`. `persistent` marks a struct as database-backed and serializable
(`serde` derives in Rust, JSON tags in Go). `ephemeral` is the default and means stack-only.

## Diagnostics

`route_checked` returns the route together with any warnings. It reports six kinds:

| Diagnostic | Meaning |
|------------|---------|
| `RealTimeGoConflict` | A `real_time` module was routed to Go, whose garbage collector is non-deterministic |
| `ZeroAllocGoConflict` | A `zero_allocation` module was routed to Go |
| `RealTimePythonConflict` | A `real_time` module was routed to Python |
| `ZeroAllocPythonConflict` | A `zero_allocation` module was routed to Python |
| `UnrecognizedStateValue` | An unknown `@state(...)` value, such as a typo like `persistant`, which would otherwise silently fall back to `ephemeral` |
| `UnrecognizedBoundaryFlag` | An unknown `@boundary(...)` flag, such as `cp_bound`, which would otherwise be silently ignored |

The CLI's `--strict-rt` option turns the real-time conflicts into a non-zero exit.

## Installation

```toml
[dependencies]
tpt-telos-router = "0.2"
```

## Quick start

```rust
use tpt_telos_parser::{parse, Item};
use tpt_telos_router::{route, route_checked};

let modules = parse(src).expect("valid .telos source");

for module in &modules {
    let (r, diagnostics) = route_checked(&module.attributes, &module.name);
    println!("module {} -> {} ({})", module.name, r.target.as_str(), r.reason);
    for d in &diagnostics {
        eprintln!("warning: {:?}", d.kind);
    }

    for item in &module.items {
        if let Item::Func(f) = item {
            let r = route(&f.attributes);
            println!("  {} -> {} ({})", f.name, r.target.as_str(), r.is_rust());
        }
    }
}
```

## Public API

| Item | Description |
|------|-------------|
| `route(&[Attribute]) -> Route` | Classify a module's or function's attributes |
| `route_checked(&[Attribute], module_name: &str) -> (Route, Vec<RoutingDiagnostic>)` | Classify and collect diagnostics |
| `Target` | `Rust`, `Go`, or `Python`; `as_str()` returns `"rust"`, `"go"`, or `"python"` |
| `Route` | `{ target: Target, storage: StorageClass, reason: String }`; `is_rust()` |
| `StorageClass` | `Persistent` or `Ephemeral` (the default) |
| `RoutingDiagnostic` / `DiagnosticKind` | A warning and its kind (see the table above) |

## Testing

```sh
cargo test -p tpt-telos-router
```

`tests/router.rs` covers every boundary flag, the precedence order (Python > Go > Rust), all six
diagnostic kinds, `@state(...)` parsing, consistency between `route` and `route_checked`, and the
`is_rust()` helper.

## Related crates

- [`tpt-telos-parser`](../tpt-telos-parser/README.md): supplies the attributes this crate reads.
- [`tpt-telos-agent`](../tpt-telos-agent/README.md) and [`tpt-telos-codegen`](../tpt-telos-codegen/README.md):
  consume the routing decision.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
