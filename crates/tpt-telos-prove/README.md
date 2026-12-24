# tpt-telos-prove

`telos-prove`: a command-line tool that checks named groups of linear constraints for contradictions,
without a `.telos` source file.

`tpt-telos-prove` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace. It
uses the same self-contained solver as the rest of the pipeline, so it needs no Z3 or other external
solver.

## Overview

Many systems have rules that must agree with each other: alert thresholds, SLO targets, quota limits,
and input-shape assumptions. `telos-prove` reads those rules as named groups of linear-arithmetic
constraints, then reports which groups are inconsistent on their own, which pairs can never hold
together, and whether the whole set is jointly unsatisfiable. A pairwise check can miss a joint
conflict, so the overall verdict is computed over all groups together.

Typical uses:

- **CI gate.** Fail the build when a set of alerting rules or SLO thresholds contradicts itself.
- **Pre-deploy check.** Confirm that a new rule does not conflict with the existing rules.
- **Scripting.** Use `--json` output in other tools.

## Installation

```sh
cargo install tpt-telos-prove
```

This installs the `telos-prove` binary. It depends only on `tpt-telos-verifier`, `tpt-telos-ir`, and
`tpt-telos-parser`, so it does not pull in the code generators, the agent, or the LSP.

## Usage

```sh
telos-prove groups.json                  # human-readable report
telos-prove groups.json --json           # machine-readable report
telos-prove groups.json --json --strict  # exit non-zero on any conflict or undecided result
cat groups.json | telos-prove            # read from stdin
```

| Option | Description |
|--------|-------------|
| `[FILE]` | JSON input file. Reads stdin when omitted. |
| `--json` | Emit JSON instead of text |
| `--strict` | Exit non-zero when any group is self-contradictory, any pair conflicts, or the result is undecided |
| `-h`, `--help` | Print help |

## Input format

The input is an object with a `groups` array, or a bare top-level array of groups:

```json
{
  "groups": [
    {
      "label": "latency_ok",
      "constraints": [
        { "linear": { "terms": [["value", 1]], "constant": -200 }, "relation": "<=" }
      ]
    },
    {
      "label": "latency_critical",
      "constraints": [
        { "linear": { "terms": [["value", 1]], "constant": -500 }, "relation": ">=" }
      ]
    }
  ]
}
```

- `label` names the group in the report.
- Each constraint's `linear.terms` is a list of `[variable, coefficient]` pairs. `constant` is added to
  the sum. So `["value", 1]` with `constant: -200` and `"<="` means `value <= 200`.
- `relation` is one of `<=`, `>=`, `==`, `<`, `>`, or `!=`.

## Output

Human-readable (default):

```
overall: UNSATISFIABLE (the combined groups can never all hold)
  group latency_ok: consistent (on its own)
  group latency_critical: consistent (on its own)
  pairwise contradictions:
    latency_ok <-> latency_critical
```

JSON (`--json`):

```json
{
  "overall_unsat": true,
  "groups": [
    { "label": "latency_ok", "self_unsat": false },
    { "label": "latency_critical", "self_unsat": false }
  ],
  "contradictory_pairs": [
    ["latency_ok", "latency_critical"]
  ]
}
```

## Library use

This crate is binary-only. To call the same check from Rust, use
[`check_contradictions`](../tpt-telos-sdk/README.md#generic-contradiction-checking) in
`tpt-telos-sdk`, which is built on the same solver core.

## Testing

```sh
cargo test -p tpt-telos-prove
```

`tests/telos_prove.rs` drives the built binary against the fixtures in `tests/fixtures/`, checking the
human and JSON outputs and the `--strict` exit codes. The `src/` modules have unit tests for the JSON
reader, group parsing, and the contradiction report.

## Related crates

- [`tpt-telos-sdk`](../tpt-telos-sdk/README.md): `check_contradictions`, the library form of this check.
- [`tpt-telos-verifier`](../tpt-telos-verifier/README.md): the solver this tool runs.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
