// SPDX-License-Identifier: MIT OR Apache-2.0
//! The control channel (command-api.md, MCP specifics; ADR 0048): how an
//! outside agent reaches the comp open in the app. The app listens on this
//! machine only, on a port the system picks, and writes the port and a token
//! made for this launch to a file only the user can read. `protostar mcp`
//! reads the file, sends the token as its first line, and passes MCP's lines
//! both ways from then on. A client that names itself `python` in that line
//! speaks plain requests and envelopes instead, one a line, as `protostar
//! run` does (ADR 0051).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value as Json, json};

/// How long the other end has to say who it is.
const HELLO: Duration = Duration::from_secs(5);
/// The longest first line read before the token is known to be right.
const HELLO_BYTES: u64 = 1024;

/// This user's control file: `control.json` in ProtoStar's folder of the
/// user's configuration, or where `PROTOSTAR_CONTROL` says.
#[must_use]
pub fn default_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PROTOSTAR_CONTROL") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("ProtoStar").join("control.json"))
}

/// The name the Python client gives in its first line.
pub const PYTHON: &str = "python";

/// Where a running app listens, and the token it takes.
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    pub port: u16,
    token: String,
}

impl std::fmt::Debug for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Address").field("port", &self.port).finish_non_exhaustive()
    }
}

/// The app's end: a listener, and the file that says where it is. The file
/// goes when this is dropped, unless a later app has written its own.
#[derive(Debug)]
pub struct Listener {
    listener: TcpListener,
    address: Address,
    path: PathBuf,
}

impl Listener {
    /// Listens on this machine and writes the control file at `path`.
    ///
    /// # Errors
    /// When there is no port, no random source, or the file can't be
    /// written.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
        let token = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let address = Address { port: listener.local_addr()?.port(), token };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        write_private(path, &json!({ "port": address.port, "token": address.token }).to_string())?;
        Ok(Self { listener, address, path: path.to_path_buf() })
    }

    /// Another handle on the socket, for the thread that accepts.
    ///
    /// # Errors
    /// When the system can't copy the handle.
    pub fn socket(&self) -> std::io::Result<TcpListener> {
        self.listener.try_clone()
    }

    #[must_use]
    pub fn address(&self) -> &Address {
        &self.address
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if read(&self.path).as_ref() == Some(&self.address) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Writes a file only this user can read. On Windows the user's folder is
/// already private to them.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    // A file there before keeps its old permissions, so start afresh.
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(text.as_bytes())
}

/// The running app's address, as its control file says.
#[must_use]
pub fn read(path: &Path) -> Option<Address> {
    let v: Json = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    Some(Address { port: u16::try_from(v["port"].as_u64()?).ok()?, token: v["token"].as_str()?.to_owned() })
}

/// Takes a connection in if its first line carries the token. Anything else,
/// a web page's request included, is closed without a word.
#[must_use]
pub fn admit(stream: TcpStream, address: &Address) -> Option<BufReader<TcpStream>> {
    admit_named(stream, address).map(|(lines, _)| lines)
}

/// [`admit`], with the name the client gave itself in its first line, empty
/// when it gave none.
#[must_use]
pub fn admit_named(stream: TcpStream, address: &Address) -> Option<(BufReader<TcpStream>, String)> {
    stream.set_read_timeout(Some(HELLO)).ok()?;
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    (&mut r).take(HELLO_BYTES).read_line(&mut line).ok()?;
    let hello: Json = serde_json::from_str(&line).ok()?;
    let given = hello["token"].as_str().unwrap_or_default().as_bytes();
    let want = address.token.as_bytes();
    // Every byte is compared, so the time taken says nothing.
    let differ = given.iter().zip(want).fold(0u8, |d, (a, b)| d | (a ^ b));
    if given.len() != want.len() || differ != 0 {
        let _ = r.get_ref().shutdown(Shutdown::Both);
        return None;
    }
    r.get_ref().set_read_timeout(None).ok()?;
    writeln!(r.get_mut(), "{}", json!({ "protostar": env!("CARGO_PKG_VERSION") })).ok()?;
    Some((r, hello["client"].as_str().unwrap_or_default().to_owned()))
}

/// Connects to the app whose control file is at `path`; `None` when none is
/// running.
#[must_use]
pub fn attach(path: &Path) -> Option<BufReader<TcpStream>> {
    attach_named(path, "mcp")
}

/// [`attach`], as the client `name`.
#[must_use]
pub fn attach_named(path: &Path, name: &str) -> Option<BufReader<TcpStream>> {
    let address = read(path)?;
    let at = (Ipv4Addr::LOCALHOST, address.port).into();
    let mut stream = TcpStream::connect_timeout(&at, Duration::from_secs(2)).ok()?;
    // Another program may have the port of an app that ended badly, so wait
    // for the app's own answer.
    stream.set_read_timeout(Some(HELLO)).ok()?;
    writeln!(stream, "{}", json!({ "token": address.token, "client": name })).ok()?;
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    (&mut r).take(HELLO_BYTES).read_line(&mut line).ok()?;
    serde_json::from_str::<Json>(&line).ok()?.get("protostar")?;
    r.get_ref().set_read_timeout(None).ok()?;
    Some(r)
}

/// Passes lines both ways between a client's `input` and `output` and the
/// app, until either ends.
///
/// # Errors
/// When a line can't be passed on.
pub fn relay(
    mut app: BufReader<TcpStream>,
    input: impl BufRead + Send + 'static,
    mut output: impl Write,
) -> std::io::Result<()> {
    let mut to = app.get_ref().try_clone()?;
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { break };
            if writeln!(to, "{line}").is_err() {
                break;
            }
        }
        // The client has finished: the app sees the end and closes.
        let _ = to.shutdown(Shutdown::Write);
    });
    let mut line = String::new();
    while app.read_line(&mut line)? > 0 {
        output.write_all(line.as_bytes())?;
        output.flush()?;
        line.clear();
    }
    Ok(())
}
