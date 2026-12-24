# tpt-telos-verifier

A self-contained SMT-style verifier for [tpt-telos](https://github.com/tpt-solutions/tpt-telos)
contracts. It works without Z3 or any other external solver.

`tpt-telos-verifier` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace.

## Overview

The verifier decides quantifier-free linear rational arithmetic (QF_LRA). Its default engine is
Fourier–Motzkin variable elimination, written in-crate. It is sound over the integers: a claim is
reported as proved only when the premises entail it, and the engine never reports a spurious
contradiction, even when intermediate values overflow.

Given a `VerificationProblem` from [`tpt-telos-ir`](../tpt-telos-ir/README.md), `verify` checks every
conclusion (each `ensures` clause and invariant). When a check fails, the verifier returns a concrete
counterexample `Model`, a variable assignment that satisfies the premises and breaks the conclusion.
[`tpt-telos-agent`](../tpt-telos-agent/README.md) uses that model to drive rewrites, and the CLI and
LSP print it.

## Features

- **Self-contained default engine.** Fourier–Motzkin elimination on checked `i128` arithmetic. Overflow
  returns "undecided" rather than an answer.
- **Counterexamples.** `model` and `counterexample` return variable bindings for failing checks.
- **Equality substitution.** `equality_substitute` removes variables that a unit-coefficient equality
  defines, before elimination.
- **Optional Z3 backend.** With the `z3` feature, `SolverBackend::Z3` decides nonlinear arithmetic
  exactly. Monomials are encoded in Z3, and the Fourier–Motzkin path refuses them rather than guessing.
- **Distributed solving.** The `cluster` module dispatches `VerificationProblem`s to a pool of
  `SolverWorker`s. `SolverPool::verify_all` dispatches a batch across the workers.

## Installation

```toml
[dependencies]
tpt-telos-verifier = "0.2"

# Optional: exact nonlinear arithmetic via Z3 (needs Z3 headers and libz3 at build time)
# tpt-telos-verifier = { version = "0.2", features = ["z3"] }
```

## Quick start

```rust
use tpt_telos_parser::parse;
use tpt_telos_ir::extract;
use tpt_telos_verifier::verify;

let modules = parse(src).expect("valid .telos source");
let problems = extract(&modules).expect("supported constructs");

for problem in &problems {
    let result = verify(problem);
    if result.all_passed {
        println!("{}: all checks passed", result.func_name);
    } else {
        for check in result.checks.iter().filter(|c| !c.passed) {
            println!("FAIL {}: {}", result.func_name, check.description);
            if let Some(ce) = &check.counterexample {
                println!("  counterexample: {ce:?}");
            }
        }
    }
}
```

## Public API

| Item | Description |
|------|-------------|
| `verify(&VerificationProblem) -> VerificationResult` | Check every conclusion of one function |
| `VerificationResult` | `{ func_name, checks, all_passed }` |
| `CheckResult` | `{ description, passed, is_ensures, is_approximation, counterexample, or_group }` |
| `entails(premises, conclusion) -> bool` | Does the premise set imply the conclusion? |
| `counterexample(premises, conclusion) -> Option<Model>` | A failing assignment, if one exists |
| `unsat(cs) -> bool` / `unsat_checked(cs) -> Option<bool>` | Contradiction check; `unsat_checked` returns `None` when undecided |
| `is_unsat(cs) -> bool` | Contradiction check through the active backend |
| `model(cs) -> Option<Model>` | A satisfying assignment, if one exists |
| `equality_substitute(&mut Vec<Constraint>)` | Preprocessing: eliminate variables defined by unit equalities |
| `negate(conclusion)` | The negated conclusion, as a disjunction of constraint sets |
| `Model` | `HashMap<String, i64>` |
| `SolverBackend` | `FourierMotzkin` (default) or `Z3` (with the `z3` feature) |
| `set_solver_backend(SolverBackend)` / `solver_backend()` | Select or read the global backend |
| `is_z3_available()` | Whether the Z3 backend was compiled in |
| `cluster::SolverPool` / `SolverWorker` | Parallel dispatch of problems to workers |

## Feature flags

| Feature | Default | Effect |
|---------|---------|--------|
| `z3` | off | Adds the Z3 backend (`z3_solver` module, `SolverBackend::Z3`). Requires the Z3 C library and headers at build time. |

On Windows, building with `z3` also needs `LIBCLANG_PATH`, `Z3_SYS_Z3_HEADER`, and `RUSTFLAGS` /
`RUSTDOCFLAGS` pointing at the Z3 library directory. The workspace README covers the exact setup.

## Limitations

- Linear arithmetic only, unless the Z3 backend is selected. Monomials are refused by the default
  engine.
- The engine reasons over the rationals. It is sound over the integers (it never proves a claim
  that is false over the integers), but it is incomplete: it can fail to prove some claims that do
  hold. The CLI notes when a failure may be a solver limitation rather than a real violation.
- Overflow is not an error: a computation that exceeds `i128` is reported as undecided.

## Testing

```sh
cargo test -p tpt-telos-verifier
cargo test -p tpt-telos-verifier --features z3   # requires Z3
```

Integration tests in `tests/` cover fixtures (`wallet.rs`), disjunction (`disjunction_branches.rs`),
equality substitution (`substitution.rs`), interval bounding (`interval.rs`), and the Z3 backend
(`z3_backend.rs`). The `proptest-regressions/` directory stores shrunk failure cases from
property-based tests.

## Related crates

- [`tpt-telos-ir`](../tpt-telos-ir/README.md): produces the problems this crate verifies.
- [`tpt-telos-agent`](../tpt-telos-agent/README.md): runs verification inside the generate/rewrite loop.
- [`tpt-telos-prove`](../tpt-telos-prove/README.md): a CLI that checks named constraint groups
  directly, using this crate's solver.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
