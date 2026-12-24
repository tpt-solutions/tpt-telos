//! WASM bindings for the tpt-telos parser and verifier.
//!
//! Exposes two functions to JavaScript:
//! - `parse(source)` — parse `.telos` source and return a JSON summary.
//! - `verify(source)` — parse + extract IR + verify contracts, return a JSON summary.
//!
//! The logic lives in the plain Rust functions [`parse_summary`] and
//! [`verify_summary`], which return `serde_json::Value` and run on any target
//! (so they are covered by native unit tests). The `#[wasm_bindgen]` exports
//! are thin wrappers that only serialize that value into a `JsValue`.

use serde_json::{json, Value};
use tpt_telos_parser::ast::Item;
use wasm_bindgen::prelude::*;

/// Parse `.telos` source and return a JSON value.
///
/// # Success
/// ```json
/// {
///   "ok": true,
///   "modules": [
///     { "name": "MyModule", "functions": ["foo", "bar"], "invariants": ["T"] }
///   ]
/// }
/// ```
///
/// # Error
/// ```json
/// { "ok": false, "error": "parse error message" }
/// ```
#[wasm_bindgen]
pub fn parse(source: &str) -> JsValue {
    JsValue::from_str(&parse_summary(source).to_string())
}

/// Parse `.telos` source, extract IR constraints, and verify all contracts.
///
/// # Success
/// ```json
/// {
///   "ok": true,
///   "passed": true,
///   "functions": [
///     {
///       "name": "withdraw",
///       "passed": true,
///       "checks": [
///         { "description": "ensures balance >= 0", "passed": true, "is_ensures": true }
///       ]
///     }
///   ]
/// }
/// ```
///
/// # Error
/// ```json
/// { "ok": false, "error": "..." }
/// ```
#[wasm_bindgen]
pub fn verify(source: &str) -> JsValue {
    JsValue::from_str(&verify_summary(source).to_string())
}

/// Native-testable form of [`parse`]: returns the same JSON as a `Value`.
pub fn parse_summary(source: &str) -> Value {
    let modules = match tpt_telos_parser::parse(source) {
        Ok(m) => m,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let mods: Vec<Value> = modules
        .iter()
        .map(|m| {
            let mut functions = Vec::new();
            let mut invariants = Vec::new();
            for item in &m.items {
                match item {
                    Item::Func(f) => functions.push(f.name.clone()),
                    Item::Invariant(i) => invariants.push(i.name.clone()),
                    // Structs and enums are not part of this summary.
                    Item::Struct(_) | Item::Enum(_) => {}
                }
            }
            json!({
                "name": m.name,
                "functions": functions,
                "invariants": invariants,
            })
        })
        .collect();

    json!({ "ok": true, "modules": mods })
}

/// Native-testable form of [`verify`]: returns the same JSON as a `Value`.
pub fn verify_summary(source: &str) -> Value {
    let modules = match tpt_telos_parser::parse(source) {
        Ok(m) => m,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let problems = match tpt_telos_ir::extract::extract(&modules) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let mut overall_passed = true;
    let mut functions: Vec<Value> = Vec::new();

    for problem in &problems {
        let result = tpt_telos_verifier::verify::verify(problem);

        let checks: Vec<Value> = result
            .checks
            .iter()
            .map(|c| {
                let mut entry = json!({
                    "description": c.description,
                    "passed": c.passed,
                    "is_ensures": c.is_ensures,
                    "is_approximation": c.is_approximation,
                });
                if let Some(g) = c.or_group {
                    entry["or_group"] = json!(g);
                }
                if let Some(ref ce) = c.counterexample {
                    // Render the counterexample as a map of variable -> value.
                    let ce_map: serde_json::Map<String, Value> =
                        ce.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
                    entry["counterexample"] = Value::Object(ce_map);
                }
                entry
            })
            .collect();

        if !result.all_passed {
            overall_passed = false;
        }

        functions.push(json!({
            "name": result.func_name,
            "passed": result.all_passed,
            "checks": checks,
        }));
    }

    json!({
        "ok": true,
        "passed": overall_passed,
        "functions": functions,
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_summary, verify_summary};

    const WALLET: &str = r#"
@boundary(cpu_bound) module Wallet {
    invariant Account { balance >= 0 }
    func deposit(a: Account, amount: i64)
        requires amount >= 0
        ensures a.balance == old(a.balance) + amount
    {
        mutate state {
            a.balance += amount;
        }
    }
}
"#;

    const BAD: &str = r#"
module Bad {
    invariant Counter { v >= 0 }
    func bump(c: Counter, flag: Int)
        requires flag == 1 || flag == 2
        ensures c.v >= 50 || c.v == 77
    {
        mutate state {
            c.v += flag;
        }
    }
}
"#;

    #[test]
    fn parse_summary_lists_modules_functions_and_invariants() {
        let v = parse_summary(WALLET);
        assert_eq!(v["ok"], true);
        let m = &v["modules"][0];
        assert_eq!(m["name"], "Wallet");
        assert_eq!(m["functions"], serde_json::json!(["deposit"]));
        assert_eq!(m["invariants"], serde_json::json!(["Account"]));
    }

    #[test]
    fn parse_summary_reports_parse_errors() {
        let v = parse_summary("module {");
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn parse_summary_ignores_struct_and_enum_items() {
        let src = "module Types { struct Pair { a: Int, b: Int } enum Color { Red, Blue } }";
        let v = parse_summary(src);
        assert_eq!(v["ok"], true);
        assert_eq!(v["modules"][0]["functions"], serde_json::json!([]));
        assert_eq!(v["modules"][0]["invariants"], serde_json::json!([]));
    }

    #[test]
    fn verify_summary_passes_for_correct_contracts() {
        let v = verify_summary(WALLET);
        assert_eq!(v["ok"], true);
        assert_eq!(v["passed"], true);
        assert_eq!(v["functions"][0]["name"], "deposit");
        assert_eq!(v["functions"][0]["passed"], true);
        assert!(v["functions"][0]["checks"]
            .as_array()
            .is_some_and(|c| !c.is_empty()));
    }

    #[test]
    fn verify_summary_reports_counterexample_and_or_group_on_failure() {
        let v = verify_summary(BAD);
        assert_eq!(v["ok"], true);
        assert_eq!(v["passed"], false);
        let checks = v["functions"][0]["checks"].as_array().unwrap();
        let failing = checks
            .iter()
            .find(|c| c["passed"] == false)
            .expect("a failing check");
        assert!(failing.get("or_group").is_some());
        assert!(failing["counterexample"].is_object());
    }

    #[test]
    fn verify_summary_reports_parse_errors() {
        let v = verify_summary("module {");
        assert_eq!(v["ok"], false);
        assert!(v.get("error").is_some());
    }
}
