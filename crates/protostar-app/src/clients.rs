// SPDX-License-Identifier: MIT OR Apache-2.0
//! The app's other clients (ADR 0048): agents that reach the open comp
//! through the control channel, and the app's own assistant, which asks the
//! same way. Their requests are answered on the interface's thread, between
//! frames, except the queries that render, which read a copy of the comp on
//! a thread of their own. A request that writes a file waits for the
//! artist's word, asked once for each connection.

use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use egui::RichText;
use protostar_commands::{Kind, Request, entry, error_json};
use protostar_graph::{ErrorCode, ModelError};
use protostar_mcp::control::{Listener, PYTHON, admit_named};
use protostar_mcp::{Connection, Host};
use serde_json::{Value as Json, json};

use crate::app::{App, sender_name};
use crate::theme::token;

/// The app's own assistant, as a connection.
pub const ASSISTANT: u64 = 0;

/// What a connection's thread sends the app.
#[derive(Debug)]
enum Incoming {
    Request { from: u64, request: Json, sender: String, reply: Sender<Json> },
    Document { reply: Sender<Json> },
    Gone(u64),
}

/// A request waiting for the artist's word.
#[derive(Debug)]
struct Held {
    from: u64,
    request: Json,
    sender: String,
    reply: Sender<Json>,
}

/// A query being answered on its own thread.
#[derive(Debug)]
struct Running {
    from: u64,
    request: Json,
    done: Receiver<Json>,
    reply: Sender<Json>,
}

#[derive(Debug)]
pub struct Clients {
    inbox: Receiver<Incoming>,
    /// Kept so the inbox never closes.
    outbox: Sender<Incoming>,
    listener: Option<Listener>,
    closing: Arc<AtomicBool>,
    /// The artist's answer about files, by connection.
    files: BTreeMap<u64, bool>,
    held: VecDeque<Held>,
    running: Vec<Running>,
}

impl Default for Clients {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            inbox,
            outbox,
            listener: None,
            closing: Arc::default(),
            files: BTreeMap::new(),
            held: VecDeque::new(),
            running: Vec::new(),
        }
    }
}

impl Drop for Clients {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        if let Some(l) = &self.listener {
            // Wakes the thread that accepts, so it ends.
            let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, l.address().port));
        }
    }
}

/// The app, as a connection's thread sees it: every request goes to the
/// interface's thread and waits for its answer.
struct Remote {
    from: u64,
    app: Sender<Incoming>,
    ctx: egui::Context,
}

impl Remote {
    fn ask(&self, make: impl FnOnce(Sender<Json>) -> Incoming) -> Option<Json> {
        let (reply, answer) = channel();
        self.app.send(make(reply)).ok()?;
        self.ctx.request_repaint();
        answer.recv().ok()
    }
}

impl Host for Remote {
    fn handle(&mut self, request: Json, sender: &str) -> Json {
        let (from, sender) = (self.from, sender.to_owned());
        self.ask(|reply| Incoming::Request { from, request, sender, reply }).unwrap_or_else(|| {
            refusal("ProtoStar has closed.", "Start it again, or connect again for a session without it.")
        })
    }

    fn document(&mut self) -> Json {
        self.ask(|reply| Incoming::Document { reply }).unwrap_or(Json::Null)
    }
}

fn refusal(message: &str, hint: &str) -> Json {
    error_json(&ModelError::new(ErrorCode::NotAllowed, message).hint(hint))
}

/// What only the artist does in the app: say which comp is open, and hold a
/// transaction, which the artist's own edits would fall into.
#[must_use]
pub fn artists_own(cmd: &str) -> bool {
    matches!(cmd, "session.open" | "session.new" | "lesson.resume" | "lesson.draft_open") || cmd.starts_with("txn.")
}

/// Whether answering means rendering.
fn renders(cmd: &str) -> bool {
    matches!(cmd, "checks.run" | "lesson.check" | "lesson.validate" | "lesson.picture") || cmd.starts_with("frame.")
}

impl Clients {
    /// Listens for agents on this machine, saying where in the control file
    /// at `path`.
    ///
    /// # Errors
    /// When it can't listen or write the file.
    pub fn listen(&mut self, path: &Path, ctx: &egui::Context) -> std::io::Result<()> {
        let listener = Listener::open(path)?;
        let (socket, address) = (listener.socket()?, listener.address().clone());
        let (app, ctx, closing) = (self.outbox.clone(), ctx.clone(), Arc::clone(&self.closing));
        std::thread::spawn(move || {
            for (n, stream) in (ASSISTANT + 1..).zip(socket.incoming()) {
                if closing.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let (address, mut host) = (address.clone(), Remote { from: n, app: app.clone(), ctx: ctx.clone() });
                std::thread::spawn(move || {
                    if let Some((lines, client)) = admit_named(stream, &address) {
                        let _ = if client == PYTHON { requests(lines, &mut host) } else { talk(lines, &mut host) };
                        let _ = host.app.send(Incoming::Gone(n));
                        host.ctx.request_repaint();
                    }
                });
            }
        });
        self.listener = Some(listener);
        Ok(())
    }

    /// Whether an agent can reach the app.
    #[must_use]
    pub fn listening(&self) -> bool {
        self.listener.is_some()
    }

    /// Drops what a connection was waiting for.
    pub fn forget(&mut self, from: u64) {
        self.held.retain(|h| h.from != from);
        self.running.retain(|r| r.from != from);
    }

    /// Takes back the artist's word about files.
    pub fn ask_again(&mut self, from: u64) {
        self.files.remove(&from);
    }

    /// Whether a connection's request waits for the artist's word.
    #[must_use]
    pub fn waits(&self, from: u64) -> bool {
        self.held.iter().any(|h| h.from == from)
    }
}

/// Passes a connection's lines to the protocol until it ends.
fn talk(mut lines: std::io::BufReader<TcpStream>, host: &mut Remote) -> std::io::Result<()> {
    let mut c = Connection::default();
    let mut line = String::new();
    while lines.read_line(&mut line)? > 0 {
        if !line.trim().is_empty()
            && let Some(reply) = c.line(host, &line)
        {
            writeln!(lines.get_mut(), "{reply}")?;
        }
        line.clear();
    }
    Ok(())
}

/// Answers a script's plain requests, one a line, with their envelopes
/// (ADR 0051).
fn requests(mut lines: std::io::BufReader<TcpStream>, host: &mut Remote) -> std::io::Result<()> {
    let mut line = String::new();
    while lines.read_line(&mut line)? > 0 {
        if !line.trim().is_empty() {
            let out = match serde_json::from_str::<Json>(&line) {
                Ok(request) => host.handle(request, PYTHON),
                Err(e) => error_json(&ModelError::new(ErrorCode::InvalidValue, format!("Not a JSON request: {e}."))),
            };
            writeln!(lines.get_mut(), "{out}")?;
        }
        line.clear();
    }
    Ok(())
}

/// A request that writes files, in words.
fn wants(request: &Json) -> String {
    let path = request["path"].as_str().map(|p| format!(" to {p}")).unwrap_or_default();
    match request["cmd"].as_str().unwrap_or_default() {
        "session.save" => "save the comp".into(),
        "session.save_as" => format!("save the comp{path}"),
        "session.save_version" => "save a new version of the comp".into(),
        "render.frame" => format!("render a frame{path}"),
        "render.range" => format!("render a range of frames{path}"),
        "recipe.save" => format!("save a recipe in {}", request["folder"].as_str().unwrap_or("a folder")),
        other => format!("run {other}"),
    }
}

impl App {
    /// Takes a request from the client `from`, to be answered on `reply`.
    pub(crate) fn serve(&mut self, from: u64, request: Json, sender: &str, reply: Sender<Json>, ctx: &egui::Context) {
        let cmd = request["cmd"].as_str().unwrap_or_default().to_owned();
        if artists_own(&cmd) {
            let _ = reply.send(refusal(
                &format!("{cmd} is the artist's to do in the app."),
                if sender == PYTHON {
                    "Work on the comp that is open. A change set, as comp.edit makes, is one undo step."
                } else {
                    "Work on the comp that is open. Your commands already wait together in your change set."
                },
            ));
            return;
        }
        let asked = serde_json::from_value::<Request>(bare(&request)).ok();
        // The learner's library isn't asked about: they change it in Learn.
        if let Some(Err(e)) = asked.as_ref().map(|r| self.artists().library_may(r, sender)) {
            let _ = reply.send(error_json(&e));
            return;
        }
        // While a lesson is made the artist's comp is aside: it can be read,
        // and waits for them.
        if self.studio.is_some() && entry(&cmd).is_none_or(|e| e.kind != Kind::Query) {
            let _ = reply.send(refusal(
                "The artist is making a lesson, so their comp waits.",
                "Reading it works now. Ask for changes again when they are back at it.",
            ));
            return;
        }
        let writes = asked.is_some_and(|r| r.writes_outside()) && !self.session.just_do_it;
        if writes && !self.clients.files.contains_key(&from) {
            self.clients.held.push_back(Held { from, request, sender: sender.to_owned(), reply });
            return;
        }
        // The session itself refuses an MCP client; a script's it would take.
        if writes && sender == PYTHON && self.clients.files.get(&from) == Some(&false) {
            let _ = reply.send(refusal(
                &format!("The artist refused to let the script {}.", wants(&request)),
                "The answer holds until the script disconnects.",
            ));
            return;
        }
        if renders(&cmd) {
            match self.artists().reader(request["changeset"].as_str()) {
                Ok(reader) => {
                    let (tx, done) = channel();
                    let (r, ctx) = (request.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(reader.handle(r));
                        ctx.request_repaint();
                    });
                    self.clients.running.push(Running { from, request, done, reply });
                }
                Err(e) => drop(reply.send(error_json(&e))),
            }
            return;
        }
        if let Some(s) = &mut self.studio {
            let _ = reply.send(s.desk.session.handle(request, sender));
            return;
        }
        self.session.allow_writes = Some(self.clients.files.get(&from) == Some(&true));
        let out = self.receive(request, sender);
        self.session.allow_writes = None;
        let _ = reply.send(out);
    }

    /// Answers what the clients have asked since the last frame.
    pub(crate) fn serve_clients(&mut self, ctx: &egui::Context) {
        while let Ok(i) = self.clients.inbox.try_recv() {
            match i {
                Incoming::Request { from, request, sender, reply } => self.serve(from, request, &sender, reply, ctx),
                Incoming::Document { reply } => drop(reply.send(self.artists().comp().document())),
                Incoming::Gone(from) => {
                    self.clients.forget(from);
                    self.clients.ask_again(from);
                }
            }
        }
        let mut done = Vec::new();
        self.clients.running.retain(|r| match r.done.try_recv() {
            Ok(out) => {
                done.push((r.request.clone(), out, r.reply.clone()));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => {
                let e = ModelError::new(ErrorCode::RenderError, "The render failed without a reason.");
                done.push((r.request.clone(), error_json(&e), r.reply.clone()));
                false
            }
        });
        for (request, out, reply) in done {
            if request["cmd"] == json!("checks.run") && out["ok"] == json!(true) && self.studio.is_none() {
                self.remember_checks(&request, &out);
            }
            let _ = reply.send(out);
        }
    }

    /// The strip under the header: a client wants to write a file.
    pub(crate) fn files_question(&mut self, ui: &mut egui::Ui) {
        let Some(h) = self.clients.held.front() else { return };
        let (from, who, what) = (h.from, sender_name(&h.sender), wants(&h.request));
        let mut answer = None;
        egui::Frame::new().fill(token::SURFACE_2).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{who} wants to {what}.")).color(token::STAGED));
                if ui.button("Let it write files").on_hover_text("Until it disconnects").clicked() {
                    answer = Some(true);
                }
                if ui.button("Refuse").clicked() {
                    answer = Some(false);
                }
                ui.label(RichText::new("The answer holds until it disconnects.").color(token::MUTED));
            });
        });
        let Some(yes) = answer else { return };
        self.clients.files.insert(from, yes);
        let (now, later) = std::mem::take(&mut self.clients.held).into_iter().partition(|h| h.from == from);
        self.clients.held = later;
        for h in now {
            let Held { request, sender, reply, .. } = h;
            self.serve(from, request, &sender, reply, &ui.ctx().clone());
        }
    }

    /// Whether a client's request is waiting for the artist's word.
    pub(crate) fn files_asked(&self) -> bool {
        !self.clients.held.is_empty()
    }
}

/// A request without what only the session reads.
fn bare(request: &Json) -> Json {
    let mut r = request.clone();
    if let Some(o) = r.as_object_mut() {
        o.remove("changeset");
        o.remove("base_rev");
    }
    r
}

/// Whether a request changes the comp or a change set.
#[must_use]
pub fn is_command(cmd: &str) -> bool {
    entry(cmd).is_some_and(|e| e.kind == Kind::Command)
}
