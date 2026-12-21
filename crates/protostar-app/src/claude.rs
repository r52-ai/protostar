// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Claude API (ADR 0048): one streamed Messages call at a time, on its
//! own thread, with what it costs worked out before it is sent. Nothing
//! here sends by itself, and nothing is sent to count tokens: an estimate
//! comes from the text's length and what the last reply reported.

use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value as Json, json};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const API: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
/// Notes on what the model is doing between tool calls.
const UPDATES: &str = "thinking-display-updates-2026-08-18";
/// The longest reply asked for, thinking included.
pub const MAX_TOKENS: u64 = 16_000;
/// A reply shorter than this isn't worth asking for.
pub const FEWEST_TOKENS: u64 = 2_000;
/// What a reply usually comes to, for an estimate.
const USUAL_TOKENS: u64 = 1_200;
/// How long the API keeps a conversation's start at the lower price.
const CACHE: Duration = Duration::from_secs(290);
/// Silence on the line for this long ends the call.
const QUIET: Duration = Duration::from_secs(180);

/// A model the artist can pick, with its prices in dollars for a million
/// tokens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    input: f64,
    output: f64,
    cached: f64,
    /// Input and output prices for prompts past a length.
    long: Option<(u64, f64, f64)>,
    /// Takes [`UPDATES`].
    updates: bool,
}

/// The first is the one used until the artist picks another. Prices as of
/// December 2026.
pub const MODELS: [Model; 4] = [
    Model {
        id: "claude-opus-5-5",
        label: "Claude Opus 5.5",
        about: "The best fit for most shots",
        input: 4.0,
        output: 20.0,
        cached: 0.2,
        long: None,
        updates: true,
    },
    Model {
        id: "claude-sonnet-5-5",
        label: "Claude Sonnet 5.5",
        about: "Half the price, and quicker",
        input: 2.0,
        output: 10.0,
        cached: 0.1,
        long: None,
        updates: true,
    },
    Model {
        id: "claude-haiku-5-5",
        label: "Claude Haiku 5.5",
        about: "The cheapest, for small changes",
        input: 0.1,
        output: 0.5,
        cached: 0.01,
        long: Some((100_000, 0.5, 2.5)),
        updates: false,
    },
    Model {
        id: "claude-fable-5-2",
        label: "Claude Fable 5.2",
        about: "The most capable, at twice the price",
        input: 8.0,
        output: 40.0,
        cached: 0.2,
        long: None,
        updates: true,
    },
];

/// The model of this id, or the first.
#[must_use]
pub fn model(id: &str) -> &'static Model {
    MODELS.iter().find(|m| m.id == id).unwrap_or(&MODELS[0])
}

/// Tokens a call read and wrote, as the API reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    pub output: u64,
}

impl Usage {
    fn add(&mut self, v: &Json) {
        for (to, key) in [
            (&mut self.input, "input_tokens"),
            (&mut self.cache_write, "cache_creation_input_tokens"),
            (&mut self.cache_read, "cache_read_input_tokens"),
            (&mut self.output, "output_tokens"),
        ] {
            // Counts are running totals, so the latest stands.
            if let Some(n) = v[key].as_u64() {
                *to = n;
            }
        }
    }

    /// The length of the prompt.
    #[must_use]
    pub fn prompt(&self) -> u64 {
        self.input + self.cache_write + self.cache_read
    }
}

impl Model {
    /// What tokens cost, in dollars. Writing to the cache costs a quarter
    /// more than plain input.
    #[must_use]
    pub fn cost(&self, u: &Usage) -> f64 {
        let (input, output, cached) = match self.long {
            Some((past, i, o)) if u.prompt() > past => (i, o, i / 10.0),
            _ => (self.input, self.output, self.cached),
        };
        let dollars = u.input as f64 * input
            + u.cache_write as f64 * input * 1.25
            + u.cache_read as f64 * cached
            + u.output as f64 * output;
        dollars / 1e6
    }
}

/// What a call will likely cost and the most it can, in dollars.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub likely: f64,
    pub most: f64,
}

/// Money, to the cent, or finer when it is less than one.
#[must_use]
pub fn dollars(x: f64) -> String {
    if x <= 0.0 {
        "$0.00".into()
    } else if x < 0.0005 {
        "under $0.001".into()
    } else if x < 0.01 {
        format!("${x:.3}")
    } else {
        format!("${x:.2}")
    }
}

/// How much of `v` the model reads: bytes of text, and tokens of images.
#[must_use]
fn weigh(v: &Json) -> (u64, u64) {
    match v {
        Json::String(s) => (s.len() as u64 + 2, 0),
        Json::Array(a) => a.iter().map(weigh).fold((2, 0), |t, w| (t.0 + w.0 + 1, t.1 + w.1)),
        Json::Object(o) if v["type"] == json!("base64") => (0, image_tokens(o.get("data").and_then(Json::as_str))),
        Json::Object(o) => o.iter().fold((2, 0), |t, (k, w)| (t.0 + k.len() as u64 + 4 + weigh(w).0, t.1 + weigh(w).1)),
        _ => (5, 0),
    }
}

/// A PNG's tokens, from its size: one for each 750 pixels.
fn image_tokens(data: Option<&str>) -> u64 {
    let head = data.and_then(|d| BASE64_STANDARD.decode(d.get(..32)?).ok());
    let side = |at: usize| head.as_ref().and_then(|h| Some(u32::from_be_bytes(h.get(at..at + 4)?.try_into().ok()?)));
    match (side(16), side(20)) {
        (Some(w), Some(h)) => (u64::from(w) * u64::from(h)).div_ceil(750),
        _ => 1_600,
    }
}

/// How much of a conversation the API has already read and reported.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    model: &'static str,
    /// Tokens, the last reply's included.
    tokens: u64,
    messages: usize,
    at: Instant,
}

/// One request: the conversation and what it may use.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub model: &'static Model,
    pub system: Arc<str>,
    pub tools: Arc<Vec<Json>>,
    pub messages: Vec<Json>,
    pub max_tokens: u64,
}

impl Ask {
    /// The request's body. The system prompt and tools are the same for a
    /// whole conversation and messages are only added, so the API reads the
    /// start from its cache, and earlier thinking stays valid.
    #[must_use]
    pub fn body(&self) -> Json {
        let mut thinking = json!({"type": "adaptive"});
        if self.model.updates {
            thinking["display"] = json!("updates");
        }
        json!({
            "model": self.model.id,
            "max_tokens": self.max_tokens,
            "stream": true,
            "thinking": thinking,
            "output_config": {"effort": "medium"},
            "cache_control": {"type": "ephemeral"},
            "system": [{"type": "text", "text": &*self.system, "cache_control": {"type": "ephemeral"}}],
            "tools": &*self.tools,
            "messages": self.messages,
        })
    }

    /// What this will cost, given what the last call reported. The most it
    /// can cost has every new token of the prompt at the price of writing
    /// it to the cache, a token for each two bytes, and the longest reply.
    #[must_use]
    pub fn cost(&self, known: Option<&Known>) -> Cost {
        let known = known.filter(|k| k.messages <= self.messages.len());
        let (read, from) = known.map_or((0, 0), |k| (k.tokens, k.messages));
        let mut new = self.messages[from..].iter().map(weigh).fold((0, 0), |t, w| (t.0 + w.0, t.1 + w.1));
        if known.is_none() {
            let start = self.tools.iter().map(weigh).fold(0, |t, w| t + w.0);
            new.0 += start + self.system.len() as u64;
        }
        let warm = known.is_some_and(|k| k.model == self.model.id && k.at.elapsed() < CACHE);
        let usage = |fresh: u64, output: u64, warm: bool| Usage {
            input: 0,
            cache_write: fresh + if warm { 0 } else { read },
            cache_read: if warm { read } else { 0 },
            output,
        };
        Cost {
            likely: self.model.cost(&usage(new.0 * 2 / 7 + new.1, USUAL_TOKENS.min(self.max_tokens), warm)),
            most: self.model.cost(&usage(new.0 / 2 + new.1 * 3 / 2, self.max_tokens, false)),
        }
    }

    /// The same, with the reply cut so it can't cost more than `left`;
    /// `None` when that would leave too short a reply.
    #[must_use]
    pub fn within(mut self, left: f64, known: Option<&Known>) -> Option<Self> {
        self.max_tokens = 0;
        let prompt = self.cost(known).most;
        let long = self.model.long.map_or(self.model.output, |(_, _, o)| o);
        let tokens = ((left - prompt) * 1e6 / long).floor();
        if tokens < FEWEST_TOKENS as f64 {
            return None;
        }
        self.max_tokens = (tokens as u64).min(MAX_TOKENS);
        Some(self)
    }
}

/// A whole reply.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// The content blocks, to send back as they came.
    pub content: Vec<Json>,
    /// The tool calls whose input didn't parse, by id, and what it was.
    pub invalid: Vec<(String, String)>,
    pub stop: String,
    /// Why the model declined, when it says.
    pub why: Option<String>,
    pub usage: Usage,
}

impl Reply {
    /// What the next estimate can count on.
    #[must_use]
    pub fn known(&self, ask: &Ask) -> Known {
        Known {
            model: ask.model.id,
            tokens: self.usage.prompt() + self.usage.output,
            messages: ask.messages.len() + 1,
            at: Instant::now(),
        }
    }
}

/// Why a call came to nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub text: String,
    pub hint: Option<String>,
    /// The key or sign-in was refused or missing.
    pub sign_in: bool,
}

impl Failure {
    fn new(text: impl Into<String>, hint: Option<&str>) -> Self {
        Self { text: text.into(), hint: hint.map(str::to_owned), sign_in: false }
    }
}

/// What arrives while a call runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// More of the reply's text. `true` starts a new passage.
    Text(String, bool),
    /// More of a note on what it is doing; `true` starts a new one.
    Note(String, bool),
    /// It has begun a call of this tool.
    Tool(String),
    /// Being tried again after a busy answer.
    Again(String),
    Done(Box<Reply>),
    Failed(Failure),
}

/// Text that is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret")
    }
}

impl Secret {
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self(text.trim().to_owned())
    }
}

/// Where the key for the API comes from.
#[derive(Clone, Debug, Default)]
pub enum Keys {
    /// None but this one, which a test gives.
    #[default]
    None,
    Given(Secret),
    /// This machine's: the key saved in the system's credential store,
    /// `ANTHROPIC_API_KEY`, or the sign-in of the `ant` command line.
    Machine,
}

/// How a call says who pays.
#[derive(Clone, Debug)]
enum Auth {
    Key(Secret),
    Token(Secret),
}

const SERVICE: &str = "ProtoStar";
const ACCOUNT: &str = "Claude API key";
/// Where [`save_key`] puts a key, as the settings say it.
pub const SAVED: &str = "the key saved on this machine";

impl Keys {
    /// Finds the key and says where it was. It may start a program, so it
    /// runs off the interface's thread.
    fn find(&self) -> Option<(Auth, &'static str)> {
        match self {
            Keys::None => None,
            Keys::Given(s) => Some((Auth::Key(s.clone()), "a given key")),
            Keys::Machine => {
                let saved = keyring::Entry::new(SERVICE, ACCOUNT).and_then(|e| e.get_password());
                if let Ok(k) = saved.as_deref()
                    && !k.trim().is_empty()
                {
                    return Some((Auth::Key(Secret::new(k)), SAVED));
                }
                if let Ok(k) = std::env::var("ANTHROPIC_API_KEY")
                    && !k.trim().is_empty()
                {
                    return Some((Auth::Key(Secret::new(&k)), "ANTHROPIC_API_KEY"));
                }
                ant_token().map(|t| (Auth::Token(t), "the ant sign-in"))
            }
        }
    }

    /// Looks for a key on its own thread: where one was found, if it was.
    #[must_use]
    pub fn look(&self, done: impl FnOnce() + Send + 'static) -> Receiver<Option<&'static str>> {
        let (tx, rx) = channel();
        let keys = self.clone();
        std::thread::spawn(move || {
            let _ = tx.send(keys.find().map(|(_, from)| from));
            done();
        });
        rx
    }
}

/// Saves a key in the system's credential store.
///
/// # Errors
/// When the store refuses it.
pub fn save_key(key: &Secret) -> Result<(), String> {
    keyring::Entry::new(SERVICE, ACCOUNT).and_then(|e| e.set_password(&key.0)).map_err(|e| e.to_string())
}

/// Takes the saved key out of the credential store.
///
/// # Errors
/// When the store refuses.
pub fn forget_key() -> Result<(), String> {
    match keyring::Entry::new(SERVICE, ACCOUNT).and_then(|e| e.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// A token of the `ant` command line's sign-in, if it is here and signed in.
fn ant_token() -> Option<Secret> {
    let mut c = std::process::Command::new("ant");
    c.args(["auth", "print-credentials", "--access-token"]).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashes up.
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().ok()?;
    let token = String::from_utf8(out.stdout).ok()?;
    (out.status.success() && !token.trim().is_empty()).then(|| Secret::new(&token))
}

/// A call in progress. Dropping it stops it.
#[derive(Debug)]
pub struct Call {
    events: Receiver<Event>,
    stop: Arc<AtomicBool>,
}

impl Call {
    /// Sends `ask` to `base`, waking the interface with `wake` as events
    /// arrive.
    #[must_use]
    pub fn start(base: &str, keys: &Keys, ask: &Ask, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (url, keys, body, updates) =
            (format!("{base}/v1/messages"), keys.clone(), ask.body().to_string(), ask.model.updates);
        let line = Line { tx, stop: Arc::clone(&stop), wake: Box::new(wake) };
        std::thread::spawn(move || {
            let last = match send(&url, &keys, &body, updates, &line) {
                Ok(reply) => Event::Done(Box::new(reply)),
                Err(f) => Event::Failed(f),
            };
            line.say(last);
        });
        Self { events, stop }
    }

    /// What has arrived since last asked.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The worker's way back.
struct Line {
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
    wake: Box<dyn Fn() + Send>,
}

impl Line {
    fn say(&self, e: Event) {
        let _ = self.tx.send(e);
        (self.wake)();
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<(), Failure> {
        if self.stopped() { Err(Failure::new("Stopped.", None)) } else { Ok(()) }
    }

    /// Waits, unless stopped.
    fn wait(&self, d: Duration) -> Result<(), Failure> {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.check()?;
            std::thread::sleep(Duration::from_millis(50));
        }
        self.check()
    }
}

fn send(url: &str, keys: &Keys, body: &str, updates: bool, line: &Line) -> Result<Reply, Failure> {
    let Some((auth, _)) = keys.find() else {
        return Err(Failure { sign_in: true, ..Failure::new("There is no Claude API key on this machine.", None) });
    };
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .user_agent("ProtoStar")
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(QUIET))
        .build()
        .into();
    // A busy or failing server is asked twice more. It charges only for a
    // reply it starts.
    let mut tries = 0;
    loop {
        line.check()?;
        let mut req = agent.post(url).header("content-type", "application/json").header("anthropic-version", VERSION);
        if updates {
            req = req.header("anthropic-beta", UPDATES);
        }
        req = match &auth {
            Auth::Key(k) => req.header("x-api-key", &k.0),
            Auth::Token(t) => req.header("authorization", format!("Bearer {}", t.0)),
        };
        let mut res = req.send(body).map_err(|e| {
            Failure::new(format!("Can't reach the Claude API: {e}."), Some("Nothing was charged. Check the network."))
        })?;
        let status = res.status().as_u16();
        if status == 200 {
            return listen(BufReader::new(res.body_mut().as_reader()), line);
        }
        let after = res.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let mut text = String::new();
        let _ = res.body_mut().as_reader().take(64 * 1024).read_to_string(&mut text);
        let e: Json = serde_json::from_str(&text).unwrap_or(Json::Null);
        let message = e["error"]["message"].as_str().unwrap_or("no reason given");
        if matches!(status, 429 | 500 | 502 | 503 | 504 | 529) && tries < 2 {
            let wait = after.unwrap_or(2 << tries);
            if wait <= 60 {
                tries += 1;
                line.say(Event::Again(format!("The Claude API is busy ({status}); trying again in {wait} s.")));
                line.wait(Duration::from_secs(wait))?;
                continue;
            }
        }
        return Err(refused(status, message));
    }
}

/// A refusal in the artist's terms.
fn refused(status: u16, message: &str) -> Failure {
    let (text, hint) = match status {
        401 => ("The Claude API doesn't take this key.".to_owned(), "Sign in again or save another key."),
        402 => (format!("The Claude API asks for payment: {message}"), "See the billing page of the Claude Console."),
        403 => (format!("This key may not do that: {message}"), "Try another model, or another key."),
        404 => (format!("The Claude API has no such model for this key: {message}"), "Pick another model."),
        413 => ("The chat is too long to send.".to_owned(), "Start a new chat."),
        429 => (format!("The key's rate limit is reached: {message}"), "Wait a little, then try again."),
        500.. => (format!("The Claude API is having trouble ({status}): {message}"), "Try again in a while."),
        _ => (format!("The Claude API refused the request: {message}"), "Start a new chat if it happens again."),
    };
    Failure { text, hint: Some(format!("{hint} Nothing was charged.")), sign_in: status == 401 }
}

/// Reads a reply as it streams.
fn listen(from: impl BufRead, line: &Line) -> Result<Reply, Failure> {
    let mut blocks: Vec<(Json, String)> = Vec::new();
    let mut reply =
        Reply { content: Vec::new(), invalid: Vec::new(), stop: String::new(), why: None, usage: Usage::default() };
    let cut = |why: String| Failure::new(why, Some("What had arrived may be charged. Try again."));
    for text in from.lines() {
        line.check()?;
        let text = text.map_err(|e| cut(format!("The Claude API's reply broke off: {e}.")))?;
        // `event:` lines say again what the data does.
        let Some(data) = text.strip_prefix("data:") else { continue };
        let Ok(e) = serde_json::from_str::<Json>(data.trim()) else { continue };
        let at = usize::try_from(e["index"].as_u64().unwrap_or(0)).unwrap_or(0);
        match e["type"].as_str().unwrap_or_default() {
            "message_start" => reply.usage.add(&e["message"]["usage"]),
            "content_block_start" => {
                let b = e["content_block"].clone();
                if b["type"] == json!("tool_use") {
                    line.say(Event::Tool(b["name"].as_str().unwrap_or_default().to_owned()));
                }
                blocks.resize(blocks.len().max(at + 1), (Json::Null, String::new()));
                blocks[at] = (b, String::new());
            }
            "content_block_delta" => {
                let Some((b, input)) = blocks.get_mut(at) else { continue };
                let d = &e["delta"];
                let mut add = |key: &str| -> Option<(String, bool)> {
                    let more = d[key].as_str().filter(|s| !s.is_empty())?;
                    let had = b[key].as_str().unwrap_or_default();
                    let first = had.is_empty();
                    b[key] = json!(format!("{had}{more}"));
                    Some((more.to_owned(), first))
                };
                match d["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        if let Some((t, first)) = add("text") {
                            line.say(Event::Text(t, first));
                        }
                    }
                    "thinking_delta" => {
                        if let Some((t, first)) = add("thinking") {
                            line.say(Event::Note(t, first));
                        }
                    }
                    "signature_delta" => drop(add("signature")),
                    "input_json_delta" => input.push_str(d["partial_json"].as_str().unwrap_or_default()),
                    _ => {}
                }
            }
            "message_delta" => {
                reply.usage.add(&e["usage"]);
                if let Some(s) = e["delta"]["stop_reason"].as_str() {
                    reply.stop = s.to_owned();
                }
                reply.why = e["delta"]["stop_details"]["explanation"].as_str().map(str::to_owned);
            }
            "message_stop" => {
                for (mut b, input) in blocks {
                    if b["type"] == json!("tool_use") {
                        let text = if input.trim().is_empty() { "{}" } else { input.as_str() };
                        match serde_json::from_str::<Json>(text) {
                            Ok(v) if v.is_object() => b["input"] = v,
                            _ => {
                                b["input"] = json!({});
                                reply.invalid.push((b["id"].as_str().unwrap_or_default().to_owned(), input));
                            }
                        }
                    }
                    if !b.is_null() {
                        reply.content.push(b);
                    }
                }
                return Ok(reply);
            }
            "error" => {
                let m = e["error"]["message"].as_str().unwrap_or("no reason given");
                return Err(cut(format!("The Claude API stopped: {m}.")));
            }
            _ => {}
        }
    }
    Err(cut("The Claude API's reply broke off.".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> (Line, Receiver<Event>) {
        let (tx, rx) = channel();
        (Line { tx, stop: Arc::new(AtomicBool::new(false)), wake: Box::new(|| {}) }, rx)
    }

    fn stream(events: &[Json]) -> String {
        events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect()
    }

    #[test]
    fn a_stream_becomes_its_blocks_and_a_bad_input_is_named() {
        let s = stream(&[
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "Looking."}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "abc"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "ping"}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "t1", "name": "node_get", "input": {}}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"node\": \"n_"}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "1\"}"}}),
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "t2", "name": "node_get", "input": {}}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"node\": "}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 40}}),
            json!({"type": "message_stop"}),
        ]);
        let (l, events) = line();
        let r = listen(s.as_bytes(), &l).unwrap();
        assert_eq!(r.content[0], json!({"type": "thinking", "thinking": "Looking.", "signature": "abc"}));
        assert_eq!(r.content[1]["input"], json!({"node": "n_1"}));
        assert_eq!(r.invalid, vec![("t2".to_owned(), "{\"node\": ".to_owned())]);
        assert_eq!((r.stop.as_str(), r.usage.output, r.usage.prompt()), ("tool_use", 40, 100));
        let seen: Vec<Event> = events.try_iter().collect();
        assert_eq!(seen[0], Event::Note("Looking.".into(), true));
        // A stream that ends early is a failure, not a short reply.
        assert!(listen(&s.as_bytes()[..s.len() - 60], &l).is_err());
    }

    #[test]
    fn an_estimate_covers_what_the_reply_reports() {
        let ask = Ask {
            model: &MODELS[0],
            system: "Help.".repeat(100).into(),
            tools: Arc::new(vec![json!({"name": "a", "description": "word ".repeat(800)})]),
            messages: vec![json!({"role": "user", "content": "Hello"})],
            max_tokens: MAX_TOKENS,
        };
        let c = ask.cost(None);
        assert!(c.likely < c.most && c.most > 0.32, "{c:?}");
        // The most it can cost holds for the longest reply.
        let real = Usage { input: 0, cache_write: 1200, cache_read: 0, output: MAX_TOKENS };
        assert!(ask.model.cost(&real) <= c.most);
        // What was read before costs less the next time.
        let reply = Reply {
            content: Vec::new(),
            invalid: Vec::new(),
            stop: "end_turn".into(),
            why: None,
            usage: Usage { input: 0, cache_write: 100_000, cache_read: 0, output: 500 },
        };
        let known = reply.known(&ask);
        let mut next = ask.clone();
        next.messages
            .extend([json!({"role": "assistant", "content": []}), json!({"role": "user", "content": "Go on"})]);
        let n = next.cost(Some(&known));
        assert!(n.likely < 0.06, "{n:?}: a hundred thousand tokens from the cache");
        assert!(n.most > 0.5 + 0.3, "{n:?}: and all of them new if the cache has gone");
        // A limit shortens the reply, or says it can't be met.
        let short = next.clone().within(0.7, Some(&known)).unwrap();
        assert!(short.max_tokens < MAX_TOKENS && short.cost(Some(&known)).most <= 0.7001);
        assert!(next.within(0.1, Some(&known)).is_none());
    }

    #[test]
    fn a_picture_weighs_by_its_size_and_a_key_never_prints() {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend(750u32.to_be_bytes());
        png.extend(100u32.to_be_bytes());
        png.extend([0; 400]);
        let data = BASE64_STANDARD.encode(&png);
        let v = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}});
        assert_eq!(weigh(&v).1, 100);
        assert!(weigh(&v).0 < 60);
        assert!(!format!("{:?}", Keys::Given(Secret::new("sk-ant-x"))).contains("sk-ant"));
    }
}
