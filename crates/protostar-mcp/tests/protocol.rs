// SPDX-License-Identifier: MIT OR Apache-2.0
//! The MCP server in process: the handshake, tools generated from the
//! command API, change sets and the permission rule for writes outside the
//! comp, and the resources.

use protostar_commands::{CATALOG, Session};
use protostar_mcp::Server;
use serde_json::{Value as Json, json};

fn server() -> Server {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::new(reg);
    s.journal = false;
    let mut server = Server::new(s);
    let r = rpc(
        &mut server,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "tester", "version": "1"}}),
    );
    assert_eq!(r["protocolVersion"], json!("2025-06-18"));
    assert!(server.message(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
    server
}

fn rpc(server: &mut Server, method: &str, params: Json) -> Json {
    let reply = server.message(json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})).unwrap();
    assert_eq!(reply["id"], json!(7));
    assert!(reply.get("error").is_none(), "{method} gave {reply:#}");
    reply["result"].clone()
}

/// A tool call's envelope, from its text content.
fn tool(server: &mut Server, name: &str, args: Json) -> Json {
    let r = rpc(server, "tools/call", json!({"name": name, "arguments": args}));
    let env: Json = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(r["isError"], json!(env["ok"] != json!(true)));
    env
}

#[test]
fn every_request_is_a_tool_with_an_object_schema() {
    let mut s = server();
    let tools = rpc(&mut s, "tools/list", json!({}))["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), CATALOG.len());
    for (t, e) in tools.iter().zip(CATALOG) {
        let name = t["name"].as_str().unwrap();
        assert_eq!(name, e.name.replace('.', "_"));
        assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && name.len() <= 64);
        assert_eq!(t["inputSchema"]["type"], json!("object"), "{name}");
        assert!(t["description"].as_str().unwrap().contains(e.doc));
    }
    let apply = tools.iter().find(|t| t["name"] == "recipe_apply").unwrap();
    assert!(apply["inputSchema"]["properties"]["slots"].is_object());
    assert!(apply["inputSchema"]["properties"]["changeset"].is_object());
    let get = tools.iter().find(|t| t["name"] == "graph_describe").unwrap();
    assert_eq!(get["annotations"]["readOnlyHint"], json!(true));
}

#[test]
fn the_protocol_answers_what_it_is_asked_and_refuses_the_rest() {
    let mut s = server();
    assert_eq!(rpc(&mut s, "ping", json!({})), json!({}));
    let bad = s.message(json!({"jsonrpc": "2.0", "id": 1, "method": "prompts/list"})).unwrap();
    assert_eq!(bad["error"]["code"], json!(-32601));
    let bad =
        s.message(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "nope"}})).unwrap();
    assert_eq!(bad["error"]["code"], json!(-32602));
    assert_eq!(s.line("{not json").unwrap()["error"]["code"], json!(-32700));
    // A handshake in a version it doesn't know gets its newest that has one.
    let r = rpc(&mut s, "initialize", json!({"protocolVersion": "1999-01-01", "clientInfo": {"name": "old"}}));
    assert_eq!(r["protocolVersion"], json!("2025-11-25"));
}

/// 2026-07-28: no handshake; each request names its version and client.
fn stateless(server: &mut Server, id: u64, method: &str, mut params: Json) -> Json {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "modern", "version": "1"},
    });
    server.message(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).unwrap()
}

#[test]
fn a_stateless_client_discovers_the_server_and_calls_without_a_handshake() {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Server::new(Session::new(reg));
    let d = stateless(&mut s, 1, "server/discover", json!({}));
    assert_eq!(d["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(d["result"]["resultType"], json!("complete"));
    assert_eq!(d["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], json!("protostar"));
    assert!(d["result"]["ttlMs"].is_number() && d["result"]["cacheScope"].is_string());

    let tools = stateless(&mut s, 2, "tools/list", json!({}));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), CATALOG.len());
    assert_eq!(tools["result"]["cacheScope"], json!("public"));

    let v = stateless(&mut s, 3, "tools/call", json!({"name": "node_add", "arguments": {"type": "protostar.grade@1"}}));
    assert_eq!(v["result"]["resultType"], json!("complete"));
    let env: Json = serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(env["changeset"].is_string(), "staged for the client named in _meta: {env}");
    let log = s.session_mut().handle(json!({"cmd": "changeset.accept", "changeset": env["changeset"]}), "ui");
    assert_eq!(log["ok"], json!(true));
    assert!(s.session_mut().handle(json!({"cmd": "log.list"}), "ui").to_string().contains("mcp:modern"));

    let missing = stateless(&mut s, 4, "resources/read", json!({"uri": "protostar://node/n_ffffff"}));
    assert_eq!(missing["error"]["code"], json!(-32602));

    let old = s
        .message(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list",
        "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01"}}}))
        .unwrap();
    assert_eq!(old["error"]["code"], json!(-32022));
    assert_eq!(old["error"]["data"]["requested"], json!("1900-01-01"));
    assert_eq!(old["error"]["data"]["supported"][0], json!("2026-07-28"));
}

#[test]
fn commands_wait_in_the_clients_change_set_until_the_artist_accepts() {
    let mut s = server();
    let v = tool(&mut s, "node_add", json!({"type": "protostar.grade@1", "name": "Look"}));
    assert_eq!(v["ok"], json!(true), "{v}");
    let cs = v["changeset"].as_str().unwrap().to_string();
    assert!(!s.session().comp().document().to_string().contains("Look"), "staged, not in the comp");
    // The client can't accept its own change set, undo or write files.
    for (name, args) in [
        ("changeset_accept", json!({"changeset": cs})),
        ("undo", json!({})),
        ("session_save_as", json!({"path": "nowhere.comp"})),
    ] {
        let v = tool(&mut s, name, args);
        assert_eq!(v["error"]["code"], json!("not_allowed"), "{name}: {v}");
    }
    // The artist can.
    let v = s.session_mut().handle(json!({"cmd": "changeset.accept", "changeset": cs}), "ui");
    assert_eq!(v["ok"], json!(true), "{v}");
    let log = s.session_mut().handle(json!({"cmd": "log.list"}), "ui");
    assert!(log["result"].to_string().contains("mcp:tester"), "the entry names its client: {log}");
}

#[test]
fn launch_flags_let_a_headless_client_act_alone() {
    let dir = std::env::temp_dir().join(format!("protostar-mcp-flags-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("alone.comp").to_string_lossy().replace('\\', "/");

    let mut s = server();
    s.session_mut().allow_writes = Some(true);
    let v = tool(&mut s, "session_save_as", json!({"path": path}));
    assert_eq!(v["ok"], json!(true), "--allow-writes lets it save: {v}");
    let v = tool(&mut s, "undo", json!({}));
    assert_eq!(v["error"]["code"], json!("not_allowed"), "but not undo: {v}");

    let mut s = server();
    s.session_mut().just_do_it = true;
    let v = tool(&mut s, "node_add", json!({"type": "protostar.grade@1", "name": "Look"}));
    assert!(v["changeset"].is_null(), "applied at once: {v}");
    let id = v["result"]["id"].as_str().unwrap().to_string();
    let v = tool(&mut s, "graph_describe", json!({}));
    assert!(v.to_string().contains(&id), "{v}");
    assert_eq!(tool(&mut s, "undo", json!({}))["ok"], json!(true));
    assert_eq!(tool(&mut s, "session_save_as", json!({"path": path}))["ok"], json!(true));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn resources_give_the_comp_its_nodes_guides_and_frames() {
    let mut s = server();
    s.session_mut().just_do_it = true;
    let list = rpc(&mut s, "resources/list", json!({}));
    assert_eq!(list["resources"][0]["uri"], json!("protostar://comp"));
    let templates = rpc(&mut s, "resources/templates/list", json!({}));
    assert_eq!(templates["resourceTemplates"].as_array().unwrap().len(), 3);

    let v = tool(
        &mut s,
        "node_add",
        json!({"type": "protostar.roto@1", "name": "Shape",
        "params": {"shapes": [{"name": "Box", "points": [[100, 100], [900, 100], [900, 500], [100, 500]]}]}}),
    );
    assert_eq!(v["ok"], json!(true), "{v}");
    let id = v["result"]["id"].as_str().unwrap().to_string();

    let comp = rpc(&mut s, "resources/read", json!({"uri": "protostar://comp"}));
    let doc: Json = serde_json::from_str(comp["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert!(doc.to_string().contains(&id));
    let node = rpc(&mut s, "resources/read", json!({"uri": format!("protostar://node/{id}")}));
    assert!(node["contents"][0]["text"].as_str().unwrap().contains("Shape"));
    let guide = rpc(&mut s, "resources/read", json!({"uri": "protostar://guide/protostar.green-screen-key"}));
    assert_eq!(guide["contents"][0]["mimeType"], json!("text/markdown"));
    assert!(guide["contents"][0]["text"].as_str().unwrap().contains("Despill"));

    let frame = rpc(&mut s, "resources/read", json!({"uri": format!("protostar://frame/{id}:matte/1001.png")}));
    assert_eq!(frame["contents"][0]["mimeType"], json!("image/png"));
    assert!(frame["contents"][0]["blob"].as_str().unwrap().starts_with("iVBOR"), "a base64 PNG");
    // A thumbnail tool call carries the PNG as an image, not as text.
    let r = rpc(
        &mut s,
        "tools/call",
        json!({"name": "frame_thumbnail", "arguments": {"node": id, "port": "matte", "size": 64}}),
    );
    assert_eq!(r["content"][1]["type"], json!("image"));
    assert!(!r["content"][0]["text"].as_str().unwrap().contains("iVBOR"));

    let missing = s.message(json!({"jsonrpc": "2.0", "id": 3, "method": "resources/read",
        "params": {"uri": "protostar://node/n_ffffff"}}));
    assert_eq!(missing.unwrap()["error"]["code"], json!(-32002));
}
