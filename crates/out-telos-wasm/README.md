# out-telos-wasm

WebAssembly bindings for [tpt-telos](https://github.com/tpt-solutions/tpt-telos). They let a browser
parse and verify `.telos` source with no server, for the playground.

`out-telos-wasm` is part of the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace. It
is not published to crates.io (`publish = false`).

## Overview

The crate wraps [`tpt-telos-parser`](../tpt-telos-parser/README.md) and
[`tpt-telos-verifier`](../tpt-telos-verifier/README.md) with `wasm-bindgen`. It exports two functions,
`parse` and `verify`, that take source text and return a JSON string.

The logic is in plain Rust functions (`parse_summary` and `verify_summary`) that return
`serde_json::Value`. Those functions are tested natively, and the `#[wasm_bindgen]` exports are thin
wrappers around them.

## Building

Install [`wasm-pack`](https://rustwasm.github.io/wasm-pack/):

```sh
cargo install wasm-pack
```

Build the package:

```sh
wasm-pack build crates/out-telos-wasm --target web
```

This writes a `pkg/` directory with the JavaScript glue and the `.wasm` file, ready to serve as
static assets.

The crate also compiles as a native `rlib` as part of the normal workspace build, so CI catches type
errors without needing the `wasm32` target.

## Usage

```js
import init, { parse, verify } from "./pkg/out_telos_wasm.js";

await init();

const source = `
module Counter {
    invariant Count { value >= 0 }
    func increment(c: Count)
        requires c.value >= 0
        ensures c.value == old(c.value) + 1
    {
        mutate state {
            c.value += 1
        }
    }
}
`;

const outcome = JSON.parse(verify(source));
if (outcome.ok && outcome.passed) {
  console.log("all contracts hold");
} else if (outcome.ok) {
  for (const fn of outcome.functions.filter(f => !f.passed)) {
    console.log("failed:", fn.name);
  }
} else {
  console.error("error:", outcome.error);
}
```

## Exported functions

### `parse(source: string): string`

Parses `.telos` source and returns a JSON string.

Success:

```json
{
  "ok": true,
  "modules": [
    { "name": "Wallet", "functions": ["deposit", "withdraw"], "invariants": ["T"] }
  ]
}
```

Error:

```json
{ "ok": false, "error": "parse error message" }
```

### `verify(source: string): string`

Parses the source, extracts the constraints, and runs the solver over every function. Returns a JSON
string.

Success:

```json
{
  "ok": true,
  "passed": true,
  "functions": [
    {
      "name": "withdraw",
      "passed": true,
      "checks": [
        {
          "description": "ensures balance >= 0",
          "passed": true,
          "is_ensures": true,
          "is_approximation": false
        }
      ]
    }
  ]
}
```

Error:

```json
{ "ok": false, "error": "..." }
```

When a check fails, its entry includes a `counterexample` object. It maps variable names to integer
values that satisfy the premises and violate the contract.

## Testing

```sh
cargo test -p out-telos-wasm
```

The summary functions are unit-tested natively, so the JSON shapes above are checked without a
browser.

## Related crates

- [`tpt-telos-parser`](../tpt-telos-parser/README.md) and [`tpt-telos-verifier`](../tpt-telos-verifier/README.md):
  the functionality this crate exposes.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
