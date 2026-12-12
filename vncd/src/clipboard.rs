//! Clipboard text shared between browsers (`/api/clipboard`) and the X
//! desktop (see `xclip`).
//!
//! x11vnc only carries Latin-1 cut text and drops text that noVNC sends
//! through the Extended Clipboard extension, so the web client uses this
//! side channel instead of RFB.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;
use tokio::sync::broadcast;
use tracing::warn;

/// Larger text is ignored in both directions.
pub const MAX_TEXT_BYTES: usize = 1 << 20;

/// Where a change came from: a browser connection, an agent through MCP
/// or the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Browser(u64),
    Agent,
    Desktop,
}

impl Origin {
    /// Text from outside the desktop, which the bridges put on it.
    pub fn is_remote(self) -> bool {
        matches!(self, Self::Browser(_) | Self::Agent)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub text: Arc<str>,
    pub origin: Origin,
}

pub struct ClipboardHub {
    current: Mutex<Arc<str>>,
    tx: broadcast::Sender<Change>,
    next_client: AtomicU64,
}

impl Default for ClipboardHub {
    fn default() -> Self {
        let (tx, _) = broadcast::channel(16);
        Self {
            current: Mutex::new(Arc::from("")),
            tx,
            next_client: AtomicU64::new(1),
        }
    }
}

impl ClipboardHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// The latest text from either side.
    pub fn current(&self) -> Arc<str> {
        self.current.lock().unwrap().clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Change> {
        self.tx.subscribe()
    }

    /// A fresh id for a browser connection.
    pub fn new_client(&self) -> u64 {
        self.next_client.fetch_add(1, Ordering::Relaxed)
    }

    /// Store `text` and tell every subscriber. Returns false when the
    /// text is too large or unchanged.
    pub fn set(&self, text: &str, origin: Origin) -> bool {
        if text.len() > MAX_TEXT_BYTES {
            warn!(
                "clipboard: ignoring {} bytes from {origin:?}, limit is {MAX_TEXT_BYTES}",
                text.len()
            );
            return false;
        }
        let text: Arc<str> = {
            let mut cur = self.current.lock().unwrap();
            if **cur == *text {
                return false;
            }
            *cur = Arc::from(text);
            cur.clone()
        };
        let _ = self.tx.send(Change { text, origin });
        true
    }
}

#[derive(Deserialize)]
struct ClientMessage {
    text: String,
}

/// Parse a browser message `{"text": "..."}`. Malformed or oversized
/// messages give `None`.
pub fn parse_client_message(msg: &str) -> Option<String> {
    let m: ClientMessage = serde_json::from_str(msg).ok()?;
    (m.text.len() <= MAX_TEXT_BYTES).then_some(m.text)
}

/// The server message for `text`; `initial` marks the text sent on connect.
pub fn server_message(text: &str, initial: bool) -> String {
    serde_json::json!({ "text": text, "initial": initial }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_empty() {
        let hub = ClipboardHub::new();
        assert_eq!(&*hub.current(), "");
    }

    #[test]
    fn set_broadcasts_with_origin() {
        let hub = ClipboardHub::new();
        let mut rx = hub.subscribe();
        assert!(hub.set("中文 hello", Origin::Browser(7)));
        assert_eq!(&*hub.current(), "中文 hello");
        let c = rx.try_recv().unwrap();
        assert_eq!(&*c.text, "中文 hello");
        assert_eq!(c.origin, Origin::Browser(7));

        assert!(hub.set("桌面", Origin::Desktop));
        assert_eq!(rx.try_recv().unwrap().origin, Origin::Desktop);
    }

    #[test]
    fn unchanged_text_is_not_broadcast() {
        let hub = ClipboardHub::new();
        assert!(hub.set("same", Origin::Desktop));
        let mut rx = hub.subscribe();
        assert!(!hub.set("same", Origin::Browser(1)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn oversized_text_is_ignored() {
        let hub = ClipboardHub::new();
        let mut rx = hub.subscribe();
        let big = "a".repeat(MAX_TEXT_BYTES + 1);
        assert!(!hub.set(&big, Origin::Browser(1)));
        assert_eq!(&*hub.current(), "");
        assert!(rx.try_recv().is_err());
        assert!(hub.set(&"a".repeat(MAX_TEXT_BYTES), Origin::Browser(1)));
    }

    #[test]
    fn client_ids_are_unique() {
        let hub = ClipboardHub::new();
        assert_ne!(hub.new_client(), hub.new_client());
    }

    #[test]
    fn client_messages() {
        assert_eq!(
            parse_client_message(r#"{"text":"你好\n"}"#).as_deref(),
            Some("你好\n")
        );
        assert_eq!(parse_client_message("not json"), None);
        assert_eq!(parse_client_message(r#"{"other":1}"#), None);
        assert_eq!(parse_client_message(r#"{"text":5}"#), None);
        let big = server_message(&"a".repeat(MAX_TEXT_BYTES + 1), false);
        assert_eq!(parse_client_message(&big), None);
    }

    #[test]
    fn server_messages() {
        let v: serde_json::Value = serde_json::from_str(&server_message("中\"文", true)).unwrap();
        assert_eq!(v, serde_json::json!({"text": "中\"文", "initial": true}));
    }
}
