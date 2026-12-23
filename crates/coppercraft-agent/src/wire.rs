//! Agent Client Protocol messages (version 1), the part the panel uses. The Claude adapter's own
//! options (`_meta.claudeCode`) follow SolidCraft's `agent_chat/acp.rs` (MIT OR Apache-2.0).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Our MCP server's name in the agent's session. Not `coppercraft`, which people give their own.
pub const SERVER: &str = "coppercraft-app";
/// ACP's "sign in first" error.
pub const SIGN_IN_FIRST: i64 = -32000;

/// How the agent starts our MCP server.
#[derive(Clone, Debug)]
pub struct Bridge {
    pub program: PathBuf,
    pub args: Vec<String>,
}

pub fn request(id: u64, method: &str, params: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn initialize(version: &str) -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
        "clientInfo": {"name": "coppercraft", "title": "CopperCraft", "version": version},
    })
}

/// A session that has our tools and no others that reach the computer: its shell, web, write and
/// helper tools are off, its own MCP servers are left out, and every file it reads is asked about
/// ([`Question::read`]).
pub fn session_new(cwd: &Path, note: &str, bridge: &Bridge, init: &Value) -> Value {
    const READ: [&str; 3] = ["Read", "Glob", "Grep"];
    let mut p = json!({
        "cwd": cwd,
        "mcpServers": [{"name": SERVER, "command": bridge.program, "args": bridge.args, "env": []}],
        "_meta": {
            "systemPrompt": {"append": note},
            "claudeCode": {"options": {
                "allowDangerouslySkipPermissions": false,
                "tools": READ,
                "disallowedTools": ["Bash", "BashOutput", "KillShell", "Write", "Edit", "MultiEdit", "NotebookEdit", "WebFetch", "WebSearch", "Task"],
                "settings": {"permissions": {"ask": READ}},
                "strictMcpConfig": true,
            }},
        },
    });
    if init.pointer("/agentCapabilities/sessionCapabilities/systemPrompt").is_some_and(|v| !v.is_null() && *v != json!(false)) {
        p["systemPrompt"] = json!({"mode": "append", "content": [{"type": "text", "text": note}]});
    }
    p
}

/// A question the agent asks before it uses a tool.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: Value,
    /// One of our MCP server's tools; the window's gate decides about those itself.
    pub ours: bool,
    /// The file it wants to read.
    pub read: Option<PathBuf>,
    pub title: String,
    allow: Option<String>,
    reject: Option<String>,
}

impl Question {
    fn new(id: Value, p: &Value) -> Question {
        let call = &p["toolCall"];
        let title = call["title"].as_str().unwrap_or("a tool").to_string();
        let option = |kind: &str| p["options"].as_array().into_iter().flatten().find(|o| o["kind"] == kind).and_then(|o| Some(o["optionId"].as_str()?.to_string()));
        let ours = our_tool(&title).is_some();
        let own_tool = call.pointer("/_meta/claudeCode/mcpServer").is_none();
        let read = (!ours && own_tool && call["kind"] == "read" && title.starts_with("Read ")).then(|| call.pointer("/rawInput/file_path")?.as_str().map(PathBuf::from)).flatten().filter(|p| p.is_absolute());
        Question { id, ours, read, title, allow: option("allow_once"), reject: option("reject_once") }
    }

    pub fn answer(&self, yes: bool) -> Value {
        let outcome = match if yes { &self.allow } else { &self.reject } {
            Some(id) => json!({"outcome": "selected", "optionId": id}),
            None => json!({"outcome": "cancelled"}),
        };
        json!({"jsonrpc": "2.0", "id": self.id, "result": {"outcome": outcome}})
    }
}

/// The name of one of our tools in the agent's title for it.
pub fn our_tool(title: &str) -> Option<&str> {
    title.strip_prefix("mcp__")?.strip_prefix(SERVER)?.strip_prefix("__").filter(|t| t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// What a tool call says about itself; later messages fill in and replace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolNews {
    pub id: String,
    pub title: Option<String>,
    pub status: Option<String>,
    pub input: Option<Value>,
    pub output: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Incoming {
    Reply { id: u64, result: Result<Value, (i64, String)> },
    Text(String),
    Thinking,
    Tool(ToolNews),
    Question(Question),
    /// A request we do not offer, to be answered with [`unsupported`].
    Unsupported(Value),
}

fn text_of(content: &Value) -> String {
    let one = |c: &Value| c.pointer("/content/text").or_else(|| c.get("text")).and_then(Value::as_str).map(String::from);
    match content {
        Value::Array(a) => a.iter().filter_map(one).collect::<Vec<_>>().join("\n"),
        c => one(c).unwrap_or_default(),
    }
}

/// One line from the agent; none for what the panel does not show.
pub fn parse(line: &str) -> Option<Incoming> {
    let m: Value = serde_json::from_str(line).ok()?;
    let id = m.get("id").filter(|i| !i.is_null());
    let Some(method) = m["method"].as_str() else {
        let result = match m.get("error") {
            Some(e) => {
                let detail = e.pointer("/data/details").or_else(|| e.pointer("/data/message")).and_then(Value::as_str);
                let text = e["message"].as_str().unwrap_or("the agent gave no reason");
                Err((e["code"].as_i64().unwrap_or(0), detail.map_or_else(|| text.to_string(), |d| format!("{text}: {d}"))))
            }
            None => Ok(m["result"].clone()),
        };
        return Some(Incoming::Reply { id: id?.as_u64()?, result });
    };
    match (method, id) {
        ("session/request_permission", Some(id)) => Some(Incoming::Question(Question::new(id.clone(), &m["params"]))),
        (_, Some(id)) => Some(Incoming::Unsupported(id.clone())),
        ("session/update", None) => {
            let u = &m["params"]["update"];
            match u["sessionUpdate"].as_str()? {
                "agent_message_chunk" => Some(Incoming::Text(text_of(&u["content"]))),
                "agent_thought_chunk" => Some(Incoming::Thinking),
                "tool_call" | "tool_call_update" => {
                    let text = |k: &str| u[k].as_str().map(String::from);
                    let output = u.get("content").map(text_of).filter(|t| !t.is_empty());
                    let input = u.get("rawInput").filter(|v| v.as_object().is_some_and(|o| !o.is_empty())).cloned();
                    Some(Incoming::Tool(ToolNews { id: text("toolCallId")?, title: text("title"), status: text("status"), input, output }))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn unsupported(id: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "CopperCraft does not offer this"}})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(call: &Value) -> Question {
        let options = json!([{"optionId": "y", "kind": "allow_once"}, {"optionId": "always", "kind": "allow_always"}, {"optionId": "n", "kind": "reject_once"}]);
        match parse(&request(7, "session/request_permission", &json!({"toolCall": call, "options": options})).to_string()) {
            Some(Incoming::Question(q)) => q,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_our_own_server_counts_as_ours() {
        assert!(question(&json!({"title": "mcp__coppercraft-app__call_command"})).ours);
        for title in ["mcp__coppercraft__call_command", "mcp__coppercraft-app2__x", "mcp__coppercraft-app__x; rm", "Bash"] {
            assert!(!question(&json!({"title": title})).ours, "{title}");
        }
    }

    #[test]
    fn a_read_names_its_file_and_answers_pick_the_single_use_options() {
        let q = question(&json!({"title": "Read a.pdf", "kind": "read", "rawInput": {"file_path": if cfg!(windows) { "C:\\d\\a.pdf" } else { "/d/a.pdf" }}}));
        assert!(q.read.as_ref().is_some_and(|p| p.ends_with("a.pdf")));
        assert_eq!(q.answer(true)["result"]["outcome"]["optionId"], "y");
        assert_eq!(q.answer(false)["result"]["outcome"]["optionId"], "n");
        for call in [
            json!({"title": "Read a", "kind": "read", "rawInput": {"file_path": "a.pdf"}}),
            json!({"title": "Read /d/a", "kind": "read", "rawInput": {"file_path": "/d/a"}, "_meta": {"claudeCode": {"mcpServer": "x"}}}),
            json!({"title": "Edit /d/a", "kind": "edit", "rawInput": {"file_path": "/d/a"}}),
        ] {
            assert_eq!(question(&call).read, None);
        }
    }

    #[test]
    fn the_session_has_no_shell_web_or_write_tools() {
        let b = Bridge { program: "/x/coppercraft-cli".into(), args: vec!["mcp".into()] };
        let p = session_new(Path::new("/w"), "note", &b, &json!({}));
        let o = &p["_meta"]["claudeCode"]["options"];
        assert_eq!(o["tools"], json!(["Read", "Glob", "Grep"]));
        assert_eq!((&o["strictMcpConfig"], &o["allowDangerouslySkipPermissions"]), (&json!(true), &json!(false)));
        for t in ["Bash", "Write", "Edit", "WebFetch", "WebSearch", "Task"] {
            assert!(o["disallowedTools"].as_array().unwrap().contains(&json!(t)), "{t}");
        }
        assert!(p.get("systemPrompt").is_none());
        let p = session_new(Path::new("/w"), "note", &b, &json!({"agentCapabilities": {"sessionCapabilities": {"systemPrompt": {}}}}));
        assert_eq!(p["systemPrompt"]["content"][0]["text"], "note");
    }

    #[test]
    fn lines_that_are_not_messages_are_passed_over() {
        assert_eq!(parse("Debugger attached."), None);
        assert_eq!(parse(r#"{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"usage_update"}}}"#), None);
        assert_eq!(parse(r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32000,"message":"Authentication required"}}"#), Some(Incoming::Reply { id: 3, result: Err((-32000, "Authentication required".into())) }));
    }
}
