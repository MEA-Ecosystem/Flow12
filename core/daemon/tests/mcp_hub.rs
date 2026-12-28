//! Hub diuji dengan server MCP tiruan.
#![cfg(unix)]
use flow12d::mcp::{handle_as, Access};
use flow12d::mcp_hub::{self as hub, Server, Servers};
use serde_json::{json, Value};

const FAKE: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) echo 'sapaan bukan json'; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}" ;;
    *tools/list*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"tools\":[{\"name\":\"halo\",\"inputSchema\":{\"type\":\"object\"},\"annotations\":{\"readOnlyHint\":true}}]}}" ;;
    *tools/call*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"hai\"}],\"isError\":false}}" ;;
  esac
done
"#;

fn rpc(root: &std::path::Path, access: Access, method: &str, params: Value) -> Value {
    handle_as(root, &json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string(), access).unwrap()["result"].clone()
}

fn found(root: &std::path::Path, access: Access) -> Option<Value> {
    rpc(root, access, "tools/list", json!({}))["tools"].as_array().unwrap().iter().find(|t| t["name"] == "palsu__halo").cloned()
}

#[test]
fn mati_bawaan_lalu_bisa_dipakai_setelah_diizinkan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut all = Servers::default();
    all.servers.insert("palsu".into(), Server { command: "sh".into(), args: vec!["-c".into(), FAKE.into()], ..Default::default() });
    hub::save(root, &all).unwrap();

    let call = json!({ "name": "palsu__halo", "arguments": {} });
    assert!(found(root, Access::Remote).is_none());
    assert_eq!(rpc(root, Access::Remote, "tools/call", call.clone())["isError"], true);

    all.servers.get_mut("palsu").unwrap().remote = true;
    hub::save(root, &all).unwrap();
    assert_eq!(found(root, Access::Remote).unwrap()["annotations"]["destructiveHint"], true);
    assert!(found(root, Access::Local).is_none());
    let reply = rpc(root, Access::Remote, "tools/call", call);
    assert_eq!((reply["isError"].clone(), reply["content"][0]["text"].clone()), (json!(false), json!("hai")));
}

#[test]
fn impor_mati_bawaan_dan_tool_bisa_dimatikan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let text = json!({ "mcpServers": { "palsu": { "command": "sh", "args": ["-c", FAKE], "remote": true } } }).to_string();
    assert_eq!(hub::import(root, &text).unwrap(), ["palsu"]);
    assert!(hub::import(root, &text).is_err());
    assert!(found(root, Access::Remote).is_none());

    let mut all = hub::load(root).unwrap();
    let server = all.servers.get_mut("palsu").unwrap();
    server.remote = true;
    server.disabled.insert("halo".into());
    hub::save(root, &all).unwrap();
    assert!(found(root, Access::Remote).is_none());
    assert_eq!(rpc(root, Access::Remote, "tools/call", json!({ "name": "palsu__halo" }))["isError"], true);
}
