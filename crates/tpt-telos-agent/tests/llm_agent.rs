//! Tests for the LLM agent's HTTP layer, run against a local mock server.
//!
//! Only compiled with `--features llm`. Each test starts its own TCP server on
//! an ephemeral port that answers with canned responses and records the raw
//! requests it receives, so the wire format, auth headers and prompt content
//! are checked without any network access or API key.

#![cfg(feature = "llm")]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::thread;

use tpt_telos_agent::llm_agent::LlmAgent;
use tpt_telos_agent::{CodeAgent, FuncSpec};
use tpt_telos_parser::ast::Item;

/// Start a mock server that answers each incoming request with the next
/// `(status, body)` pair. Returns the base URL and a channel of raw requests.
fn mock_server(responses: Vec<(u16, String)>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = channel();
    thread::spawn(move || {
        for (status, body) in responses {
            let (stream, _) = match listener.accept() {
                Ok(s) => s,
                Err(_) => return,
            };
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
                let end = line == "\r\n" || line == "\n";
                head.push_str(&line);
                if end {
                    break;
                }
            }
            let mut req_body = vec![0u8; content_length];
            let _ = reader.read_exact(&mut req_body);
            let _ = tx.send(format!("{head}{}", String::from_utf8_lossy(&req_body)));

            let mut stream = reader.into_inner();
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.flush();
        }
    });
    (format!("http://{addr}/v1/chat/completions"), rx)
}

fn spec() -> FuncSpec {
    let src = "module M { func bump(a: Account, amount: Int)\n\
               requires amount >= 0\n\
               ensures a.balance == old(a.balance) + amount\n{ } }";
    let modules = tpt_telos_parser::parse(src).expect("fixture parses");
    let module = &modules[0];
    let func = module
        .items
        .iter()
        .find_map(|i| match i {
            Item::Func(f) => Some(f.clone()),
            _ => None,
        })
        .expect("fixture has a func");
    FuncSpec::new(module.attributes.clone(), func)
}

fn openai_body(content: &str) -> String {
    serde_json::json!({
        "choices": [{ "message": { "content": content } }]
    })
    .to_string()
}

const GOOD_BODY: &str = "```telos\nmutate state {\n    a.balance += amount;\n}\n```";

#[test]
fn openai_generate_sends_bearer_auth_and_parses_the_reply() {
    let (url, requests) = mock_server(vec![(200, openai_body(GOOD_BODY))]);
    let agent = LlmAgent::openai_compatible(&url, "test-key", "test-model");

    let candidate = agent.generate(&spec()).expect("generate succeeds");
    assert_eq!(candidate.stmts.len(), 1, "one mutate block expected");

    let raw = requests.recv().unwrap().to_ascii_lowercase();
    assert!(
        raw.starts_with("post /v1/chat/completions"),
        "wrong path:\n{raw}"
    );
    assert!(
        raw.contains("authorization: bearer test-key"),
        "missing auth:\n{raw}"
    );
    assert!(
        raw.contains("\"model\":\"test-model\""),
        "missing model:\n{raw}"
    );
    assert!(
        raw.contains("bump"),
        "prompt should name the function:\n{raw}"
    );
}

#[test]
fn anthropic_generate_uses_x_api_key_and_content_block() {
    let body = serde_json::json!({
        "content": [{ "type": "text", "text": "mutate state { a.balance += amount; }" }]
    })
    .to_string();
    let (url, requests) = mock_server(vec![(200, body)]);
    let agent = LlmAgent::anthropic(&url, "ant-key", "claude-test", 512);

    let candidate = agent.generate(&spec()).expect("generate succeeds");
    assert_eq!(candidate.stmts.len(), 1);

    let raw = requests.recv().unwrap().to_ascii_lowercase();
    assert!(
        raw.contains("x-api-key: ant-key"),
        "missing x-api-key:\n{raw}"
    );
    assert!(
        raw.contains("anthropic-version: 2023-06-01"),
        "missing version:\n{raw}"
    );
    assert!(
        raw.contains("\"max_tokens\":512"),
        "max_tokens not sent:\n{raw}"
    );
}

#[test]
fn rewrite_includes_the_counterexample_in_the_prompt() {
    let (url, requests) = mock_server(vec![
        (200, openai_body(GOOD_BODY)),
        (200, openai_body(GOOD_BODY)),
    ]);
    let agent = LlmAgent::openai_compatible(&url, "k", "m");
    let spec = spec();
    let prev = agent.generate(&spec).expect("first attempt");
    let _ = requests.recv();

    let mut ce: HashMap<String, i64> = HashMap::new();
    ce.insert("amount".to_string(), 3);
    ce.insert("a.balance".to_string(), -7);
    agent.rewrite(&spec, &prev, &ce).expect("rewrite succeeds");

    let raw = requests.recv().unwrap();
    assert!(
        raw.contains("counter-example"),
        "prompt lacks counterexample section:\n{raw}"
    );
    assert!(
        raw.contains("amount = 3"),
        "counterexample value missing:\n{raw}"
    );
}

#[test]
fn http_error_status_is_reported() {
    let (url, _requests) = mock_server(vec![(500, "{}".to_string())]);
    let agent = LlmAgent::openai_compatible(&url, "k", "m");
    let err = agent.generate(&spec()).err().expect("expected an error");
    assert!(
        err.contains("LLM request failed"),
        "unexpected error: {err}"
    );
}

#[test]
fn non_json_reply_is_reported() {
    let (url, _requests) = mock_server(vec![(200, "not json at all".to_string())]);
    let agent = LlmAgent::openai_compatible(&url, "k", "m");
    let err = agent.generate(&spec()).err().expect("expected an error");
    assert!(err.contains("not JSON"), "unexpected error: {err}");
}

#[test]
fn missing_openai_content_is_reported() {
    let (url, _requests) = mock_server(vec![(200, "{\"choices\": []}".to_string())]);
    let agent = LlmAgent::openai_compatible(&url, "k", "m");
    let err = agent.generate(&spec()).err().expect("expected an error");
    assert!(
        err.contains("choices[0].message.content"),
        "unexpected error: {err}"
    );
}

#[test]
fn missing_anthropic_content_is_reported() {
    let (url, _requests) = mock_server(vec![(200, "{\"content\": []}".to_string())]);
    let agent = LlmAgent::anthropic(&url, "k", "m", 64);
    let err = agent.generate(&spec()).err().expect("expected an error");
    assert!(err.contains("content[0].text"), "unexpected error: {err}");
}

#[test]
fn unparseable_model_output_is_rejected() {
    let (url, _requests) = mock_server(vec![(200, openai_body("mutate state {"))]);
    let agent = LlmAgent::openai_compatible(&url, "k", "m");
    assert!(agent.generate(&spec()).is_err());
}
