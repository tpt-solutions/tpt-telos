//! `mutate state` inside `if` and `match` arms must lower to plain assignments
//! and make the parameter mutable, in every backend.

use std::collections::HashMap;
use tpt_telos_agent::{transpile_module, StaticAgent};
use tpt_telos_codegen::{generate_program, go::generate_go_package};
use tpt_telos_parser::{ast::Module, parse};

const BRANCHES: &str = r#"
module Dispatch {
    struct Counter { hits: Int }
    func tally(c: Counter, code: Int)
        requires code >= 0 && code <= 2
        ensures c.hits >= old(c.hits)
    {
        match code {
            0 => { mutate state { c.hits += 1; } }
            1 => { mutate state { c.hits += 2; } }
            _ => { mutate state { c.hits += 0; } }
        }
    }
    func bump(c: Counter, flag: Int)
        requires flag >= 0
        ensures c.hits >= old(c.hits)
    {
        if flag > 0 {
            mutate state { c.hits += flag; }
        } else {
            mutate state { c.hits += 0; }
        }
    }
}
"#;

fn transpiled(src: &str) -> (Vec<Module>, Vec<tpt_telos_agent::FuncOutcome>) {
    let modules = parse(src).expect("fixture parses");
    let agent = StaticAgent::new();
    let mut outcomes = Vec::new();
    for m in &modules {
        outcomes.extend(transpile_module(m, &agent).expect("transpiles"));
    }
    (modules, outcomes)
}

#[test]
fn rust_branch_mutations_lower_to_assignments_with_mut_params() {
    let (modules, outcomes) = transpiled(BRANCHES);
    let rust = generate_program(&modules, &outcomes);
    assert!(
        !rust.contains("mutate state"),
        "mutate must not leak into Rust:\n{rust}"
    );
    assert!(
        rust.contains("c: &mut Counter"),
        "branch-mutated param must be &mut:\n{rust}"
    );
    assert!(
        rust.contains("c.hits += 1;"),
        "expected lowered assignment:\n{rust}"
    );
}

#[test]
fn go_branch_mutations_lower_to_assignments() {
    let (modules, outcomes) = transpiled(BRANCHES);
    let mut bodies: HashMap<String, Vec<tpt_telos_parser::ast::Stmt>> = HashMap::new();
    for o in &outcomes {
        bodies.insert(o.func_name.clone(), o.final_candidate.stmts.clone());
    }
    let refs: Vec<&Module> = modules.iter().collect();
    let go = generate_go_package(&refs, &bodies, "dispatch");
    assert!(
        !go.contains("mutate state"),
        "mutate must not leak into Go:\n{go}"
    );
}
