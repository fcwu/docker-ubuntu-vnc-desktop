//! What the agents did last and whether the person paused them, for the
//! web client's "Agent working" line and pointer.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde::Serialize;

use crate::agent::{Action, Button};

/// The answer to agent input while the person has paused the agents.
pub const PAUSED: &str = "Paused by the user";

/// Longest key chord kept in a summary.
const MAX_KEYS_CHARS: usize = 40;

/// One request's worth of agent input, as the web client shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The last action in words. Typed text is counted, never shown.
    pub text: String,
    /// Where the request left the pointer, when it moved it.
    pub pointer: Option<(i64, i64)>,
    /// The request pressed a mouse button.
    pub click: bool,
}

/// The last agent action in `/api/state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAction {
    pub seq: u64,
    pub text: String,
    pub x: Option<i64>,
    pub y: Option<i64>,
    pub click: bool,
    pub ago_ms: u64,
}

fn at(x: Option<i64>, y: Option<i64>) -> String {
    match (x, y) {
        (Some(x), Some(y)) => format!(" at {x}, {y}"),
        _ => String::new(),
    }
}

fn button_name(b: Button) -> &'static str {
    match b {
        Button::Left => "left",
        Button::Middle => "middle",
        Button::Right => "right",
    }
}

fn words(action: &Action) -> String {
    match action {
        Action::Move { x, y } => format!("Moved to {x}, {y}"),
        Action::Click {
            x,
            y,
            button,
            count,
        } => {
            let n = count.unwrap_or(1);
            let what = match (button, n) {
                (Button::Left, 2) => "Double-clicked".to_string(),
                (Button::Left, 1) => "Clicked".to_string(),
                (b, 1) => format!("{}-clicked", capitalize(button_name(*b))),
                (b, n) => format!("{}-clicked {n} times", capitalize(button_name(*b))),
            };
            what + &at(*x, *y)
        }
        Action::Down { button } => format!("Pressed the {} button", button_name(*button)),
        Action::Up { button } => format!("Released the {} button", button_name(*button)),
        Action::Drag { from, to, .. } => format!(
            "Dragged from {}, {} to {}, {}",
            from[0], from[1], to[0], to[1]
        ),
        Action::Scroll { x, y, dx, dy } => {
            let way = match (dx.signum(), dy.signum()) {
                (_, 1) => "Scrolled down",
                (_, -1) => "Scrolled up",
                (1, _) => "Scrolled right",
                (-1, _) => "Scrolled left",
                _ => "Scrolled",
            };
            way.to_string() + &at(*x, *y)
        }
        Action::Key { keys } => {
            let mut k: String = keys.chars().take(MAX_KEYS_CHARS).collect();
            if keys.chars().count() > MAX_KEYS_CHARS {
                k.push('…');
            }
            format!("Pressed {k}")
        }
        Action::Type { text } => match text.chars().count() {
            1 => "Typed 1 character".into(),
            n => format!("Typed {n} characters"),
        },
        Action::Wait { ms } => format!("Waited {ms} ms"),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// Summarize a request: the last action that is not a wait, where the
/// pointer ended up and whether a button was pressed. `None` for no actions.
pub fn describe(actions: &[Action]) -> Option<Summary> {
    let last = actions
        .iter()
        .rev()
        .find(|a| !matches!(a, Action::Wait { .. }))
        .or(actions.last())?;
    let mut pointer = None;
    let mut click = false;
    for a in actions {
        match a {
            Action::Move { x, y } => pointer = Some((*x, *y)),
            Action::Click { x, y, .. } => {
                click = true;
                if let (Some(x), Some(y)) = (x, y) {
                    pointer = Some((*x, *y));
                }
            }
            Action::Down { .. } => click = true,
            Action::Drag { to, .. } => {
                click = true;
                pointer = Some((to[0], to[1]));
            }
            Action::Scroll {
                x: Some(x),
                y: Some(y),
                ..
            } => pointer = Some((*x, *y)),
            _ => {}
        }
    }
    Some(Summary {
        text: words(last),
        pointer,
        click,
    })
}

#[derive(Default)]
struct Last {
    seq: u64,
    pointer: Option<(i64, i64)>,
    action: Option<(Summary, Instant)>,
}

/// Shared by every agent: one pause, one last action.
#[derive(Default)]
pub struct Activity {
    paused: AtomicBool,
    last: Mutex<Last>,
}

impl Activity {
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Set the pause; true when it changed.
    pub fn set_paused(&self, paused: bool) -> bool {
        self.paused.swap(paused, Ordering::SeqCst) != paused
    }

    /// Note a request that ran; true when it held any action.
    pub fn record(&self, actions: &[Action]) -> bool {
        let Some(s) = describe(actions) else {
            return false;
        };
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.seq += 1;
        if s.pointer.is_some() {
            last.pointer = s.pointer;
        }
        last.action = Some((s, Instant::now()));
        true
    }

    pub fn last(&self) -> Option<AgentAction> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let (s, when) = last.action.as_ref()?;
        Some(AgentAction {
            seq: last.seq,
            text: s.text.clone(),
            x: last.pointer.map(|p| p.0),
            y: last.pointer.map(|p| p.1),
            click: s.click,
            ago_ms: when.elapsed().as_millis() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Vec<Action> {
        serde_json::from_str(json).unwrap()
    }

    fn text(json: &str) -> String {
        describe(&parse(json)).unwrap().text
    }

    #[test]
    fn words_for_each_action() {
        assert_eq!(text(r#"[{"type":"move","x":1,"y":2}]"#), "Moved to 1, 2");
        assert_eq!(text(r#"[{"type":"click","x":5,"y":6}]"#), "Clicked at 5, 6");
        assert_eq!(text(r#"[{"type":"click"}]"#), "Clicked");
        assert_eq!(
            text(r#"[{"type":"click","x":5,"y":6,"count":2}]"#),
            "Double-clicked at 5, 6"
        );
        assert_eq!(
            text(r#"[{"type":"click","button":"right"}]"#),
            "Right-clicked"
        );
        assert_eq!(
            text(r#"[{"type":"click","button":"middle","count":3}]"#),
            "Middle-clicked 3 times"
        );
        assert_eq!(text(r#"[{"type":"down"}]"#), "Pressed the left button");
        assert_eq!(
            text(r#"[{"type":"up","button":"right"}]"#),
            "Released the right button"
        );
        assert_eq!(
            text(r#"[{"type":"drag","from":[1,2],"to":[3,4]}]"#),
            "Dragged from 1, 2 to 3, 4"
        );
        assert_eq!(
            text(r#"[{"type":"scroll","x":9,"y":8,"dy":3}]"#),
            "Scrolled down at 9, 8"
        );
        assert_eq!(text(r#"[{"type":"scroll","dx":-1}]"#), "Scrolled left");
        assert_eq!(
            text(r#"[{"type":"key","keys":"ctrl+shift+t"}]"#),
            "Pressed ctrl+shift+t"
        );
        assert_eq!(
            text(r#"[{"type":"type","text":"中"}]"#),
            "Typed 1 character"
        );
        assert_eq!(text(r#"[{"type":"wait","ms":100}]"#), "Waited 100 ms");
    }

    #[test]
    fn typed_text_is_never_shown() {
        let s = text(r#"[{"type":"type","text":"hunter2"}]"#);
        assert_eq!(s, "Typed 7 characters");
        assert!(!s.contains("hunter2"));
    }

    #[test]
    fn last_action_pointer_and_click() {
        let s = describe(&parse(
            r#"[{"type":"click","x":5,"y":6},{"type":"type","text":"ab"},{"type":"wait","ms":10}]"#,
        ))
        .unwrap();
        assert_eq!(s.text, "Typed 2 characters");
        assert_eq!(s.pointer, Some((5, 6)));
        assert!(s.click);
        let s = describe(&parse(r#"[{"type":"key","keys":"Return"}]"#)).unwrap();
        assert_eq!((s.pointer, s.click), (None, false));
        let s = describe(&parse(r#"[{"type":"drag","from":[1,2],"to":[3,4]}]"#)).unwrap();
        assert_eq!((s.pointer, s.click), (Some((3, 4)), true));
        assert_eq!(describe(&[]), None);
    }

    #[test]
    fn activity_keeps_the_pointer() {
        let a = Activity::default();
        assert_eq!(a.last(), None);
        assert!(!a.record(&[]));
        assert!(a.record(&parse(r#"[{"type":"move","x":10,"y":20}]"#)));
        assert!(a.record(&parse(r#"[{"type":"key","keys":"a"}]"#)));
        let l = a.last().unwrap();
        assert_eq!((l.seq, l.x, l.y, l.click), (2, Some(10), Some(20), false));
        assert_eq!(l.text, "Pressed a");
        assert!(!a.paused());
        assert!(a.set_paused(true));
        assert!(!a.set_paused(true));
        assert!(a.paused());
    }
}
