# tpt-telos-ir

Intermediate representation and constraint extraction for the
[tpt-telos](https://github.com/tpt-solutions/tpt-telos) language.

`tpt-telos-ir` is the bridge between the parser and the verifier. It is part of the
[tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace.

## Overview

`tpt-telos-ir` lowers the AST from [`tpt-telos-parser`](../tpt-telos-parser/README.md) into
`VerificationProblem`s. Each problem is a flat, linear-arithmetic description of one function's
contract in QF_LRA (quantifier-free linear rational arithmetic): premises the solver may assume, and
conclusions it must prove.

Lowering covers more than straight-line code:

- **Disjunction.** `requires a || b`, and `if` / `match` branches, become DNF branches that are
  verified independently.
- **Bounded quantifiers.** `forall i in lo..hi { ... }` and `sum` / `count` aggregates are unrolled
  when the bounds are constants. `min` and `max` are rejected because they are not linear.
- **Nested control flow.** `if` / `match` can appear as arithmetic sub-expressions, and `match`
  arms may mutate state. Each arm becomes its own guarded branch.
- **Modular calls.** `Call` and `MethodCall` sites are verified Dafny-style: the callee's `ensures`
  clauses become premises at the call site. Recursive call cycles are rejected.
- **Arrays and slices.** `len()` on a fixed-size array resolves to its declared length. A slice's
  length is a symbol that callers pass along. Constant indices add an in-bounds obligation, and
  symbolic indices are accepted when a `requires` clause bounds them to at most 8 values.
- **Nonlinear products.** By default, a product is bounded by interval arithmetic and marked
  `is_approximation`. In exact mode (`set_exact_nonlinear(true)`), it is kept as a monomial term for
  the Z3 backend.
- **Cross-module types.** A resolution pass runs first, so one module's invariant types can appear in
  another module's function signatures.

## Installation

```toml
[dependencies]
tpt-telos-ir = "0.2"
```

## Quick start

```rust
use tpt_telos_parser::parse;
use tpt_telos_ir::extract;

let modules = parse(src).expect("valid .telos source");
let problems = extract(&modules).expect("supported constructs");

for problem in &problems {
    println!(
        "{}: {} premise(s), {} conclusion(s)",
        problem.func_name,
        problem.premises.len(),
        problem.conclusions.len(),
    );
}
```

## Public API

| Item | Description |
|------|-------------|
| `extract(modules: &[Module]) -> Result<Vec<VerificationProblem>, String>` | Lower every function and invariant to constraints |
| `set_exact_nonlinear(on: bool)` / `exact_nonlinear() -> bool` | Toggle exact monomial lowering (set by `telos verify --solver z3`) |
| `VerificationProblem` | `{ func_name, func_span, premises, conclusions, resource_accesses }` |
| `Conclusion` | `{ description, constraint, is_ensures, is_approximation, location, or_group }` |
| `Constraint(Linear, Relation)` | One linear fact, compared against zero |
| `Linear` | A sum of `(variable, coefficient)` terms, plus a constant, and optional monomial products |
| `Relation` | `Le`, `Lt`, `Ge`, `Gt`, `Eq`, `Ne` |
| `AccessMode` | `Read` or `Write`, for `@resource`-tagged fields |

## Behaviour notes

- Premises written with `!=` are rewritten to `<` / `>` disjunctions, because the Fourier-Motzkin
  solver ignores `Ne` constraints.
- `extract` fails instead of guessing. Unsupported constructs, recursive calls, and aggregates that
  cannot be unrolled all return `Err`.

## Testing

```sh
cargo test -p tpt-telos-ir
```

Unit tests live in `src/`. Integration tests are in `tests/extract.rs`, `tests/forms.rs`,
`tests/lowering_paths.rs`, and `tests/phase20_fixtures.rs`, which lower the `examples/` fixtures.

## Related crates

- [`tpt-telos-parser`](../tpt-telos-parser/README.md): produces the AST this crate lowers.
- [`tpt-telos-verifier`](../tpt-telos-verifier/README.md): decides the `VerificationProblem`s.
- [`tpt-telos-agent`](../tpt-telos-agent/README.md): re-runs `extract` on candidate bodies.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
