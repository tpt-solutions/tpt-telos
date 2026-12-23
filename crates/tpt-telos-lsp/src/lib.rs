//! Language Server Protocol server for tpt-telos (Phase 4).
//!
//! Provides real-time, in-editor feedback for `.telos` files:
//!   * **diagnostics** -- parse errors and unsatisfied mathematical contracts,
//!     published on open/change/save (ejected functions are reported as trusted),
//!   * **hover** -- a function's signature, routing target, contract, and
//!     verification status,
//!   * **custom requests** -- `telos/verify` (a verification summary) and
//!     `telos/eject` (a preview of the ejected raw Rust/Go with contract guards).
//!
//! The protocol layer speaks JSON-RPC 2.0 over stdio with `Content-Length`
//! framing. The [`Server`] message handler is decoupled from I/O so it can be
//! unit-tested by feeding it JSON values directly.

pub mod analysis;

use std::collections::HashMap;
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use serde_json::{json, Value};

pub use analysis::{
    analyze, build_index, code_actions, completion_items, definition_at, diagnostics,
    format_source, hover_markdown, inlay_hints, references_at, word_at_pos, Diagnostic, InlayHint,
    Location, QuickFix, SymKind, Symbol, SymbolIndex,
};

/// Upper bound on `.telos` files indexed from the workspace, so a very large tree cannot
/// exhaust memory. Files beyond the bound are not indexed (open documents always are).
pub const MAX_INDEXED_FILES: usize = 5_000;

/// Message from the background workspace scanner to the server.
enum IndexMsg {
    File(PathBuf, String),
    Done,
}

/// The language server state: open documents, the workspace index, and lifecycle flags.
pub struct Server {
    documents: HashMap<String, String>,
    /// `.telos` files discovered on disk under the workspace root, keyed by path. An open
    /// document with the same path takes precedence over the on-disk copy.
    workspace_files: BTreeMap<PathBuf, String>,
    /// Channel from the background indexer, while a scan is still running.
    indexer: Option<Receiver<IndexMsg>>,
    shutdown: bool,
    exit: bool,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    /// Create a new, idle language server instance.
    ///
    /// # Examples
    ///
    /// ```
    /// use tpt_telos_lsp::Server;
    ///
    /// let server = Server::new();
    /// assert!(!server.should_exit());
    /// ```
    pub fn new() -> Self {
        Server {
            documents: HashMap::new(),
            workspace_files: BTreeMap::new(),
            indexer: None,
            shutdown: false,
            exit: false,
        }
    }

    /// Start indexing every `.telos` file under `root` on a background thread.
    ///
    /// Results are merged into the index as the server handles later messages (see
    /// [`Server::handle`]). Use [`Server::wait_for_index`] to block until the scan has
    /// finished, for example in tests.
    pub fn start_indexing(&mut self, root: PathBuf) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut stack = vec![root];
            let mut count = 0usize;
            'walk: while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if file_type.is_dir() {
                        let name = entry.file_name();
                        let name = name.to_string_lossy();
                        // Hidden directories, build output and vendored code are not sources.
                        if name.starts_with('.')
                            || matches!(name.as_ref(), "target" | "node_modules")
                        {
                            continue;
                        }
                        stack.push(path);
                    } else if file_type.is_file() && is_telos_file(&path) {
                        if count >= MAX_INDEXED_FILES {
                            break 'walk;
                        }
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            count += 1;
                            if tx.send(IndexMsg::File(path, text)).is_err() {
                                return; // the server was dropped
                            }
                        }
                    }
                }
            }
            let _ = tx.send(IndexMsg::Done);
        });
        self.indexer = Some(rx);
    }

    /// Merge any results the background indexer has produced so far, without blocking.
    fn drain_index(&mut self) {
        let Some(rx) = self.indexer.take() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(IndexMsg::File(path, text)) => {
                    self.workspace_files.insert(path, text);
                }
                Ok(IndexMsg::Done) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {
                    self.indexer = Some(rx);
                    return;
                }
            }
        }
    }

    /// Block until the background workspace scan has finished and merge all its results.
    pub fn wait_for_index(&mut self) {
        let Some(rx) = self.indexer.take() else {
            return;
        };
        while let Ok(msg) = rx.recv() {
            match msg {
                IndexMsg::File(path, text) => {
                    self.workspace_files.insert(path, text);
                }
                IndexMsg::Done => break,
            }
        }
    }

    /// Number of `.telos` files in the workspace index (on-disk files only).
    pub fn indexed_file_count(&self) -> usize {
        self.workspace_files.len()
    }

    /// Whether the client has requested the server to exit.
    ///
    /// # Examples
    ///
    /// ```
    /// use tpt_telos_lsp::Server;
    /// use serde_json::json;
    ///
    /// let mut server = Server::new();
    /// assert!(!server.should_exit());
    ///
    /// server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "shutdown" }));
    /// assert!(!server.should_exit()); // shutdown sets internal flag, not exit yet
    ///
    /// server.handle(&json!({ "jsonrpc": "2.0", "method": "exit" }));
    /// assert!(server.should_exit());
    /// ```
    pub fn should_exit(&self) -> bool {
        self.exit
    }

    /// Handle one incoming JSON-RPC message, returning zero or more outgoing
    /// messages (responses and/or notifications) to write back to the client.
    ///
    /// # Examples
    ///
    /// ```
    /// use tpt_telos_lsp::Server;
    /// use serde_json::json;
    ///
    /// let mut server = Server::new();
    ///
    /// // Initialize: the server responds with its capability advertisement.
    /// let responses = server.handle(&json!({
    ///     "jsonrpc": "2.0",
    ///     "id": 1,
    ///     "method": "initialize",
    ///     "params": {}
    /// }));
    /// assert_eq!(responses.len(), 1);
    /// assert!(responses[0]["result"]["capabilities"]["hoverProvider"].as_bool().unwrap());
    ///
    /// // Open a document: the server publishes diagnostics.
    /// let responses = server.handle(&json!({
    ///     "jsonrpc": "2.0",
    ///     "method": "textDocument/didOpen",
    ///     "params": {
    ///         "textDocument": {
    ///             "uri": "file:///test.telos",
    ///             "text": "module M {}"
    ///         }
    ///     }
    /// }));
    /// assert_eq!(responses[0]["method"], "textDocument/publishDiagnostics");
    /// ```
    pub fn handle(&mut self, msg: &Value) -> Vec<Value> {
        self.drain_index();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();

        // A response to a request we sent (for example to `client/registerCapability`)
        // carries no method. It needs no reply.
        if method.is_empty() && msg.get("id").is_some() {
            return vec![];
        }

        match method {
            "initialize" => {
                if let Some(root) = workspace_root(&msg["params"]) {
                    self.start_indexing(root);
                }
                vec![response(
                    id,
                    json!({
                        "capabilities": {
                            "textDocumentSync": 1,
                            "hoverProvider": true,
                            "codeActionProvider": true,
                            "documentFormattingProvider": true,
                            "definitionProvider": true,
                            "referencesProvider": true,
                            "workspaceSymbolProvider": true,
                            "completionProvider": { "triggerCharacters": [".", "("] },
                            "inlayHintProvider": true
                        },
                        "serverInfo": { "name": "telos-lsp", "version": env!("CARGO_PKG_VERSION") }
                    }),
                )]
            }
            "initialized" => {
                // Ask the client to report changes to `.telos` files on disk, so the
                // workspace index stays current without a restart.
                vec![json!({
                    "jsonrpc": "2.0",
                    "id": "telos-register-watchers",
                    "method": "client/registerCapability",
                    "params": {
                        "registrations": [{
                            "id": "telos-watch-files",
                            "method": "workspace/didChangeWatchedFiles",
                            "registerOptions": {
                                "watchers": [{ "globPattern": "**/*.telos" }]
                            }
                        }]
                    }
                })]
            }
            "workspace/didChangeWatchedFiles" => {
                for change in msg["params"]["changes"].as_array().into_iter().flatten() {
                    let Some(path) = change["uri"].as_str().and_then(uri_to_path) else {
                        continue;
                    };
                    // 3 = Deleted; 1 = Created and 2 = Changed both re-read the file.
                    if change["type"].as_u64() == Some(3) {
                        self.workspace_files.remove(&path);
                    } else if is_telos_file(&path) {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            self.workspace_files.insert(path, text);
                        }
                    }
                }
                vec![]
            }
            "workspace/symbol" => {
                let query = msg["params"]["query"].as_str().unwrap_or("").to_lowercase();
                let docs = self.index_docs();
                let idx = build_index(&docs);
                let symbols = idx
                    .symbols
                    .iter()
                    .filter(|s| !matches!(s.kind, SymKind::Param))
                    .filter(|s| s.name.to_lowercase().contains(&query))
                    .map(|s| {
                        json!({
                            "name": s.name,
                            "kind": lsp_symbol_kind(s.kind),
                            "location": {
                                "uri": s.uri,
                                "range": {
                                    "start": { "line": s.line, "character": s.character },
                                    "end": { "line": s.line, "character": s.end_character }
                                }
                            }
                        })
                    })
                    .collect::<Vec<_>>();
                vec![response(id, json!(symbols))]
            }
            "shutdown" => {
                self.shutdown = true;
                vec![response(id, Value::Null)]
            }
            "exit" => {
                self.exit = true;
                vec![]
            }
            "textDocument/didOpen" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let text = msg["params"]["textDocument"]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                self.documents.insert(uri.clone(), text);
                vec![self.publish(&uri)]
            }
            "textDocument/didChange" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                if let Some(changes) = msg["params"]["contentChanges"].as_array() {
                    if let Some(last) = changes.last() {
                        if let Some(text) = last["text"].as_str() {
                            self.documents.insert(uri.clone(), text.to_string());
                        }
                    }
                }
                vec![self.publish(&uri)]
            }
            "textDocument/didSave" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                vec![self.publish(&uri)]
            }
            "textDocument/didClose" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                self.documents.remove(&uri);
                vec![publish_diagnostics(&uri, &[])]
            }
            "textDocument/hover" => {
                let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap_or("");
                let line = msg["params"]["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = msg["params"]["position"]["character"].as_u64().unwrap_or(0) as usize;
                let result = self
                    .documents
                    .get(uri)
                    .and_then(|text| hover_markdown(text, line, ch))
                    .map(|md| json!({ "contents": { "kind": "markdown", "value": md } }))
                    .unwrap_or(Value::Null);
                vec![response(id, result)]
            }
            "textDocument/codeAction" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let actions: Vec<Value> = self
                    .documents
                    .get(&uri)
                    .map(|text| code_actions(text))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|fix| {
                        json!({
                            "title": fix.title,
                            "kind": "quickfix",
                            "edit": {
                                "changes": {
                                    uri.clone(): [{
                                        "range": {
                                            "start": { "line": fix.line, "character": 0 },
                                            "end": { "line": fix.line, "character": 0 }
                                        },
                                        "newText": fix.new_text
                                    }]
                                }
                            }
                        })
                    })
                    .collect();
                vec![response(id, json!(actions))]
            }
            "textDocument/formatting" => {
                let uri = msg["params"]["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let result = match self.documents.get(&uri) {
                    Some(text) => match format_source(text) {
                        Ok(formatted) => {
                            let line_count = text.lines().count();
                            let last_line_len = text.lines().last().map(|l| l.len()).unwrap_or(0);
                            json!([{
                                "range": {
                                    "start": { "line": 0, "character": 0 },
                                    "end": {
                                        "line": line_count,
                                        "character": last_line_len
                                    }
                                },
                                "newText": formatted
                            }])
                        }
                        Err(_) => json!([]),
                    },
                    None => json!([]),
                };
                vec![response(id, result)]
            }
            "telos/verify" => {
                let uri = msg["params"]["uri"].as_str().unwrap_or("");
                let result = match self.documents.get(uri) {
                    Some(text) => verify_summary(text),
                    None => json!({ "error": "document not open" }),
                };
                vec![response(id, result)]
            }
            "telos/eject" => {
                let uri = msg["params"]["uri"].as_str().unwrap_or("");
                let func = msg["params"]["func"].as_str();
                let result = match self.documents.get(uri) {
                    Some(text) => match eject_preview(text, func) {
                        Ok(preview) => json!({ "preview": preview }),
                        Err(e) => json!({ "error": e }),
                    },
                    None => json!({ "error": "document not open" }),
                };
                vec![response(id, result)]
            }
            "textDocument/definition" => {
                let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap_or("");
                let line = msg["params"]["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = msg["params"]["position"]["character"].as_u64().unwrap_or(0) as usize;
                let docs = self.index_docs();
                let out = self
                    .documents
                    .get(uri)
                    .and_then(|text| word_at_pos(text, line, ch))
                    .and_then(|w| {
                        let idx = build_index(&docs);
                        definition_at(&idx, &w)
                    })
                    .map(location_to_json)
                    .unwrap_or(Value::Null);
                vec![response(id, out)]
            }
            "textDocument/references" => {
                let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap_or("");
                let line = msg["params"]["position"]["line"].as_u64().unwrap_or(0) as usize;
                let ch = msg["params"]["position"]["character"].as_u64().unwrap_or(0) as usize;
                let docs = self.index_docs();
                let locations = self
                    .documents
                    .get(uri)
                    .and_then(|text| word_at_pos(text, line, ch))
                    .map(|w| {
                        let idx = build_index(&docs);
                        references_at(&idx, &w)
                            .into_iter()
                            .map(location_to_json)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                vec![response(id, json!(locations))]
            }
            "textDocument/completion" => {
                let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap_or("");
                let items = match self.documents.get(uri) {
                    Some(_) => {
                        let docs = self.index_docs();
                        let idx = build_index(&docs);
                        completion_items(&idx)
                            .into_iter()
                            .map(|(label, kind)| json!({ "label": label, "kind": kind }))
                            .collect::<Vec<_>>()
                    }
                    None => Vec::new(),
                };
                vec![response(id, json!(items))]
            }
            "textDocument/inlayHint" => {
                let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap_or("");
                let hints = self
                    .documents
                    .get(uri)
                    .map(|text| inlay_hints(text, uri))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|h| {
                        json!({
                            "position": { "line": h.line, "character": h.character },
                            "label": h.label,
                            "kind": h.kind,
                            "paddingLeft": true
                        })
                    })
                    .collect::<Vec<_>>();
                vec![response(id, json!(hints))]
            }
            _ => {
                if id.is_some() {
                    vec![error_response(
                        id,
                        -32601,
                        &format!("method not found: {method}"),
                    )]
                } else {
                    vec![]
                }
            }
        }
    }

    fn publish(&self, uri: &str) -> Value {
        let diags = self
            .documents
            .get(uri)
            .map(|text| diagnostics(text))
            .unwrap_or_default();
        publish_diagnostics(uri, &diags)
    }

    /// Snapshot of the workspace as `(uri, text)` pairs, for the symbol index: every
    /// indexed on-disk `.telos` file, plus every open document. An open document replaces
    /// the on-disk copy of the same file, so unsaved edits are what gets indexed.
    fn index_docs(&self) -> Vec<(String, String)> {
        let open_paths: HashSet<PathBuf> = self
            .documents
            .keys()
            .filter_map(|u| uri_to_path(u))
            .collect();
        let mut docs: Vec<(String, String)> = self
            .workspace_files
            .iter()
            .filter(|(path, _)| !open_paths.contains(*path))
            .map(|(path, text)| (path_to_uri(path), text.clone()))
            .collect();
        docs.extend(self.documents.iter().map(|(u, t)| (u.clone(), t.clone())));
        docs
    }
}

/// True for a path with the `.telos` extension.
fn is_telos_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "telos")
}

/// The workspace root from `initialize` params: `rootUri`, then the first workspace folder,
/// then the legacy `rootPath`.
fn workspace_root(params: &Value) -> Option<PathBuf> {
    let uri = params.get("rootUri").and_then(Value::as_str).or_else(|| {
        params
            .pointer("/workspaceFolders/0/uri")
            .and_then(Value::as_str)
    });
    match uri {
        Some(u) => uri_to_path(u),
        None => params
            .get("rootPath")
            .and_then(Value::as_str)
            .map(PathBuf::from),
    }
}

/// Convert a `file://` URI to a local path, decoding percent-escapes. Returns `None` for
/// other schemes (such as `untitled:`).
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    // Windows URIs look like `file:///d:/dir`: drop the slash before the drive letter.
    let bytes = decoded.as_bytes();
    let trimmed = if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        &decoded[1..]
    } else {
        &decoded[..]
    };
    Some(PathBuf::from(trimmed))
}

/// Convert a local path to a `file://` URI, percent-encoding everything outside the
/// unreserved set and `/`. This matches how editors encode paths, such as `d%3A`.
fn path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !raw.starts_with('/') {
        out.push('/');
    }
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Decode `%XX` escapes in a URI component. Invalid escapes are kept literally.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// LSP `SymbolKind` code for an indexed symbol.
fn lsp_symbol_kind(kind: SymKind) -> u8 {
    match kind {
        SymKind::Func => 12,      // Function
        SymKind::Invariant => 11, // Interface
        SymKind::Struct => 23,    // Struct
        SymKind::Enum => 10,      // Enum
        SymKind::Param => 13,     // Variable
    }
}

fn verify_summary(text: &str) -> Value {
    match analyze(text) {
        Err(e) => json!({ "ok": false, "error": e }),
        Ok(reports) => {
            let funcs: Vec<Value> = reports
                .iter()
                .map(|r| {
                    json!({
                        "module": r.module,
                        "func": r.name,
                        "target": r.target,
                        "ejected": r.ejected,
                        "verified": r.verified,
                        "failures": r.failures,
                    })
                })
                .collect();
            let all = reports.iter().all(|r| r.verified || r.ejected);
            json!({ "ok": all, "functions": funcs })
        }
    }
}

fn eject_preview(text: &str, func: Option<&str>) -> Result<String, String> {
    use tpt_telos_parser::ast::{Arg, Attribute, Item};

    let mut modules = tpt_telos_parser::parse(text)?;
    let agent = tpt_telos_agent::StaticAgent::new();
    let mut outcomes = Vec::new();
    for m in &modules {
        outcomes.extend(tpt_telos_agent::transpile_module(m, &agent)?);
    }

    let mut matched = false;
    for m in &mut modules {
        let lang = tpt_telos_router::route(&m.attributes)
            .target
            .as_str()
            .to_string();
        for item in &mut m.items {
            if let Item::Func(f) = item {
                let selected = func.map(|n| n == f.name).unwrap_or(true);
                if selected && !f.is_ejected() {
                    f.attributes.push(Attribute {
                        name: "eject".to_string(),
                        args: vec![Arg::Flag(lang.clone())],
                    });
                }
                if selected {
                    matched = true;
                }
            }
        }
    }
    if !matched {
        return Err(format!(
            "no matching function to eject{}",
            func.map(|n| format!(" (`{n}`)")).unwrap_or_default()
        ));
    }

    let project = tpt_telos_codegen::generate_project(&modules, &outcomes)?;
    let mut preview = String::new();
    for f in &project.files {
        if f.path.ends_with(".rs") || f.path.ends_with(".go") {
            preview.push_str(&format!("// ===== {} =====\n", f.path));
            preview.push_str(&f.contents);
            preview.push('\n');
        }
    }
    Ok(preview)
}

fn response(id: Option<Value>, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result })
}

fn error_response(id: Option<Value>, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "error": { "code": code, "message": message } })
}

fn publish_diagnostics(uri: &str, diags: &[Diagnostic]) -> Value {
    let items: Vec<Value> = diags
        .iter()
        .map(|d| {
            json!({
                "range": {
                    "start": { "line": d.line, "character": d.character },
                    "end": { "line": d.end_line, "character": d.end_character }
                },
                "severity": d.severity,
                "source": "telos",
                "message": d.message,
            })
        })
        .collect();
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": { "uri": uri, "diagnostics": items }
    })
}

fn location_to_json(loc: Location) -> Value {
    json!({
        "uri": loc.uri,
        "range": {
            "start": { "line": loc.line, "character": loc.character },
            "end": { "line": loc.end_line, "character": loc.end_character }
        }
    })
}

// ------------------------------------------------------------- stdio loop

/// Run the language server over stdio until the client sends `exit`.
///
/// # Examples
///
/// `run_stdio` is designed to be the entry point of a long-running LSP server
/// process. In production it is called from `main`:
///
/// ```no_run
/// tpt_telos_lsp::run_stdio().unwrap();
/// ```
///
/// For programmatic use without a full stdio loop, drive [`Server`] directly:
///
/// ```
/// use tpt_telos_lsp::Server;
/// use serde_json::json;
///
/// let mut server = Server::new();
/// let _ = server.handle(&json!({
///     "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}
/// }));
/// ```
pub fn run_stdio() -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let stdout = std::io::stdout();
    let mut writer = stdout.lock();
    let mut server = Server::new();

    while let Some(msg) = read_message(&mut reader)? {
        for out in server.handle(&msg) {
            write_message(&mut writer, &out)?;
        }
        if server.should_exit() {
            break;
        }
    }
    Ok(())
}

/// Read one `Content-Length`-framed JSON-RPC message from `reader`.
fn read_message<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut header = String::new();
        let n = reader.read_line(&mut header)?;
        if n == 0 {
            return Ok(None); // EOF
        }
        let trimmed = header.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break; // end of headers
        }
        if let Some(rest) = trimmed
            .strip_prefix("Content-Length:")
            .or_else(|| trimmed.strip_prefix("content-length:"))
        {
            content_length = rest.trim().parse::<usize>().ok();
        }
    }

    let len = match content_length {
        Some(l) => l,
        None => return Ok(None),
    };

    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    match serde_json::from_slice::<Value>(&buf) {
        Ok(v) => Ok(Some(v)),
        Err(_) => Ok(Some(Value::Null)),
    }
}

/// Write one `Content-Length`-framed JSON-RPC message to `writer`.
fn write_message<W: Write>(writer: &mut W, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_string(msg).unwrap_or_else(|_| "null".to_string());
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framing_round_trips() {
        let msg = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        let mut buf = Vec::new();
        write_message(&mut buf, &msg).unwrap();

        let framed = String::from_utf8(buf.clone()).unwrap();
        assert!(framed.starts_with("Content-Length: "));
        assert!(framed.contains("\r\n\r\n"));

        let mut reader = Cursor::new(buf);
        let back = read_message(&mut reader).unwrap().unwrap();
        assert_eq!(back, msg);
        // Second read hits EOF.
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn handle_code_action_suggests_requires_fix() {
        let mut s = Server::new();
        let src = r#"
            module Bank {
                invariant Wallet { balance >= 0 }
                func withdraw(w: Wallet, amount: Int)
                    ensures w.balance == old(w.balance) - amount
                { mutate state { w.balance -= amount } }
            }
        "#;
        s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "u", "text": src } }
        }));
        let out = s.handle(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction",
            "params": { "textDocument": { "uri": "u" } }
        }));
        let actions = out[0]["result"].as_array().unwrap();
        assert!(!actions.is_empty());
        assert_eq!(actions[0]["kind"], json!("quickfix"));
        assert!(actions[0]["edit"]["changes"]["u"][0]["newText"]
            .as_str()
            .unwrap()
            .contains("requires"));
    }

    #[test]
    fn handle_did_change_updates_document() {
        let mut s = Server::new();
        s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "u", "text": "module M {}" } }
        }));
        let out = s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": "u" },
                "contentChanges": [ { "text": "module M { invariant W { balance >= 0 } }" } ]
            }
        }));
        assert_eq!(out[0]["method"], json!("textDocument/publishDiagnostics"));
    }

    #[test]
    fn handle_definition_resolves_to_func() {
        let mut s = Server::new();
        let src = "module M {\n    func f() ;\n    func g() { f() }\n}";
        s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "u", "text": src } }
        }));
        // Cursor on the call `f()` (line 2, column 15).
        let out = s.handle(&json!({
            "jsonrpc": "2.0", "id": 9, "method": "textDocument/definition",
            "params": { "textDocument": { "uri": "u" }, "position": { "line": 2, "character": 15 } }
        }));
        let loc = &out[0]["result"];
        assert_eq!(loc["uri"], json!("u"));
        // Definition is on line 1 (0-based) where `func f` is declared.
        assert_eq!(loc["range"]["start"]["line"], json!(1));
    }

    #[test]
    fn handle_references_finds_call_site() {
        let mut s = Server::new();
        let src = "module M {\n    func f() ;\n    func g() { f() }\n}";
        s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "u", "text": src } }
        }));
        let out = s.handle(&json!({
            "jsonrpc": "2.0", "id": 10, "method": "textDocument/references",
            "params": { "textDocument": { "uri": "u" }, "position": { "line": 1, "character": 9 } }
        }));
        let locs = out[0]["result"].as_array().unwrap();
        // definition + the call site.
        assert_eq!(locs.len(), 2);
        assert!(locs.iter().any(|l| l["range"]["start"]["line"] == json!(2)));
    }

    #[test]
    fn handle_completion_lists_symbols() {
        let mut s = Server::new();
        let src = "module M {\n    func f() ;\n    func g() { f() }\n}";
        s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "u", "text": src } }
        }));
        let out = s.handle(&json!({
            "jsonrpc": "2.0", "id": 11, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": "u" } }
        }));
        let items = out[0]["result"].as_array().unwrap();
        let labels: Vec<&str> = items.iter().map(|i| i["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"f"));
        assert!(labels.contains(&"g"));
    }

    #[test]
    fn handle_inlay_hints_shows_routing_target() {
        let mut s = Server::new();
        let src = "module M {\n    func f() ;\n}";
        s.handle(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": "u", "text": src } }
        }));
        let out = s.handle(&json!({
            "jsonrpc": "2.0", "id": 12, "method": "textDocument/inlayHint",
            "params": { "textDocument": { "uri": "u" }, "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 2, "character": 0 } } }
        }));
        let hints = out[0]["result"].as_array().unwrap();
        assert!(!hints.is_empty());
        // Module line gets a routing-target hint.
        assert!(hints
            .iter()
            .any(|h| h["label"].as_str().unwrap().contains("→")));
    }
}
