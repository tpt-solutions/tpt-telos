//! Syntax-form coverage for the parser.
//!
//! Each test exercises one production from `src/grammar.ebnf` that the example
//! fixtures don't reach: typed `let`, `if`/`match` statements, tuple/generic/
//! array/slice types, `Ok`/`Err` and `if`/`match` expressions, aggregates,
//! `?`, indexing, negative patterns, and the malformed-input error branches.

use tpt_telos_parser::ast::*;
use tpt_telos_parser::parse;

fn body_of(src: &str) -> Vec<Stmt> {
    let modules = parse(src).unwrap_or_else(|e| panic!("parse failed: {e}\n{src}"));
    for item in &modules[0].items {
        if let Item::Func(f) = item {
            return f.body.clone();
        }
    }
    panic!("no func in fixture");
}

fn wrap_body(body: &str) -> String {
    format!("module M {{ func f(a: Account, n: Int) {{ {body} }} }}")
}

fn assert_parses(src: &str) {
    if let Err(e) = parse(src) {
        panic!("expected to parse, got error: {e}\n{src}");
    }
}

fn assert_rejected(src: &str) {
    assert!(parse(src).is_err(), "expected a parse error for:\n{src}");
}

// ---- types ------------------------------------------------------------------

#[test]
fn generic_result_return_type_parses() {
    assert_parses("module M { func f(x: Int) -> Result<Int, Int> { return Ok(x); } }");
}

#[test]
fn tuple_and_parenthesised_types_parse() {
    assert_parses("module M { func f(p: (Int, Int)) { } }");
    // A parenthesised single type is just that type.
    assert_parses("module M { func f(p: (Int)) { } }");
}

#[test]
fn array_and_slice_types_parse() {
    assert_parses("module M { func f(xs: [Int; 4]) { } }");
    assert_parses("module M { func f(xs: [Int]) { } }");
}

#[test]
fn generic_named_type_parses() {
    assert_parses("module M { func f(x: Wrapper<Int>) { } }");
}

#[test]
fn bad_array_length_is_rejected() {
    assert_rejected("module M { func f(xs: [Int; y]) { } }");
}

// ---- statements -------------------------------------------------------------

#[test]
fn typed_and_untyped_let_bindings() {
    let body = body_of(&wrap_body("let x: Int = n; let y = n + 1;"));
    assert_eq!(body.len(), 2);
    assert!(matches!(&body[0], Stmt::Let(l) if l.ty.is_some()));
    assert!(matches!(&body[1], Stmt::Let(l) if l.ty.is_none()));
}

#[test]
fn return_with_and_without_value() {
    let body = body_of(&wrap_body("return n; return;"));
    assert!(matches!(&body[0], Stmt::Return(Some(_))));
    assert!(matches!(&body[1], Stmt::Return(None)));
}

#[test]
fn if_statement_with_else_and_without() {
    let body = body_of(&wrap_body(
        "if n > 0 { return n; } else { return 0; } if n == 0 { }",
    ));
    match &body[0] {
        Stmt::If(i) => {
            assert_eq!(i.then_body.len(), 1);
            assert!(i.else_body.is_some());
        }
        other => panic!("expected if statement, got {other:?}"),
    }
    match &body[1] {
        Stmt::If(i) => assert!(i.else_body.is_none()),
        other => panic!("expected if statement, got {other:?}"),
    }
}

#[test]
fn match_statement_with_block_and_single_statement_arms() {
    assert_parses(&wrap_body(
        "match n { 0 => { return 1; } -1 => return 2; _ => { return 3; } }",
    ));
}

#[test]
fn compound_assignments_and_plain_assignment() {
    assert_parses(&wrap_body(
        "mutate state { a.balance -= n; a.balance = n; }",
    ));
    assert_parses(&wrap_body("a.balance += n;"));
}

#[test]
fn expression_statement_and_empty_return_are_accepted() {
    assert_parses(&wrap_body("n; return"));
}

#[test]
fn stray_token_in_statement_position_is_rejected() {
    assert_rejected(&wrap_body("= 3;"));
}

// ---- patterns ---------------------------------------------------------------

#[test]
fn constructor_and_negative_patterns_in_match() {
    assert_parses(&wrap_body(
        "match n { Some(x) => { return x; } Pair(a, _) => { return 0; } -5 => { return 1; } _ => { return 2; } }",
    ));
}

#[test]
fn negative_pattern_needs_an_integer() {
    assert_rejected(&wrap_body("match n { -x => { return 1; } }"));
}

#[test]
fn bad_pattern_token_is_rejected() {
    assert_rejected(&wrap_body("match n { ) => { return 1; } }"));
}

// ---- expressions ------------------------------------------------------------

#[test]
fn if_and_match_expressions_in_contracts() {
    assert_parses("module M { func f(n: Int) ensures (if n > 0 { 1 } else { 0 }) >= 0 { } }");
    assert_parses("module M { func f(n: Int) ensures match n { 0 => n == 0, _ => true, } { } }");
}

#[test]
fn ok_and_err_constructors() {
    assert_parses("module M { func f(n: Int) -> Result<Int, Int> { return Ok(n); } }");
    assert_parses("module M { func f(n: Int) -> Result<Int, Int> { return Err(n); } }");
}

#[test]
fn try_operator_and_method_and_index_postfixes() {
    assert_parses(&wrap_body(
        "let v = g(n)?; let w = a.items[0]; let z = a.get().value;",
    ));
}

#[test]
fn calls_with_multiple_arguments() {
    assert_parses(&wrap_body("let v = combine(n, n, 1);"));
}

#[test]
fn aggregates_and_forall_with_range() {
    assert_parses(
        "module M { invariant T { sum(1, 2) >= 0 } func f(n: Int) ensures min(n, 1) <= n \
         ensures max(n, 1) >= n ensures count(n) >= 0 \
         ensures forall i: Int in 0..3 { i >= 0 } { } }",
    );
}

#[test]
fn bool_literals_and_parenthesised_expressions() {
    assert_parses("module M { func f(n: Int) requires (true) && false || n > 0 { } }");
}

#[test]
fn stray_expression_token_is_rejected() {
    assert_rejected("module M { func f(n: Int) requires ) { } }");
}

#[test]
fn calling_a_non_function_is_rejected() {
    assert_rejected(&wrap_body("let v = (n + 1)(2);"));
}

// ---- items ------------------------------------------------------------------

#[test]
fn struct_and_enum_definitions() {
    assert_parses(
        "module Types { struct Pair { a: Int, b: Int, } \
         enum Color { Red, Rgb { r: Int, g: Int }, } }",
    );
}

#[test]
fn struct_field_missing_colon_is_rejected() {
    assert_rejected("module Types { struct Pair { a Int } }");
}

#[test]
fn attributes_with_identifier_and_string_arguments() {
    assert_parses(
        "@boundary(cpu_bound) @state(ephemeral) module M { \
         @resource(class = \"db:users\") invariant T { x >= 0 } }",
    );
    assert_parses("@boundary(replication_factor = 3) module M { }");
}

#[test]
fn attribute_argument_must_be_a_literal() {
    assert_rejected("@boundary(= ) module M { }");
}

#[test]
fn unknown_resource_attribute_key_is_rejected() {
    assert_rejected("module M { @resource(owner = \"x\") invariant T { x >= 0 } }");
}

#[test]
fn unexpected_top_level_token_is_rejected() {
    assert_rejected("module M { 42 }");
}

#[test]
fn parse_error_for_unterminated_block() {
    assert_rejected("module M { func f(n: Int) { ");
}
