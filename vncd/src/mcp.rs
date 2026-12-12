//! MCP server over the Streamable HTTP transport, without sessions: one
//! JSON-RPC message per POST, answered with JSON.
//!
//! The tools wrap the same [`Agent`] calls as the HTTP API.

use std::sync::Arc;

use base64::Engine;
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

pub fn tools() -> Value {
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
    ])
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn tool_error(message: String) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": true})
}

/// Handle one JSON-RPC message. `None` means it was a notification or a
/// response and gets no reply (HTTP 202).
pub async fn handle(agent: Arc<dyn Agent>, gate: &dyn InputGate, body: &[u8]) -> Option<Value> {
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
            match call(agent, gate, name, args).await {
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

/// Run a tool. `None` for an unknown tool.
async fn call(
    agent: Arc<dyn Agent>,
    gate: &dyn InputGate,
    name: &str,
    args: Value,
) -> Option<Value> {
    match name {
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
            if gate.paused() {
                return Some(tool_error(format!(
                    "{PAUSED}. Take a screenshot to see what they did, and try again after they resume."
                )));
            }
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
            let done = action.clone();
            let run = move || {
                let steps = agent::plan(&[action], agent.screen_size()?)?;
                agent.run(&steps)
            };
            Some(match blocking(run).await {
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
