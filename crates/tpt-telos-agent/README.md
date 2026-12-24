# tpt-telos-agent

The agentic transpiler for [tpt-telos](https://github.com/tpt-solutions/tpt-telos): a
Generate → Verify → Counter-example → Rewrite loop that turns verified contracts into
implementations.

`tpt-telos-agent` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace.

## Overview

For each function, the agent proposes a candidate body, checks it against the function's contract
with [`tpt-telos-verifier`](../tpt-telos-verifier/README.md), and, if a check fails, uses the
solver's counterexample to request a rewrite. The loop stops when the candidate verifies or after
8 iterations (`MAX_ITERS`).

Two agents are provided:

- **`StaticAgent`** (always available). A deterministic, offline synthesizer. If the developer wrote
  a body, it is translated. Otherwise a body is derived from the `ensures` clauses, including
  case-split `if` / `match`, bounded loops, and direct calls. It needs no network and always
  produces the same output for the same input.
- **`LlmAgent`** (behind the `llm` feature). Calls a language model over an OpenAI-compatible or
  native Anthropic HTTP API. The verifier still decides whether each candidate is accepted, so the
  model's output is never trusted on its own.

The agent also routes each function through [`tpt-telos-router`](../tpt-telos-router/README.md) and
records the chosen target in each `FuncOutcome`.

## Features

- A `CodeAgent` trait, so custom synthesizers can be plugged in.
- Per-iteration `LoopStep` records (`iteration`, `action`, `candidate`, `passed`, `counterexample`),
  for auditing how a body was reached.
- Branch-split functions (those whose premises split into cases) are verified branch by branch. The
  function verifies only when every branch does.
- Deterministic output from `StaticAgent`, which makes its results reproducible in CI.
- Human-readable rendering of candidates through `render_candidate`.

## Installation

```toml
[dependencies]
tpt-telos-agent = "0.2"

# Optional: the real LLM backend
# tpt-telos-agent = { version = "0.2", features = ["llm"] }
```

## Quick start

```rust
use tpt_telos_parser::parse;
use tpt_telos_agent::{transpile_module, StaticAgent};

let modules = parse(src).expect("valid .telos source");
let agent = StaticAgent;
let outcomes = transpile_module(&modules[0], &agent).expect("transpilation");

for outcome in &outcomes {
    println!(
        "{}: target={:?}, iterations={}, verified={}",
        outcome.func_name,
        outcome.target,
        outcome.iterations.len(),
        outcome.verified,
    );
}
```

### LLM agent

```rust
use tpt_telos_agent::llm_agent::LlmAgent;

// Reads TELAS_LLM_PROVIDER, TELAS_LLM_KEY, TELAS_LLM_MODEL, and TELAS_LLM_URL from the environment.
let agent = LlmAgent::from_env()?;

// Or configure it explicitly:
let agent = LlmAgent::openai_compatible("https://api.example.com/v1", "api-key", "model-name");
let agent = LlmAgent::anthropic("https://api.anthropic.com", "api-key", "model-name", 4096);
```

| Variable | Required | Purpose |
|----------|----------|---------|
| `TELAS_LLM_KEY` | yes | API key |
| `TELAS_LLM_PROVIDER` | no | `openai` (default), `anthropic`, `ollama`, `openrouter`, or `grok` |
| `TELAS_LLM_MODEL` | no | Model identifier |
| `TELAS_LLM_URL` | no | Endpoint override |
| `TELAS_LLM_MAX_TOKENS` | no | Token cap; Anthropic only |

## Public API

| Item | Description |
|------|-------------|
| `CodeAgent` | Trait: `name()`, `generate(&FuncSpec) -> Result<Candidate, String>`, and `rewrite(&FuncSpec, &Candidate, &Model) -> Result<Candidate, String>` |
| `StaticAgent` | The offline deterministic agent |
| `LlmAgent` | The LLM agent (`llm` feature): `from_env`, `openai_compatible`, `anthropic` |
| `transpile_module(&Module, &dyn CodeAgent) -> Result<Vec<FuncOutcome>, String>` | Run the loop for every function in a module |
| `transpile_func(&Module, usize, &dyn CodeAgent) -> Result<FuncOutcome, String>` | Run the loop for one function by item index |
| `FuncOutcome` | `{ func_name, target, agent, iterations, final_candidate, problem, result, verified }` |
| `LoopStep` | One iteration: `{ iteration, action, candidate, passed, counterexample }` |
| `Candidate` | A proposed body |
| `FuncSpec` | The function under transpilation: its attributes and definition |
| `synthesize_from_ensures(&FuncSpec) -> Candidate` | The `StaticAgent` derivation, usable on its own |
| `render_candidate(&Candidate) -> String` | Render a candidate as source text |

## Feature flags

| Feature | Default | Effect |
|---------|---------|--------|
| `llm` | off | Enables `llm_agent::LlmAgent`. Adds `ureq` and `serde_json` as dependencies. |

## Testing

```sh
cargo test -p tpt-telos-agent
cargo test -p tpt-telos-agent --features llm
```

The `llm` tests run against a local mock HTTP server. They check auth headers, prompt content,
error statuses, and malformed replies, so no network access or API key is needed. The other tests
cover `StaticAgent` synthesis and repair, branch problems, and rendering.

## Related crates

- [`tpt-telos-codegen`](../tpt-telos-codegen/README.md): turns verified `FuncOutcome`s into source code.
- [`tpt-telos-ir`](../tpt-telos-ir/README.md) and [`tpt-telos-verifier`](../tpt-telos-verifier/README.md):
  the verification the loop relies on.
- [`tpt-telos-router`](../tpt-telos-router/README.md): selects each function's target.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
