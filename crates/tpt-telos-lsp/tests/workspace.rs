//! Workspace-wide symbol index (Phase 19): a background scan of `.telos` files under the
//! workspace root, `workspace/symbol`, watched-file updates, and open-document precedence.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tpt_telos_lsp::Server;

/// A fresh, empty directory under the system temp dir for one test.
fn temp_workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("telos-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `file://` URI for `path`, in the form editors send (forward slashes, drive as `/C:/`).
fn file_uri(path: &Path) -> String {
    format!(
        "file:///{}",
        path.to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    )
}

fn initialize(server: &mut Server, root: &Path) {
    let msg = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "rootUri": file_uri(root) }
    });
    let out = server.handle(&msg);
    assert_eq!(
        out[0]["result"]["capabilities"]["workspaceSymbolProvider"],
        true
    );
}

fn workspace_symbols(server: &mut Server, query: &str) -> Vec<Value> {
    let msg = json!({
        "jsonrpc": "2.0", "id": 7, "method": "workspace/symbol",
        "params": { "query": query }
    });
    server.handle(&msg)[0]["result"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn names(symbols: &[Value]) -> Vec<String> {
    symbols
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn initialize_indexes_telos_files_under_root() {
    let root = temp_workspace("scan");
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::write(
        root.join("bank.telos"),
        "module Bank { invariant Ledger { total >= 0 } }",
    )
    .unwrap();
    std::fs::write(
        root.join("nested/gate.telos"),
        "module Gate { invariant Valve { level >= 0 } }",
    )
    .unwrap();
    std::fs::write(root.join("notes.txt"), "invariant NotTelos { x >= 0 }").unwrap();

    let mut server = Server::new();
    initialize(&mut server, &root);
    server.wait_for_index();
    assert_eq!(
        server.indexed_file_count(),
        2,
        "only the two .telos files are indexed"
    );

    let found = names(&workspace_symbols(&mut server, ""));
    assert!(found.contains(&"Ledger".to_string()), "got {found:?}");
    assert!(found.contains(&"Valve".to_string()), "got {found:?}");
    assert!(!found.contains(&"NotTelos".to_string()));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn workspace_symbol_filters_by_query_case_insensitively() {
    let root = temp_workspace("query");
    std::fs::write(
        root.join("a.telos"),
        "module A { invariant Ledger { total >= 0 } }",
    )
    .unwrap();
    std::fs::write(
        root.join("b.telos"),
        "module B { invariant Quota { used >= 0 } }",
    )
    .unwrap();

    let mut server = Server::new();
    initialize(&mut server, &root);
    server.wait_for_index();
    assert_eq!(
        names(&workspace_symbols(&mut server, "LEDG")),
        vec!["Ledger".to_string()]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn open_document_takes_precedence_over_disk_copy() {
    let root = temp_workspace("open");
    let file = root.join("c.telos");
    std::fs::write(&file, "module C { invariant OnDisk { v >= 0 } }").unwrap();

    let mut server = Server::new();
    initialize(&mut server, &root);
    server.wait_for_index();
    assert!(names(&workspace_symbols(&mut server, "OnDisk")).contains(&"OnDisk".to_string()));

    // The editor now holds an unsaved edit that renamed the invariant.
    server.handle(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": { "textDocument": { "uri": file_uri(&file), "text":
            "module C { invariant Edited { v >= 0 } }" } }
    }));
    let after = names(&workspace_symbols(&mut server, ""));
    assert!(after.contains(&"Edited".to_string()), "got {after:?}");
    assert!(
        !after.contains(&"OnDisk".to_string()),
        "stale disk copy leaked: {after:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn watched_file_changes_update_the_index() {
    let root = temp_workspace("watch");
    let file = root.join("d.telos");
    std::fs::write(&file, "module D { invariant First { v >= 0 } }").unwrap();

    let mut server = Server::new();
    initialize(&mut server, &root);
    server.wait_for_index();

    // The file is rewritten on disk and the client reports it as changed.
    std::fs::write(&file, "module D { invariant Second { v >= 0 } }").unwrap();
    server.handle(&json!({
        "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
        "params": { "changes": [{ "uri": file_uri(&file), "type": 2 }] }
    }));
    let changed = names(&workspace_symbols(&mut server, ""));
    assert!(changed.contains(&"Second".to_string()), "got {changed:?}");
    assert!(!changed.contains(&"First".to_string()));

    // Deleting the file removes it from the index.
    std::fs::remove_file(&file).unwrap();
    server.handle(&json!({
        "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
        "params": { "changes": [{ "uri": file_uri(&file), "type": 3 }] }
    }));
    assert!(workspace_symbols(&mut server, "Second").is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn initialized_registers_for_telos_file_watchers() {
    let mut server = Server::new();
    let out = server.handle(&json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["method"], "client/registerCapability");
    assert_eq!(
        out[0]["params"]["registrations"][0]["registerOptions"]["watchers"][0]["globPattern"],
        "**/*.telos"
    );
}

#[test]
fn responses_from_the_client_are_not_answered() {
    let mut server = Server::new();
    // A client's reply to our registration request has an id and no method.
    let out = server
        .handle(&json!({ "jsonrpc": "2.0", "id": "telos-register-watchers", "result": null }));
    assert!(out.is_empty());
}

#[test]
fn definition_resolves_to_a_symbol_in_another_workspace_file() {
    let root = temp_workspace("defn");
    std::fs::write(
        root.join("defs.telos"),
        "module Defs { invariant Ledger { total >= 0 } }",
    )
    .unwrap();
    // The referencing file is open in the editor; `Ledger` is defined only on disk elsewhere.
    let user = root.join("user.telos");
    let user_text = "module User { func f(l: Ledger) ensures l.total >= 0 { } }";
    std::fs::write(&user, user_text).unwrap();

    let mut server = Server::new();
    initialize(&mut server, &root);
    server.wait_for_index();
    server.handle(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": { "textDocument": { "uri": file_uri(&user), "text": user_text } }
    }));

    // Position of `Ledger` in the parameter list: line 0, after `l: `.
    let col = user_text.find("Ledger").unwrap() as u64;
    let out = server.handle(&json!({
        "jsonrpc": "2.0", "id": 9, "method": "textDocument/definition",
        "params": {
            "textDocument": { "uri": file_uri(&user) },
            "position": { "line": 0, "character": col + 1 }
        }
    }));
    let target = out[0]["result"]["uri"]
        .as_str()
        .expect("definition location");
    assert!(
        target.ends_with("defs.telos"),
        "definition should be in defs.telos, got {target}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
