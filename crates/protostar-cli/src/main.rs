// SPDX-License-Identifier: MIT OR Apache-2.0
//! `protostar`: the command API on the command line. Every subcommand and
//! option comes from the requests' JSON Schema, so the CLI never falls
//! behind the API.
//!
//! ```text
//! protostar <group> <verb> --comp shot.comp [--arg value]... [--json '{...}']
//! protostar run --comp shot.comp        JSON requests on stdin, one a line
//! protostar mcp                         an MCP server on stdin and stdout, for
//!                                       the comp open in the app
//! protostar mcp --comp shot.comp        the same without the app
//! protostar schema                      the JSON Schema of every request
//! protostar help [request]
//! ```
//!
//! Each call opens the comp, replays its journal, runs one request and
//! leaves its edit in the journal; `session save` writes the comp. Undo
//! works across calls because the log lives in the journal until a save.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use protostar_commands::{CATALOG, Device, Kind, Session, entry, error_json, schema};
use protostar_graph::{ErrorCode, ModelError, Registry};
use protostar_mcp::control;
use serde_json::{Map, Value as Json, json};

const USAGE: &str = "\
usage: protostar <group> <verb> [--comp PATH] [--ARG VALUE]... [--json '{...}']
       protostar run [--comp PATH]
       protostar mcp [--headless] [--comp PATH] [--just-do-it] [--allow-writes]
                     [--allow-lessons]
       protostar schema
       protostar help [REQUEST]

Options for every request:
  --comp PATH        the comp file to work on
  --node-path DIR    a folder of node types (as well as PROTOSTAR_NODE_PATH)
  --sender NAME      who is asking: cli by default
  --device DEVICE    where renders run: auto (the GPU when there is one, as
                     PROTOSTAR_DEVICE may set), cpu or gpu
  --recipe-path DIR  a folder of recipes (as well as PROTOSTAR_RECIPE_PATH)
  --lesson-path DIR  the lesson library's folder, instead of this user's own
                     (or the one PROTOSTAR_LESSON_PATH names)
  --json OBJECT      arguments as one JSON object; --ARG options add to it

protostar mcp serves the command API to an MCP client on stdin and stdout.
With no options it works on the comp open in the app, under the artist's eye;
when no app is running, or with any option, it is a session of its own, with
no artist to ask:
  --headless         a session of its own even if the app is running
  --just-do-it       apply the client's commands to the comp at once, and let
                     it undo, redo and write files; otherwise its commands
                     wait in change sets nobody accepts
  --allow-writes     let it save, render to files and save recipes
  --allow-lessons    let it read lesson files, and change the lesson library,
                     its drafts and progress (for protostar run as well)";

struct Opts {
    comp: Option<PathBuf>,
    node_paths: Vec<PathBuf>,
    sender: String,
    device: Device,
    recipe_paths: Vec<PathBuf>,
    /// The lesson library's folder.
    lessons: Option<PathBuf>,
    just_do_it: bool,
    allow_writes: bool,
    allow_lessons: bool,
    args: Map<String, Json>,
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("protostar: {message}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run(argv: &[String]) -> Result<ExitCode, String> {
    let Some(first) = argv.first() else { return Err("say what to do".into()) };
    match first.as_str() {
        "schema" => {
            println!("{}", pretty(&schema()));
            return Ok(ExitCode::SUCCESS);
        }
        "help" | "--help" | "-h" => {
            help((argv.len() > 1).then(|| argv[1..].join(".")).as_deref())?;
            return Ok(ExitCode::SUCCESS);
        }
        "run" => {
            let opts = options(&argv[1..], None)?;
            return serve(opts, false);
        }
        "mcp" => {
            if argv.len() == 1
                && let Some(app) = control::default_path().and_then(|p| control::attach(&p))
            {
                let input = std::io::BufReader::new(std::io::stdin());
                return match control::relay(app, input, std::io::stdout().lock()) {
                    Ok(()) => Ok(ExitCode::SUCCESS),
                    Err(e) => Err(format!("the app went away: {e}")),
                };
            }
            let opts = options(&argv[1..], None)?;
            return serve(opts, true);
        }
        _ => {}
    }
    // `undo` is one word; `node add` is two.
    let (name, rest) = if entry(first).is_some() {
        (first.clone(), &argv[1..])
    } else {
        let verb = argv.get(1).filter(|v| !v.starts_with("--")).ok_or(format!("{first} what?"))?;
        (format!("{first}.{}", verb.replace('-', "_")), &argv[2..])
    };
    entry(&name).ok_or(format!("there is no request called {name}; protostar help lists them"))?;
    let opts = options(rest, Some(&name))?;
    if name.starts_with("txn.") || name.starts_with("changeset.") || matches!(&*name, "lesson.resume" | "lesson.note") {
        let refusal =
            ModelError::new(ErrorCode::InvalidValue, format!("{name} needs a session that lasts beyond one call."))
                .hint("Use protostar run --comp PATH and send the requests as JSON lines.");
        return Ok(print(&error_json(&refusal)));
    }
    let mut request = Json::Object(opts.args.clone());
    request["cmd"] = json!(name);
    // The process ends with the call, and a job with it: wait for it.
    if name == "render.range" && request.get("wait").is_none() {
        request["wait"] = json!(true);
    }
    let reg = protostar_nodes::registry_with(&opts.node_paths)?;
    // Who types one request has decided it.
    let ready = |s: &mut Session| {
        s.set_device(opts.device);
        s.set_recipe_paths(opts.recipe_paths.clone());
        s.keep_lessons_in(opts.lessons.clone());
        s.allow_lessons = true;
    };

    let out = match (name.as_str(), &opts.comp) {
        ("session.new", comp) => {
            let path = comp.clone().or_else(|| opts.args.get("path").and_then(Json::as_str).map(PathBuf::from));
            let Some(path) = path else { return Err("session new needs --comp PATH".into()) };
            let mut s = Session::new(reg);
            s.set_recipe_paths(opts.recipe_paths.clone());
            s.handle(json!({ "cmd": "session.save_as", "path": path }), &opts.sender)
        }
        (what @ ("example.open" | "lesson.open" | "lesson.draft_open"), comp) => {
            let Some(path) = comp else {
                return Err(format!("{} needs --comp PATH, where to save it", what.replace('.', " ")));
            };
            let mut s = Session::new(reg);
            ready(&mut s);
            let opened = s.handle(request, &opts.sender);
            if opened["ok"] != json!(true) {
                return Ok(print(&opened));
            }
            let mut saved = s.handle(json!({ "cmd": "session.save_as", "path": path }), &opts.sender);
            // What it is, and a lesson's task.
            for k in ["example", "lesson"].into_iter().filter(|k| opened["result"][k].is_object()) {
                saved["result"][k] = opened["result"][k].clone();
            }
            saved
        }
        ("session.open", None) => {
            let path = opts.args.get("path").and_then(Json::as_str).ok_or("session open needs --path PATH")?;
            open(reg, Path::new(path), |s| s.handle(json!({ "cmd": "session.info" }), &opts.sender))
        }
        (_, None)
            if matches!(
                name.as_str(),
                "node.types" | "recipe.list" | "example.list" | "guide.get" | "footage.info"
            ) || (name.starts_with("lesson.")
                && !matches!(&*name, "lesson.check" | "lesson.capture")
                && request["comp"] != json!(true)) =>
        {
            let mut s = Session::new(reg);
            ready(&mut s);
            s.handle(request, &opts.sender)
        }
        (_, None) => return Err(format!("{name} needs --comp PATH")),
        (_, Some(path)) => open(reg, path, |s| {
            ready(s);
            let out = s.handle(request, &opts.sender);
            s.wait_jobs();
            out
        }),
    };
    Ok(print(&out))
}

/// Opens the comp at `path` and runs `f`; a comp that can't be opened gives
/// the error envelope.
fn open(reg: Registry, path: &Path, f: impl FnOnce(&mut Session) -> Json) -> Json {
    match Session::open(reg, path) {
        Ok((mut s, warnings)) => {
            let mut out = f(&mut s);
            if !warnings.is_empty() {
                let mut all = warnings.into_iter().map(Json::String).collect::<Vec<_>>();
                if let Some(w) = out.get("warnings").and_then(Json::as_array) {
                    all.extend(w.iter().cloned());
                }
                out["warnings"] = Json::Array(all);
            }
            out
        }
        Err(e) => error_json(&e),
    }
}

/// `protostar run`: one session, JSON requests on stdin, one envelope a line
/// on stdout. `protostar mcp`: the same session behind an MCP server.
fn serve(opts: Opts, mcp: bool) -> Result<ExitCode, String> {
    let reg = protostar_nodes::registry_with(&opts.node_paths)?;
    let mut session = match &opts.comp {
        Some(p) if p.is_file() => match Session::open(reg, p) {
            Ok((s, warnings)) => {
                for w in warnings {
                    eprintln!("protostar: {w}");
                }
                s
            }
            Err(e) if mcp => return Err(format!("can't open the comp: {}", e.message)),
            Err(e) => {
                println!("{}", error_json(&e));
                return Ok(ExitCode::FAILURE);
            }
        },
        Some(p) => {
            let mut s = Session::new(reg);
            s.handle(json!({ "cmd": "session.new", "path": p }), &opts.sender);
            s
        }
        None => Session::new(reg),
    };
    session.set_device(opts.device);
    session.set_recipe_paths(opts.recipe_paths.clone());
    session.keep_lessons_in(opts.lessons.clone());
    session.allow_lessons = opts.allow_lessons;
    if mcp {
        session.just_do_it = opts.just_do_it;
        session.allow_writes = Some(opts.allow_writes || opts.just_do_it);
        let mut server = protostar_mcp::Server::new(session);
        let stdin = std::io::stdin();
        return match protostar_mcp::serve(&mut server, stdin.lock(), std::io::stdout().lock()) {
            Ok(()) => Ok(ExitCode::SUCCESS),
            Err(e) => Err(e.to_string()),
        };
    }
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let out = match serde_json::from_str::<Json>(&line) {
            Ok(req) => session.handle(req, &opts.sender),
            Err(e) => error_json(&ModelError::new(ErrorCode::InvalidValue, format!("Not a JSON request: {e}."))),
        };
        writeln!(stdout, "{out}").map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
    }
    session.wait_jobs();
    Ok(ExitCode::SUCCESS)
}

/// Reads the options; `request` names the request whose schema types them.
fn options(argv: &[String], request: Option<&str>) -> Result<Opts, String> {
    let props = request.map(properties).unwrap_or_default();
    let device = match std::env::var("PROTOSTAR_DEVICE") {
        Ok(v) => v.parse().map_err(|e| format!("PROTOSTAR_DEVICE: {e}"))?,
        Err(_) => Device::Auto,
    };
    let mut opts = Opts {
        comp: None,
        node_paths: Vec::new(),
        sender: "cli".into(),
        device,
        recipe_paths: Vec::new(),
        lessons: protostar_commands::library::default_folder(),
        just_do_it: false,
        allow_writes: false,
        allow_lessons: false,
        args: Map::new(),
    };
    let mut json_args = None;
    let mut i = 0;
    while i < argv.len() {
        let Some(flag) = argv[i].strip_prefix("--") else {
            return Err(format!("{} isn't an option; options start with --", argv[i]));
        };
        let (flag, inline) = match flag.split_once('=') {
            Some((f, v)) => (f, Some(v.to_string())),
            None => (flag, None),
        };
        // The MCP launch flags take no value.
        if request.is_none() && matches!(flag, "just-do-it" | "allow-writes" | "allow-lessons" | "headless") {
            let on = inline.as_deref().is_none_or(|v| v != "false");
            match flag {
                "just-do-it" => opts.just_do_it = on,
                "allow-writes" => opts.allow_writes = on,
                "allow-lessons" => opts.allow_lessons = on,
                // Any option at all means a session of its own.
                _ => {}
            }
            i += 1;
            continue;
        }
        let value = match inline {
            Some(v) => Some(v),
            None if argv.get(i + 1).is_some_and(|v| !v.starts_with("--")) => {
                i += 1;
                Some(argv[i].clone())
            }
            None => None,
        };
        let need = |v: Option<String>| v.ok_or(format!("--{flag} needs a value"));
        match flag {
            "comp" => opts.comp = Some(PathBuf::from(need(value)?)),
            "node-path" => opts.node_paths.push(PathBuf::from(need(value)?)),
            "recipe-path" => opts.recipe_paths.push(PathBuf::from(need(value)?)),
            "lesson-path" => opts.lessons = Some(PathBuf::from(need(value)?)),
            "sender" => opts.sender = need(value)?,
            "device" => opts.device = need(value)?.parse()?,
            "json" => {
                let v: Json = serde_json::from_str(&need(value)?).map_err(|e| format!("--json isn't JSON: {e}"))?;
                json_args = Some(v.as_object().cloned().ok_or("--json takes an object")?);
            }
            _ => {
                let key = flag.replace('-', "_");
                let shape = props.get(&key).cloned().unwrap_or(Shape::Json);
                let v = match value {
                    None => Json::Bool(true),
                    Some(v) => shape.read(&v),
                };
                opts.args.insert(key, v);
            }
        }
        i += 1;
    }
    if let Some(mut base) = json_args {
        base.extend(std::mem::take(&mut opts.args));
        opts.args = base;
    }
    Ok(opts)
}

/// How an option's text becomes JSON.
#[derive(Clone)]
enum Shape {
    /// Kept as it is: a name, a path, an id.
    Text,
    /// A list of texts, comma-separated unless written as JSON.
    TextList,
    /// Read as JSON, kept as text if it isn't.
    Json,
}

impl Shape {
    fn read(&self, v: &str) -> Json {
        let as_json = || serde_json::from_str(v).unwrap_or_else(|_| Json::String(v.to_string()));
        match self {
            Shape::Text => Json::String(v.to_string()),
            Shape::TextList if v.trim_start().starts_with('[') => as_json(),
            Shape::TextList => Json::Array(v.split(',').map(|s| Json::String(s.trim().to_string())).collect()),
            Shape::Json => as_json(),
        }
    }
}

/// The options of `request`, by argument, from its schema.
fn properties(request: &str) -> std::collections::BTreeMap<String, Shape> {
    let Some(e) = entry(request) else { return Default::default() };
    let s = serde_json::to_value((e.schema)()).unwrap_or(Json::Null);
    let defs = s.get("$defs").cloned().unwrap_or(Json::Null);
    let mut out = std::collections::BTreeMap::new();
    if let Some(props) = s.get("properties").and_then(Json::as_object) {
        for (name, p) in props {
            let shape = match types(p, &defs).as_slice() {
                ["string"] => Shape::Text,
                ["array"] if types(p.get("items").unwrap_or(&Json::Null), &defs) == ["string"] => Shape::TextList,
                _ => Shape::Json,
            };
            out.insert(name.clone(), shape);
        }
    }
    out
}

/// The JSON types a schema allows, null aside, following `$ref`s.
fn types<'a>(s: &'a Json, defs: &'a Json) -> Vec<&'a str> {
    let mut out = Vec::new();
    if let Some(r) = s.get("$ref").and_then(Json::as_str)
        && let Some(def) = r.strip_prefix("#/$defs/").and_then(|n| defs.get(n))
    {
        out.extend(types(def, defs));
    }
    match s.get("type") {
        Some(Json::String(t)) => out.push(t.as_str()),
        Some(Json::Array(ts)) => out.extend(ts.iter().filter_map(Json::as_str)),
        _ => {}
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(alts) = s.get(key).and_then(Json::as_array) {
            for a in alts {
                out.extend(types(a, defs));
            }
        }
    }
    out.retain(|t| *t != "null");
    out.dedup();
    out
}

fn help(request: Option<&str>) -> Result<(), String> {
    let Some(name) = request else {
        println!("{USAGE}\n\nRequests:");
        for e in CATALOG {
            let words = e.name.replace('.', " ");
            println!("  {words:<28} {}", e.doc);
        }
        return Ok(());
    };
    let name = name.replace(' ', ".");
    let e = entry(&name).ok_or(format!("there is no request called {name}"))?;
    println!("protostar {}  ({})\n\n{}\n", e.name.replace('.', " "), kind_word(e.kind), e.doc);
    let s = serde_json::to_value((e.schema)()).unwrap_or(Json::Null);
    let required: Vec<&str> = s
        .get("required")
        .and_then(Json::as_array)
        .map(|r| r.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    let defs = s.get("$defs").cloned().unwrap_or(Json::Null);
    if let Some(props) = s.get("properties").and_then(Json::as_object) {
        println!("Arguments:");
        for (arg, p) in props {
            let ty = types(p, &defs).join(" or ");
            let need = if required.contains(&arg.as_str()) { "" } else { ", optional" };
            let doc = p.get("description").and_then(Json::as_str).unwrap_or("");
            println!("  --{:<14} {ty}{need}\n  {:16} {doc}", arg.replace('_', "-"), "");
        }
    }
    Ok(())
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Command => "a command: it changes the comp and can be undone",
        Kind::Query => "a query: it reads the comp",
        Kind::Call => "a session call",
    }
}

fn pretty(v: &Json) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// Prints the envelope: exit 0 when it succeeded, 1 when it was refused.
fn print(out: &Json) -> ExitCode {
    println!("{}", pretty(out));
    if out["ok"] == json!(true) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
