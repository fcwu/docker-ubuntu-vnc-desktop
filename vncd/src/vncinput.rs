//! Follow the bytes a VNC client sends after the handshake and report its
//! key and button input, for action recording.
//!
//! The bytes are only read, never changed. A message type this module does
//! not know ends the following of that connection.

use serde_json::{Map, Value, json};

use tracing::debug;

use crate::agent;
use crate::record::{Input, Who, typed};

/// Input in a client message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Key { sym: u32, down: bool },
    Pointer { mask: u8, x: u16, y: u16 },
}

/// Splits the client stream into messages.
#[derive(Debug, Default)]
pub struct Follower {
    /// ClientInit, the one byte after the security handshake, was seen.
    init: bool,
    /// An unknown message type was seen.
    lost: bool,
    /// Bytes of the message being read.
    buf: Vec<u8>,
    /// Bytes still to skip of a message that holds no input.
    skip: usize,
}

impl Follower {
    pub fn new() -> Self {
        Self::default()
    }

    /// False once the stream could not be followed.
    pub fn following(&self) -> bool {
        !self.lost
    }

    /// Feed bytes from the client; returns the input they complete.
    pub fn feed(&mut self, mut bytes: &[u8]) -> Vec<Event> {
        let mut out = Vec::new();
        while !bytes.is_empty() && !self.lost {
            if !self.init {
                self.init = true;
                bytes = &bytes[1..];
                continue;
            }
            if self.skip > 0 {
                let n = self.skip.min(bytes.len());
                self.skip -= n;
                bytes = &bytes[n..];
                continue;
            }
            self.buf.push(bytes[0]);
            bytes = &bytes[1..];
            match message_len(&self.buf) {
                Len::Unknown => {
                    debug!(
                        "vnc input: unknown client message {}, not followed",
                        self.buf[0]
                    );
                    self.lost = true;
                    self.buf.clear();
                }
                Len::Header => {}
                Len::Known(n) if self.buf.len() >= n => {
                    out.extend(event(&self.buf));
                    self.buf.clear();
                }
                Len::Known(n) if !matches!(self.buf[0], 4 | 5 | 255) => {
                    // Nothing to read in it: skip the rest unbuffered.
                    self.skip = n - self.buf.len();
                    self.buf.clear();
                }
                Len::Known(_) => {}
            }
        }
        out
    }
}

enum Len {
    /// More header bytes are needed to know the length.
    Header,
    Known(usize),
    Unknown,
}

/// Length of the client message starting `buf`.
fn message_len(buf: &[u8]) -> Len {
    let need = |n: usize| buf.len() < n;
    let u16_at = |i: usize| usize::from(u16::from_be_bytes([buf[i], buf[i + 1]]));
    match buf[0] {
        0 => Len::Known(20),
        2 if need(4) => Len::Header,
        2 => Len::Known(4 + 4 * u16_at(2)),
        3 => Len::Known(10),
        4 => Len::Known(8),
        5 => Len::Known(6),
        6 if need(8) => Len::Header,
        6 => {
            let n = i32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
            Len::Known(8 + n.unsigned_abs() as usize)
        }
        150 => Len::Known(10),
        248 if need(9) => Len::Header,
        248 => Len::Known(9 + usize::from(buf[8])),
        250 => Len::Known(4),
        251 if need(8) => Len::Header,
        251 => Len::Known(8 + 16 * usize::from(buf[6])),
        255 if need(2) => Len::Header,
        255 => match buf[1] {
            0 => Len::Known(12),
            1 => Len::Known(4),
            _ => Len::Unknown,
        },
        _ => Len::Unknown,
    }
}

/// The input in a complete message.
fn event(m: &[u8]) -> Option<Event> {
    let u32_at = |i: usize| u32::from_be_bytes([m[i], m[i + 1], m[i + 2], m[i + 3]]);
    match m[0] {
        4 => Some(Event::Key {
            sym: u32_at(4),
            down: m[1] != 0,
        }),
        5 => Some(Event::Pointer {
            mask: m[1],
            x: u16::from_be_bytes([m[2], m[3]]),
            y: u16::from_be_bytes([m[4], m[5]]),
        }),
        255 if m[1] == 0 => Some(Event::Key {
            sym: u32_at(4),
            down: u16::from_be_bytes([m[2], m[3]]) != 0,
        }),
        _ => None,
    }
}

/// Modifier keysyms: Shift, Control, Caps Lock, Shift Lock, Meta, Alt,
/// Super, Hyper, and ISO Level 3 Shift (AltGr).
fn is_modifier(sym: u32) -> bool {
    (0xffe1..=0xffee).contains(&sym) || sym == 0xfe03
}

/// How a held modifier is written in a chord.
fn chord_name(sym: u32) -> Option<&'static str> {
    match sym {
        0xffe3 | 0xffe4 => Some("ctrl"),
        0xffe7..=0xffea => Some("alt"),
        0xffe1 | 0xffe2 => Some("shift"),
        0xffeb | 0xffec => Some("super"),
        _ => None,
    }
}

/// The character a keysym types, if it types one.
fn keysym_char(sym: u32) -> Option<char> {
    match sym {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(sym),
        0x0100_0100..=0x0110_ffff => char::from_u32(sym - 0x0100_0000),
        _ => None,
    }
}

impl Translator {
    fn key_down(&mut self, sym: u32, time: u64) -> Option<Input> {
        if is_modifier(sym) {
            if !self.mods.contains(&sym) {
                self.mods.push(sym);
            }
            return None;
        }
        let held = |n: &str| self.mods.iter().any(|m| chord_name(*m) == Some(n));
        let c = keysym_char(sym);
        let is_chord = held("ctrl") || held("alt") || held("super");
        if !is_chord && let Some(c) = c {
            return Some(typed(Who::Person, &c.to_string(), self.text, time));
        }
        // Shift is part of the chord unless it only picked the character.
        let mut chord: Vec<&str> = ["ctrl", "alt", "shift", "super"]
            .into_iter()
            .filter(|n| held(n) && (*n != "shift" || c.is_none() || is_chord))
            .collect();
        let name = match c {
            Some(c) => c.to_lowercase().to_string(),
            None => agent::keysym_name(sym),
        };
        chord.push(&name);
        let mut what = Map::new();
        what.insert("action".into(), json!("key"));
        what.insert("keys".into(), json!(chord.join("+")));
        Some(Input {
            who: Who::Person,
            time,
            note: None,
            what,
        })
    }

    fn pointer(&mut self, mask: u8, x: u16, y: u16, time: u64) -> Option<Input> {
        let pressed = mask & !self.mask;
        self.mask = mask;
        let what: Value = if let Some(b) = [(0, "left"), (1, "middle"), (2, "right")]
            .iter()
            .find(|(bit, _)| pressed & (1 << bit) != 0)
            .map(|(_, b)| b)
        {
            json!({"action": "click", "x": x, "y": y, "button": b})
        } else {
            let (dx, dy) = match pressed {
                p if p & 8 != 0 => (0, -1),
                p if p & 16 != 0 => (0, 1),
                p if p & 32 != 0 => (-1, 0),
                p if p & 64 != 0 => (1, 0),
                _ => return None,
            };
            json!({"action": "scroll", "x": x, "y": y, "dx": dx, "dy": dy})
        };
        let Value::Object(what) = what else {
            return None;
        };
        Some(Input {
            who: Who::Person,
            time,
            note: None,
            what,
        })
    }
}

/// Turns client events into recorded inputs, keeping the held modifiers
/// and buttons.
#[derive(Debug, Default)]
pub struct Translator {
    mods: Vec<u32>,
    mask: u8,
    text: bool,
}

impl Translator {
    /// `text`: store typed text, else only its length.
    pub fn new(text: bool) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    pub fn input(&mut self, ev: Event, time: u64) -> Option<Input> {
        match ev {
            Event::Key { sym, down: true } => self.key_down(sym, time),
            Event::Key { sym, down: false } => {
                self.mods.retain(|m| *m != sym);
                None
            }
            Event::Pointer { mask, x, y } => self.pointer(mask, x, y, time),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(sym: u32, down: bool) -> Vec<u8> {
        let mut m = vec![4, u8::from(down), 0, 0];
        m.extend(sym.to_be_bytes());
        m
    }

    fn pointer(mask: u8, x: u16, y: u16) -> Vec<u8> {
        let mut m = vec![5, mask];
        m.extend(x.to_be_bytes());
        m.extend(y.to_be_bytes());
        m
    }

    #[test]
    fn follows_messages_split_anywhere() {
        let mut stream = vec![1u8]; // ClientInit
        stream.extend([2, 0, 0, 2, 0, 0, 0, 7, 0xff, 0xff, 0xff, 0x21]); // SetEncodings
        stream.extend([3, 0, 0, 0, 0, 0, 4, 0, 3, 0]); // FramebufferUpdateRequest
        stream.extend(pointer(1, 100, 200));
        stream.extend([6, 0, 0, 0, 0, 0, 0, 3, b'a', b'b', b'c']); // ClientCutText
        stream.extend([6, 0, 0, 0, 0xff, 0xff, 0xff, 0xfc, 1, 2, 3, 4]); // extended clipboard
        stream.extend([248, 0, 0, 0, 0, 0, 0, 0, 2, 9, 9]); // Fence
        stream.extend([251, 0, 0, 4, 0, 3, 1, 0]); // SetDesktopSize, one screen
        stream.extend([0u8; 16]);
        stream.extend([150, 1, 0, 0, 0, 0, 4, 0, 3, 0]); // EnableContinuousUpdates
        stream.extend([255, 0, 0, 1, 0, 0, 0xff, 0x0d, 0, 0, 0, 36]); // QEMU key
        stream.extend(key(0x61, true));
        let want = vec![
            Event::Pointer {
                mask: 1,
                x: 100,
                y: 200,
            },
            Event::Key {
                sym: 0xff0d,
                down: true,
            },
            Event::Key {
                sym: 0x61,
                down: true,
            },
        ];
        for chunk in [1, 2, 3, 7, stream.len()] {
            let mut f = Follower::new();
            let got: Vec<Event> = stream.chunks(chunk).flat_map(|c| f.feed(c)).collect();
            assert_eq!(got, want, "chunks of {chunk}");
            assert!(f.following());
        }
    }

    #[test]
    fn stops_at_an_unknown_type() {
        let mut f = Follower::new();
        let mut stream = vec![1u8, 99];
        stream.extend(key(0x61, true));
        assert_eq!(f.feed(&stream), vec![]);
        assert!(!f.following());
        assert_eq!(f.feed(&key(0x61, true)), vec![]);
    }

    fn what(i: &Input) -> Value {
        Value::Object(i.what.clone())
    }

    #[test]
    fn clicks_and_wheel() {
        let mut t = Translator::new(false);
        let p = |mask, x, y| Event::Pointer { mask, x, y };
        assert_eq!(t.input(p(0, 5, 5), 1), None, "motion is not input");
        let i = t.input(p(1, 10, 20), 1).unwrap();
        assert_eq!(i.who, Who::Person);
        assert_eq!(
            what(&i),
            json!({"action":"click","x":10,"y":20,"button":"left"})
        );
        assert_eq!(t.input(p(1, 30, 20), 1), None, "held");
        assert_eq!(t.input(p(0, 30, 20), 1), None, "release");
        let i = t.input(p(4, 1, 2), 1).unwrap();
        assert_eq!(what(&i)["button"], json!("right"));
        t.input(p(0, 1, 2), 1);
        let i = t.input(p(16, 1, 2), 1).unwrap();
        assert_eq!(
            what(&i),
            json!({"action":"scroll","x":1,"y":2,"dx":0,"dy":1})
        );
        t.input(p(0, 1, 2), 1);
        let i = t.input(p(8, 1, 2), 1).unwrap();
        assert_eq!(what(&i)["dy"], json!(-1));
    }

    #[test]
    fn keys_chords_and_text() {
        let mut t = Translator::new(false);
        let k = |sym, down| Event::Key { sym, down };
        let i = t.input(k(0x61, true), 1).unwrap();
        assert_eq!(what(&i), json!({"action":"type","chars":1}));
        assert_eq!(t.input(k(0x61, false), 1), None);
        let i = t.input(k(0xff0d, true), 1).unwrap();
        assert_eq!(what(&i), json!({"action":"key","keys":"Return"}));
        assert_eq!(t.input(k(0xffe3, true), 1), None, "a modifier alone");
        let i = t.input(k(0x6c, true), 1).unwrap();
        assert_eq!(what(&i), json!({"action":"key","keys":"ctrl+l"}));
        t.input(k(0xffe3, false), 1);
        // Shift only changes the character.
        t.input(k(0xffe1, true), 1);
        let i = t.input(k(0x41, true), 1).unwrap();
        assert_eq!(what(&i)["action"], json!("type"));
        t.input(k(0xffe1, false), 1);
        let i = t.input(k(0xffc2, true), 1).unwrap();
        assert_eq!(what(&i)["keys"], json!("F5"));

        let mut t = Translator::new(true);
        let i = t.input(k(0x0100_4e2d, true), 1).unwrap();
        assert_eq!(what(&i), json!({"action":"type","text":"中"}));
    }

    #[test]
    fn typed_input_shape() {
        let i = typed(Who::Person, "ab", false, 3);
        assert_eq!(
            i.what,
            Map::from_iter([
                ("action".to_string(), json!("type")),
                ("chars".to_string(), json!(2))
            ])
        );
        let _ = agent::char_keysym('a');
    }
}
