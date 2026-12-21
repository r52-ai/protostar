// SPDX-License-Identifier: MIT OR Apache-2.0
//! The control channel: only a client with this launch's token gets in, and
//! MCP's lines pass both ways once it is.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::PathBuf;

use protostar_mcp::control::{Listener, admit, attach, read, relay};

fn file(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("protostar-control-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join("control.json")
}

/// An app that echoes lines back to clients it lets in.
fn echo(listener: &Listener) {
    let (socket, address) = (listener.socket().unwrap(), listener.address().clone());
    std::thread::spawn(move || {
        for stream in socket.incoming() {
            let Some(mut c) = admit(stream.unwrap(), &address) else { continue };
            let mut line = String::new();
            while c.read_line(&mut line).unwrap_or(0) > 0 {
                c.get_mut().write_all(line.as_bytes()).unwrap();
                line.clear();
            }
        }
    });
}

#[test]
fn a_client_with_the_token_talks_to_the_app() {
    let path = file("relay");
    let app = Listener::open(&path).unwrap();
    echo(&app);
    let c = attach(&path).expect("the app lets it in");
    let mut out = Vec::new();
    relay(c, std::io::Cursor::new(b"{\"a\":1}\n{\"b\":2}\n".to_vec()), &mut out).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "{\"a\":1}\n{\"b\":2}\n");
    // The file goes with the app, so the next client starts its own session.
    drop(app);
    assert!(!path.exists());
    assert!(attach(&path).is_none());
}

#[test]
fn anything_without_the_token_is_turned_away() {
    let path = file("refuse");
    let app = Listener::open(&path).unwrap();
    echo(&app);
    let port = app.address().port;
    for hello in ["GET / HTTP/1.1\r\n\r\n", "{\"token\":\"\"}\n", "{\"token\":\"00ff\"}\n", "{\"jsonrpc\":\"2.0\"}\n"] {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.write_all(hello.as_bytes()).unwrap();
        let mut got = Vec::new();
        let _ = BufReader::new(s).read_to_end(&mut got);
        assert!(got.is_empty(), "{hello:?} was answered {got:?}");
    }
    // A later app's file is its own: the first one leaves it alone.
    let second = Listener::open(&path).unwrap();
    drop(app);
    assert_eq!(read(&path).as_ref(), Some(second.address()));
}
