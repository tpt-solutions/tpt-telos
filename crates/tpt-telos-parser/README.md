# tpt-telos-parser

Lexer, parser, and AST for the [tpt-telos](https://github.com/tpt-solutions/tpt-telos) language.

This is the first stage of the tpt-telos compiler pipeline. It is part of the
[tpt-telos](https://github.com/tpt-solutions/tpt-telos) workspace; every other library crate depends
on it.

## Overview

`tpt-telos-parser` turns `.telos` source text into a typed abstract syntax tree (`Vec<Module>`). The
lexer and recursive-descent parser are hand-written, so the crate has no parser-generator dependency
and no runtime dependencies at all.

The authoritative grammar is [`src/grammar.ebnf`](https://github.com/tpt-solutions/tpt-telos/blob/master/crates/tpt-telos-parser/src/grammar.ebnf).
Keep it in sync with `lexer.rs`, `parser.rs`, and `ast.rs` when the language changes.

## Features

- **Top-level items:** `module`, `invariant`, `struct`, `enum`, and `func`.
- **Contracts:** `requires` and `ensures` clauses, with `old(e)` for pre-state values.
- **Attributes:** `@boundary(...)`, `@state(persistent | ephemeral)`, `@eject(...)`, and
  `@resource(class = "...")`. Attributes are stored verbatim; routing decisions live in
  `tpt-telos-router`.
- **Statements:** `let`, `if` / `else`, `match`, assignments, `mutate state { ... }` blocks, and
  expression statements (which have no effect on state).
- **Expressions:** arithmetic, comparisons, `&&` / `||`, the boolean literals `true` and `false`,
  calls and method calls, constant indexing, `forall` quantifiers, `sum` / `count` / `min` / `max`
  aggregates, and the `?` operator.
- **Types:** named types, generics, tuples, fixed-size arrays `[T; N]`, and slices.
- **Source positions:** `Span` and `LineIndex` map byte offsets to line and column. The CLI and
  LSP use them for caret-style diagnostics.

## Installation

```toml
[dependencies]
tpt-telos-parser = "0.2"
```

## Quick start

The example below is a trimmed version of [`examples/wallet.telos`](https://github.com/tpt-solutions/tpt-telos/blob/master/examples/wallet.telos):

```rust
use tpt_telos_parser::{parse, Item};

let src = r#"
@boundary(cpu_bound)
module PaymentGateway {
    invariant Wallet {
        balance >= 0
    }

    func transfer(from: Wallet, to: Wallet, amount: PositiveInt)
        requires from.balance >= amount
        ensures from.balance == old(from.balance) - amount
        ensures to.balance == old(to.balance) + amount
    {
        mutate state {
            from.balance -= amount
            to.balance += amount
        }
    }
}
"#;

match parse(src) {
    Ok(modules) => {
        for module in &modules {
            println!("module {} ({} items)", module.name, module.items.len());
            for item in &module.items {
                if let Item::Func(f) = item {
                    println!("  func {}: {} requires, {} ensures",
                        f.name, f.requires.len(), f.ensures.len());
                }
            }
        }
    }
    Err(msg) => eprintln!("parse error: {msg}"),
}
```

## Public API

| Item | Description |
|------|-------------|
| `parse(src: &str) -> Result<Vec<Module>, String>` | Lex and parse a complete source file |
| `lex(src: &str) -> Result<Vec<Spanned>, String>` | Token stream, each token carrying its byte span |
| `parser::Parser` | The underlying recursive-descent parser |
| `Module` | `{ attributes, name, items }` |
| `Item` | `Invariant`, `Func`, `Struct`, or `Enum` |
| `Func` | `{ attributes, name, params, return_ty, requires, ensures, body }` |
| `Attribute` / `Arg` | An `@name(...)` attribute and its arguments |
| `Stmt`, `Expr`, `Pattern`, `Type`, `Literal` | Statement, expression, pattern, type, and literal nodes |
| `Span`, `LineIndex` | Source positions and byte-offset-to-line/column conversion |

All AST types are re-exported at the crate root (`pub use ast::*`), so `use tpt_telos_parser::*`
is enough for most consumers.

## Errors

`parse` and `lex` return `Err(String)`. The message names what the parser expected and what it
found (for example `expected identifier, found ...`). Structured positions are available through
`Span` and `LineIndex`; `tpt-telos-lsp` and the `telos` CLI use them to point at the offending
text.

## Testing

```sh
cargo test -p tpt-telos-parser
```

The suite has unit tests in `src/` plus `tests/lexer.rs`, `tests/parser.rs`, `tests/span.rs`, and
`tests/syntax_forms.rs`, which exercises the grammar's productions.

## Related crates

- [`tpt-telos-ir`](../tpt-telos-ir/README.md): lowers the AST to verification constraints.
- [`tpt-telos-router`](../tpt-telos-router/README.md): reads the `@boundary` and `@state` attributes.
- [`tpt-telos`](../tpt-telos-cli/README.md): the `telos` command-line tool.

## Changelog

See [CHANGELOG.md](CHANGELOG.md).

## Contributing

Contributions are accepted through GitHub Issues only; see
[CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-telos/blob/master/CONTRIBUTING.md).

## License

Licensed under either of [MIT](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-MIT)
or [Apache-2.0](https://github.com/tpt-solutions/tpt-telos/blob/master/LICENSE-APACHE), at your option.
