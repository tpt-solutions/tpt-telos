# Changelog

All notable changes to the `tpt-telos-ir` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this crate adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-25

### Added

- Exact monomial terms on `Linear`, lowered only in exact-nonlinear mode (`set_exact_nonlinear`, enabled by `telos verify --solver z3`) (`2ecf98c`).
- `sum` and `count` aggregates inside comparisons, unrolled over constant ranges. `min` and `max` are rejected with an explicit error (`8253f56`).
- `match` statements whose arms mutate state are lowered, with one guarded branch per arm (`b19b604`).
- `len()` on fixed-size arrays in contracts resolves to the declared length. `len()` on a slice is rejected, because its length is not known statically (`107c1b0`).
- Slice lengths are symbols passed between callers, constant indices add an in-bounds obligation, and symbolic indices are accepted when a `requires` clause bounds them to at most 8 values (`edc7dd5`).
- Boolean literals: `true` adds no premise, and `false` makes a branch unsatisfiable (`85f8aad`).
- `@resource`-tagged fields populate `VerificationProblem::resource_accesses` with `AccessMode::Read` or `Write` (`7d2f62c`).

### Changed

- `!=` guards in `if` / `else` are lowered as disjunctions (`x < c` or `x > c`), one branch each. Match literals get one branch per literal (`84458b0`).
- `!=` premises are rewritten to `<` / `>` disjunctions before lowering, so the solver actually uses them. The solver ignores `Ne` (`8f66f11`).

### Fixed

- An expression statement no longer assigns `0` to its target (`980a92f`).
- A field assigned more than once on one path is refused. Repeated assignments with different values made the premises unsatisfiable, so every claim passed vacuously (`980a92f`).

## [0.2.0] - 2026-08-12

### Fixed

- **Soundness:** `if`/`else` contract lowering (`to_constraints_dnf`) no longer
  accepts the `else` branch unconditionally — it is now guarded by `!cond`, so a
  function that always executes `else` can no longer verify when `cond` was true
  and `then` should have applied.
- **Soundness:** `match` contract lowering now ties each arm's DNF branch to a
  premise that the scrutinee actually matches that arm's pattern, instead of
  treating every arm as independently true.
- **Soundness:** fixed a max-corner bug in `linearize_bounded`'s nonlinear
  bounding, which previously substituted the same corner value regardless of
  whether the surrounding relation needed an upper or lower bound (could prove
  false facts or reject true ones depending on direction).
- `assign_constraint` now accepts a bare local-variable assignment target
  (`Stmt::Assign` to a plain `Expr::Var`), so a scalar `ensures out == a + b`
  bound by `out = a + b;` lowers into a proper equality constraint instead of
  being silently dropped.

## [0.1.1] - 2026-08-01

- Published to crates.io.

## [0.1.0] - 2026-07-16

- Initial release.
