// SPDX-License-Identifier: MIT OR Apache-2.0
//! A stand-in for the Claude API on this machine: it streams the replies a
//! test scripts and keeps the requests it got. Nothing leaves the machine
//! and nothing is paid for.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use protostar_app::assistant::Service;
use protostar_app::claude::{Keys, Secret};
use serde_json::{Value as Json, json};

/// A request as the stand-in got it.
#[derive(Clone, Debug)]
pub struct Got {
    pub headers: Vec<String>,
    pub body: Json,
}

/// A reply to stream, or an error to answer with.
pub enum Reply {
    /// Content blocks and the stop reason.
    Say(Vec<Json>, &'static str),
    Status(u16, &'static str),
    /// Starts a reply and then says no more.
    Hang(&'static str),
}

pub fn text(t: &str) -> Json {
    json!({"type": "text", "text": t})
}

pub fn call(id: &str, name: &str, input: Json) -> Json {
    json!({"type": "tool_use", "id": id, "name": name, "input": input})
}

pub fn ask(blocks: Vec<Json>) -> Reply {
    Reply::Say(blocks, "tool_use")
}

pub fn end(t: &str) -> Reply {
    Reply::Say(vec![text(t)], "end_turn")
}

/// The results of the tools the last reply asked for, as their envelopes.
pub fn results(body: &Json) -> Vec<Json> {
    let last = body["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap();
    let results = last["content"].as_array().unwrap().iter().filter(|c| c["type"] == "tool_result");
    results
        .map(|r| {
            let t = r["content"][0]["text"].as_str().or(r["content"].as_str()).unwrap();
            serde_json::from_str(t).unwrap_or_else(|_| json!(t))
        })
        .collect()
}

pub struct Claude {
    pub base: String,
    got: Arc<Mutex<Vec<Got>>>,
}

impl Claude {
    /// Answers call after call with `script`, given which call it is, from
    /// 1, and its body.
    pub fn start(script: impl FnMut(usize, &Json) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let got = Arc::new(Mutex::new(Vec::new()));
        let keep = Arc::clone(&got);
        let mut script = script;
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some(g) = read(&stream) else { continue };
                let n = {
                    let mut k = keep.lock().unwrap();
                    k.push(g.clone());
                    k.len()
                };
                let reply = script(n, &g.body);
                // A test that stops a call closes the line under this.
                let _ = write(&mut stream, reply);
            }
        });
        Self { base, got }
    }

    pub fn service(&self) -> Service {
        Service { base: self.base.clone(), keys: Keys::Given(Secret::new("test-key")) }
    }

    pub fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }
}

fn read(stream: &TcpStream) -> Option<Got> {
    let mut r = BufReader::new(stream);
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line.trim().is_empty() {
            break;
        }
        headers.push(line.trim().to_ascii_lowercase());
    }
    let long = headers.iter().find_map(|h| h.strip_prefix("content-length:"))?.trim().parse().ok()?;
    let mut body = vec![0; long];
    r.read_exact(&mut body).ok()?;
    Some(Got { headers, body: serde_json::from_slice(&body).ok()? })
}

fn write(s: &mut TcpStream, reply: Reply) -> std::io::Result<()> {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    let send = |s: &mut TcpStream, e: Json| -> std::io::Result<()> {
        write!(s, "event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())?;
        s.flush()
    };
    let start = json!({"type": "message_start", "message": {"usage": {
        "input_tokens": 20, "cache_creation_input_tokens": 3000, "cache_read_input_tokens": 12000, "output_tokens": 1}}});
    match reply {
        Reply::Status(code, message) => {
            let body = json!({"type": "error", "error": {"type": "x", "message": message}}).to_string();
            write!(s, "HTTP/1.1 {code} No\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
        }
        Reply::Hang(t) => {
            s.write_all(head.as_bytes())?;
            send(s, start)?;
            send(s, json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}))?;
            send(s, json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}}))?;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(50));
                send(s, json!({"type": "ping"}))?;
            }
        }
        Reply::Say(blocks, stop) => {
            s.write_all(head.as_bytes())?;
            send(s, start)?;
            for (i, b) in blocks.iter().enumerate() {
                let (shell, deltas) = match b["type"].as_str().unwrap() {
                    "tool_use" => {
                        let input = b["input"].as_str().map_or_else(|| b["input"].to_string(), str::to_owned);
                        let (x, y) = input.split_at(input.len() / 2);
                        let d = |p: &str| json!({"type": "input_json_delta", "partial_json": p});
                        let mut shell = b.clone();
                        shell["input"] = json!({});
                        (shell, vec![d(x), d(y)])
                    }
                    "thinking" => (
                        json!({"type": "thinking", "thinking": "", "signature": ""}),
                        vec![
                            json!({"type": "thinking_delta", "thinking": b["thinking"]}),
                            json!({"type": "signature_delta", "signature": b["signature"]}),
                        ],
                    ),
                    _ => (json!({"type": "text", "text": ""}), vec![json!({"type": "text_delta", "text": b["text"]})]),
                };
                send(s, json!({"type": "content_block_start", "index": i, "content_block": shell}))?;
                for d in deltas {
                    send(s, json!({"type": "content_block_delta", "index": i, "delta": d}))?;
                }
                send(s, json!({"type": "content_block_stop", "index": i}))?;
            }
            send(s, json!({"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 150}}))?;
            send(s, json!({"type": "message_stop"}))
        }
    }
}
