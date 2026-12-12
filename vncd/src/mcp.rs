//! MCP server over the Streamable HTTP transport, without sessions: one
//! JSON-RPC message per POST, answered with JSON.
//!
//! The screen and input tools wrap the same [`Agent`] calls as the HTTP
//! API; `exec`, the file tools and the clipboard tools are MCP only.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::activity::PAUSED;
use crate::agent::{self, Action, Agent, Bounds};
use crate::wait;

/// Where agent input meets the person: the pause, and the record of what
/// the agent did.
pub trait InputGate: Send + Sync {
    fn paused(&self) -> bool;
    /// Note actions that ran.
    fn acted(&self, actions: &[Action]);
}
use crate::clipboard::{self, ClipboardHub, Origin};
use crate::config::Config;
use crate::exec;
use crate::homefs::{self, Home};
use crate::record;
use crate::state::AppState;

/// Protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

fn point_props() -> Value {
    json!({
        "x": {"type": "integer", "minimum": 0, "description": "Screen x in pixels"},
        "y": {"type": "integer", "minimum": 0, "description": "Screen y in pixels"},
    })
}

fn button_prop() -> Value {
    json!({"type": "string", "enum": ["left", "middle", "right"], "default": "left"})
}

fn pair() -> Value {
    json!({"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2})
}

/// Every tool takes `note`, the agent's reason, for the action log.
pub fn tools() -> Value {
    let mut tools = tool_list();
    if let Some(list) = tools.as_array_mut() {
        for t in list {
            t["inputSchema"]["properties"]["note"] = json!({
                "type": "string",
                "description": "Why you take this step, e.g. \"open the login form\". Shown in the activity log.",
            });
        }
    }
    tools
}

fn tool_list() -> Value {
    let mut click = point_props();
    click["button"] = button_prop();
    click["count"] =
        json!({"type": "integer", "minimum": 1, "maximum": agent::MAX_CLICKS, "default": 1});
    let mut scroll = point_props();
    scroll["dx"] = json!({"type": "integer", "description": "Wheel clicks right (negative: left)"});
    scroll["dy"] = json!({"type": "integer", "description": "Wheel clicks down (negative: up)"});
    json!([
        {
            "name": "screenshot",
            "description": "Capture the desktop as PNG. Coordinates of the other tools are in screen pixels; the result says the screen size, which can differ from a scaled image.",
            "inputSchema": {"type": "object", "properties": {
                "max_width": {"type": "integer", "minimum": 1},
                "max_height": {"type": "integer", "minimum": 1},
            }},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "click",
            "description": "Click a mouse button, at x/y if given, else at the current pointer position. count 2 is a double click.",
            "inputSchema": {"type": "object", "properties": click},
        },
        {
            "name": "move",
            "description": "Move the pointer to x/y.",
            "inputSchema": {"type": "object", "properties": point_props(), "required": ["x", "y"]},
        },
        {
            "name": "drag",
            "description": "Press a button at from, move to to, release.",
            "inputSchema": {"type": "object", "properties": {
                "from": pair(), "to": pair(), "button": button_prop(),
            }, "required": ["from", "to"]},
        },
        {
            "name": "scroll",
            "description": "Turn the mouse wheel, at x/y if given.",
            "inputSchema": {"type": "object", "properties": scroll},
        },
        {
            "name": "key",
            "description": "Press a key or chord in xdotool syntax, e.g. Return, ctrl+l, ctrl+shift+t, super, Page_Down, F5.",
            "inputSchema": {"type": "object", "properties": {"keys": {"type": "string"}}, "required": ["keys"]},
        },
        {
            "name": "type",
            "description": "Type UTF-8 text into the focused window, including text that is not on the keyboard such as Chinese.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]},
        },
        {
            "name": "list_windows",
            "description": "List the open windows with title, class, geometry in screen pixels, and which one is active. On the labwc (Wayland) desktop x, y, width and height are null: Wayland does not tell other programs where windows are.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "wait",
            "description": "Wait for the screen instead of taking screenshots in a loop. until \"change\" returns as soon as the screen differs from the last screenshot (or, with since \"now\" or without a screenshot, from the screen when the call starts); until \"idle\" returns once the screen has not changed for idle_ms, e.g. after a page load. A blinking cursor or a clock does not count as a change. region watches part of the screen in screen pixels. The result says timed_out and changed; it holds a screenshot only with screenshot: true.",
            "inputSchema": {"type": "object", "properties": {
                "until": {"type": "string", "enum": ["change", "idle"]},
                "timeout_ms": {"type": "integer", "minimum": 1, "maximum": wait::MAX_TIMEOUT_MS, "default": wait::DEFAULT_TIMEOUT_MS},
                "idle_ms": {"type": "integer", "minimum": wait::MIN_IDLE_MS, "default": wait::DEFAULT_IDLE_MS, "description": "For until idle: quiet time, below timeout_ms"},
                "since": {"type": "string", "enum": ["screenshot", "now"], "default": "screenshot", "description": "For until change: what the screen is compared with"},
                "region": {"type": "object", "properties": {
                    "x": {"type": "integer", "minimum": 0},
                    "y": {"type": "integer", "minimum": 0},
                    "width": {"type": "integer", "minimum": 1},
                    "height": {"type": "integer", "minimum": 1},
                }, "required": ["x", "y", "width", "height"]},
                "screenshot": {"type": "boolean", "default": false},
                "max_width": {"type": "integer", "minimum": 1},
                "max_height": {"type": "integer", "minimum": 1},
            }, "required": ["until"]},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "exec",
            "description": format!("Run a shell command with sh -c as the desktop user, in their home, with the desktop's display, runtime directory and session bus. Returns the exit code, stdout and stderr, each cut after {} KiB. On timeout the command's process group is killed. Output of programs left running in the background is not waited for; start GUI programs with `prog >/dev/null 2>&1 &`.", exec::MAX_OUTPUT / 1024),
            "inputSchema": {"type": "object", "properties": {
                "command": {"type": "string"},
                "timeout_ms": {"type": "integer", "minimum": 1, "maximum": exec::MAX_TIMEOUT.as_millis() as u64, "default": exec::DEFAULT_TIMEOUT.as_millis() as u64},
            }, "required": ["command"]},
        },
        {
            "name": "read_file",
            "description": format!("Read a file in the desktop user's home; a relative path starts at the home. encoding text (UTF-8) or base64 for binary files. At most {} MiB.", homefs::MAX_FILE_BYTES >> 20),
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string"},
                "encoding": encoding_prop(),
            }, "required": ["path"]},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "write_file",
            "description": format!("Write a file in the desktop user's home, owned by that user; a relative path starts at the home. Missing directories are created and an existing file is replaced. content is text, or base64 with encoding base64. At most {} MiB.", homefs::MAX_FILE_BYTES >> 20),
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"},
                "encoding": encoding_prop(),
            }, "required": ["path", "content"]},
        },
        {
            "name": "clipboard_get",
            "description": "Read the desktop clipboard as text.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true},
        },
        {
            "name": "clipboard_set",
            "description": "Put text on the desktop clipboard, ready to paste with ctrl+v.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]},
        },
    ])
}

fn encoding_prop() -> Value {
    json!({"type": "string", "enum": ["text", "base64"], "default": "text"})
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn paused_error() -> Value {
    tool_error(format!(
        "{PAUSED}. Take a screenshot to see what they did, and try again after they resume."
    ))
}

fn tool_error(message: String) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": true})
}

/// Handle one JSON-RPC message. `None` means it was a notification or a
/// response and gets no reply (HTTP 202).
pub async fn handle(state: Arc<AppState>, body: &[u8]) -> Option<Value> {
    let msg: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, PARSE_ERROR, &e.to_string())),
    };
    let Some(obj) = msg.as_object() else {
        return Some(error(
            Value::Null,
            INVALID_REQUEST,
            "expected one JSON-RPC message",
        ));
    };
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        // A response from the client: nothing to do.
        return None;
    };
    let id = obj.get("id")?.clone();
    let params = obj.get("params").cloned().unwrap_or(json!({}));
    Some(match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "vncd", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Linux desktop in a container. Take a screenshot first, then act with screen pixel coordinates.",
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({"tools": tools()})),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(id, INVALID_PARAMS, "missing tool name"));
            };
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match call(state, name, args).await {
                Some(r) => result(id, r),
                None => error(id, INVALID_PARAMS, &format!("unknown tool {name:?}")),
            }
        }
        _ => error(
            id,
            METHOD_NOT_FOUND,
            &format!("method {method:?} not found"),
        ),
    })
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    tokio::task::spawn_blocking(f).await?
}

fn text(text: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": text.into()}]})
}

/// Parse the arguments of a tool.
fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, Value> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|e| tool_error(format!("invalid arguments: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecArgs {
    command: String,
    timeout_ms: Option<u64>,
}

async fn exec_tool(cfg: &Config, args: Value) -> Value {
    let a: ExecArgs = match parse(args) {
        Ok(a) => a,
        Err(e) => return e,
    };
    let timeout = match a.timeout_ms {
        None => exec::DEFAULT_TIMEOUT,
        Some(ms) if ms >= 1 && ms <= exec::MAX_TIMEOUT.as_millis() as u64 => {
            Duration::from_millis(ms)
        }
        Some(_) => {
            return tool_error(format!(
                "timeout_ms must be between 1 and {}",
                exec::MAX_TIMEOUT.as_millis()
            ));
        }
    };
    let spec = exec::command_spec(cfg, &a.command);
    match exec::run(&spec, timeout).await {
        Ok(o) => {
            let mut summary = match (o.timed_out, o.exit_code) {
                (true, _) => format!("timed out after {} ms, killed", timeout.as_millis()),
                (false, Some(c)) => format!("exit code {c}"),
                (false, None) => "exit code unknown".into(),
            };
            for (name, out, cut) in [
                ("stdout", &o.stdout, o.stdout_truncated),
                ("stderr", &o.stderr, o.stderr_truncated),
            ] {
                if out.is_empty() {
                    continue;
                }
                summary.push_str(&format!("\n--- {name} ---\n{out}"));
                if cut {
                    summary.push_str(&format!(
                        "\n[{name} cut after {} KiB]",
                        exec::MAX_OUTPUT / 1024
                    ));
                }
            }
            let mut r = text(summary);
            r["structuredContent"] = json!(o);
            if o.timed_out {
                r["isError"] = json!(true);
            }
            r
        }
        Err(e) => tool_error(format!("{e:#}")),
    }
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Encoding {
    #[default]
    Text,
    Base64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    path: String,
    #[serde(default)]
    encoding: Encoding,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteArgs {
    path: String,
    content: String,
    #[serde(default)]
    encoding: Encoding,
}

async fn read_file_tool(home: Home, args: Value) -> Value {
    let a: ReadArgs = match parse(args) {
        Ok(a) => a,
        Err(e) => return e,
    };
    let data = match blocking(move || home.read(&a.path)).await {
        Ok(d) => d,
        Err(e) => return tool_error(format!("{e:#}")),
    };
    match a.encoding {
        Encoding::Base64 => text(base64::engine::general_purpose::STANDARD.encode(&data)),
        Encoding::Text => match String::from_utf8(data) {
            Ok(s) => text(s),
            Err(_) => tool_error("the file is not UTF-8 text; read it with encoding base64".into()),
        },
    }
}

async fn write_file_tool(home: Home, args: Value) -> Value {
    let a: WriteArgs = match parse(args) {
        Ok(a) => a,
        Err(e) => return e,
    };
    let data = match a.encoding {
        Encoding::Text => a.content.into_bytes(),
        Encoding::Base64 => match base64::engine::general_purpose::STANDARD.decode(&a.content) {
            Ok(d) => d,
            Err(e) => return tool_error(format!("content is not base64: {e}")),
        },
    };
    let len = data.len();
    match blocking(move || home.write(&a.path, &data)).await {
        Ok(p) => text(format!("wrote {len} bytes to {}", p.display())),
        Err(e) => tool_error(format!("{e:#}")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipboardArgs {
    text: String,
}

fn clipboard_set_tool(hub: &ClipboardHub, args: Value) -> Value {
    let a: ClipboardArgs = match parse(args) {
        Ok(a) => a,
        Err(e) => return e,
    };
    if a.text.len() > clipboard::MAX_TEXT_BYTES {
        return tool_error(format!(
            "the text has {} bytes, more than the limit of {}",
            a.text.len(),
            clipboard::MAX_TEXT_BYTES
        ));
    }
    hub.set(&a.text, Origin::Agent);
    text("done")
}

/// Run a tool. `None` for an unknown tool.
async fn call(state: Arc<AppState>, name: &str, args: Value) -> Option<Value> {
    let agent: Arc<dyn Agent> = state.agent.clone();
    let gate: &dyn InputGate = state.as_ref();
    let recorder = state.recorder.clone();
    // Tools that change the desktop wait for the user to resume; reads
    // keep working.
    if gate.paused()
        && matches!(
            name,
            "click"
                | "move"
                | "drag"
                | "scroll"
                | "key"
                | "type"
                | "exec"
                | "write_file"
                | "clipboard_set"
        )
    {
        return Some(paused_error());
    }
    let (args, note) = match args {
        Value::Object(mut o) => {
            let note = o.remove("note");
            (
                Value::Object(o),
                note.and_then(|n| n.as_str().map(str::to_owned)),
            )
        }
        v => (v, None),
    };
    // Commands, files and the clipboard act on the desktop like input.
    if let Some(input) = record::tool_input(
        name,
        &args,
        note.as_deref(),
        recorder.text(),
        record::now_ms(),
    ) {
        recorder.agent_input(vec![input]).await;
    }
    match name {
        "exec" => Some(exec_tool(&state.cfg, args).await),
        "read_file" | "write_file" => {
            let home = match Home::for_desktop(&state.cfg) {
                Ok(h) => h,
                Err(e) => return Some(tool_error(format!("{e:#}"))),
            };
            Some(if name == "read_file" {
                read_file_tool(home, args).await
            } else {
                write_file_tool(home, args).await
            })
        }
        "clipboard_get" => Some(text(state.clipboard.current().to_string())),
        "clipboard_set" => Some(clipboard_set_tool(&state.clipboard, args)),
        "screenshot" => {
            let bounds: Bounds = match serde_json::from_value(args) {
                Ok(b) => b,
                Err(e) => return Some(tool_error(format!("invalid arguments: {e}"))),
            };
            Some(match blocking(move || agent.screenshot(bounds)).await {
                Ok(s) => {
                    wait::SEEN.remember(&s.thumb);
                    json!({"content": [
                        {
                            "type": "image",
                            "mimeType": "image/png",
                            "data": base64::engine::general_purpose::STANDARD.encode(&s.png),
                        },
                        {
                            "type": "text",
                            "text": format!("screen {}x{}, image {}x{}", s.screen_width, s.screen_height, s.width, s.height),
                        },
                    ]})
                }
                Err(e) => tool_error(format!("{e:#}")),
            })
        }
        "wait" => {
            let req = match wait::Request::parse(args) {
                Ok(r) => r,
                Err(e) => return Some(tool_error(format!("invalid arguments: {e}"))),
            };
            Some(
                match blocking(move || wait::run(agent.as_ref(), &wait::SEEN, &req)).await {
                    Ok(a) => {
                        let summary = a.summary();
                        let mut content =
                            vec![json!({"type": "text", "text": summary.to_string()})];
                        if let Some(s) = &a.shot {
                            content.push(json!({
                                "type": "image",
                                "mimeType": "image/png",
                                "data": base64::engine::general_purpose::STANDARD.encode(&s.png),
                            }));
                        }
                        json!({"content": content, "structuredContent": summary})
                    }
                    Err(e) => tool_error(format!("{e:#}")),
                },
            )
        }
        "list_windows" => Some(match blocking(move || agent.windows()).await {
            Ok(w) => {
                let text = serde_json::to_string_pretty(&w).unwrap_or_default();
                json!({"content": [{"type": "text", "text": text}], "structuredContent": w})
            }
            Err(e) => tool_error(format!("{e:#}")),
        }),
        "click" | "move" | "drag" | "scroll" | "key" | "type" => {
            let mut obj = match args {
                Value::Object(o) => o,
                Value::Null => Default::default(),
                _ => return Some(tool_error("arguments must be an object".into())),
            };
            obj.insert("type".into(), json!(name));
            let action: Action = match serde_json::from_value(Value::Object(obj)) {
                Ok(a) => a,
                Err(e) => return Some(tool_error(format!("invalid arguments: {e}"))),
            };
            let size = match blocking({
                let agent = agent.clone();
                move || agent.screen_size()
            })
            .await
            {
                Ok(s) => s,
                Err(e) => return Some(tool_error(format!("{e:#}"))),
            };
            let steps = match agent::plan(std::slice::from_ref(&action), size) {
                Ok(s) => s,
                Err(e) => return Some(tool_error(format!("{e:#}"))),
            };
            let done = action.clone();
            let inputs = record::agent_inputs(
                &[action],
                note.as_deref(),
                recorder.text(),
                record::now_ms(),
            );
            recorder.agent_input(inputs).await;
            Some(match blocking(move || agent.run(&steps)).await {
                Ok(()) => {
                    gate.acted(&[done]);
                    json!({"content": [{"type": "text", "text": "done"}]})
                }
                Err(e) => tool_error(format!("{e:#}")),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg_with_home(home: &std::path::Path) -> Config {
        let m: HashMap<String, String> = HashMap::new();
        let mut cfg = Config::from_lookup(|k| m.get(k).cloned()).unwrap();
        cfg.home = home.to_path_buf();
        cfg
    }

    fn text_of(v: &Value) -> &str {
        v["content"][0]["text"].as_str().unwrap()
    }

    #[test]
    fn new_tools_are_listed() {
        let tools = tools();
        let names: Vec<&str> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for n in [
            "exec",
            "read_file",
            "write_file",
            "clipboard_get",
            "clipboard_set",
        ] {
            assert!(names.contains(&n), "{n}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn exec_runs_in_the_home() {
        crate::procs::become_subreaper();
        crate::procs::start_reaper().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_with_home(dir.path());
        let r = exec_tool(&cfg, json!({"command": "pwd; echo e >&2; exit 2"})).await;
        let real = dir.path().canonicalize().unwrap();
        assert_eq!(r["structuredContent"]["exit_code"], 2);
        assert_eq!(
            r["structuredContent"]["stdout"],
            format!("{}\n", real.display())
        );
        assert_eq!(r["structuredContent"]["stderr"], "e\n");
        assert!(r.get("isError").is_none());
        assert!(text_of(&r).starts_with("exit code 2\n--- stdout ---\n"));

        let r = exec_tool(&cfg, json!({"command": "sleep 10", "timeout_ms": 200})).await;
        assert_eq!(r["isError"], true);
        assert_eq!(r["structuredContent"]["timed_out"], true);
        assert!(text_of(&r).starts_with("timed out after 200 ms"));

        for bad in [
            json!({"command": "true", "timeout_ms": 0}),
            json!({"command": "true", "timeout_ms": 600_001}),
            json!({}),
            json!({"command": "true", "shell": "bash"}),
        ] {
            assert_eq!(exec_tool(&cfg, bad.clone()).await["isError"], true, "{bad}");
        }
    }

    #[tokio::test]
    async fn file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let home = || Home::new(dir.path().to_path_buf(), None);
        let r = write_file_tool(
            home(),
            json!({"path": "a/b.bin", "content": "AAEC/w==", "encoding": "base64"}),
        )
        .await;
        assert!(r.get("isError").is_none(), "{r}");
        assert_eq!(
            std::fs::read(dir.path().join("a/b.bin")).unwrap(),
            [0, 1, 2, 255]
        );
        let r = read_file_tool(home(), json!({"path": "a/b.bin", "encoding": "base64"})).await;
        assert_eq!(text_of(&r), "AAEC/w==");
        let r = read_file_tool(home(), json!({"path": "a/b.bin"})).await;
        assert_eq!(r["isError"], true);
        assert!(text_of(&r).contains("base64"));

        write_file_tool(home(), json!({"path": "t.txt", "content": "中文\n"})).await;
        assert_eq!(
            text_of(&read_file_tool(home(), json!({"path": "t.txt"})).await),
            "中文\n"
        );

        let r = read_file_tool(home(), json!({"path": "/etc/passwd"})).await;
        assert_eq!(r["isError"], true);
        let r = write_file_tool(
            home(),
            json!({"path": "x", "content": "!!", "encoding": "base64"}),
        )
        .await;
        assert_eq!(r["isError"], true);
        let r = read_file_tool(home(), json!({"path": "t.txt", "encoding": "hex"})).await;
        assert_eq!(r["isError"], true);
    }

    #[test]
    fn clipboard_set_reaches_the_desktop_bridges() {
        let hub = ClipboardHub::new();
        let mut rx = hub.subscribe();
        let r = clipboard_set_tool(&hub, json!({"text": "你好"}));
        assert_eq!(text_of(&r), "done");
        let c = rx.try_recv().unwrap();
        assert_eq!(&*c.text, "你好");
        assert_eq!(c.origin, Origin::Agent);
        assert!(c.origin.is_remote());
        assert_eq!(&*hub.current(), "你好");

        let big = "a".repeat(clipboard::MAX_TEXT_BYTES + 1);
        assert_eq!(
            clipboard_set_tool(&hub, json!({"text": big}))["isError"],
            true
        );
        assert_eq!(clipboard_set_tool(&hub, json!({}))["isError"], true);
    }
}
