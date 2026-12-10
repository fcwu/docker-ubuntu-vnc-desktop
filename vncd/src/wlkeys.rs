//! Keymaps for the virtual keyboard of the labwc flavor.
//!
//! Every keysym a request needs gets a keycode of its own at level 1, so no
//! Shift is pressed for capitals and any Unicode character can be typed.
//! Named keys always sit on their usual evdev codes. Characters take their
//! US layout code when it is free, otherwise a code from [`POOL`]. The pool
//! holds only keys that type characters: Chromium drops a CJK character
//! whose keycode is `KEY_ESC`.

use std::collections::HashMap;
use std::fmt::Write;

/// evdev codes of named keys, by keysym.
const NAMED: &[(u32, u32)] = &[
    (0xff1b, 1),   // Escape
    (0xff08, 14),  // BackSpace
    (0xff09, 15),  // Tab
    (0xff0d, 28),  // Return
    (0xffe3, 29),  // Control_L
    (0xffe1, 42),  // Shift_L
    (0xffe2, 54),  // Shift_R
    (0xffe9, 56),  // Alt_L
    (0x0020, 57),  // space
    (0xffe5, 58),  // Caps_Lock
    (0xff7f, 69),  // Num_Lock
    (0xff14, 70),  // Scroll_Lock
    (0xff8d, 96),  // KP_Enter
    (0xffe4, 97),  // Control_R
    (0xff61, 99),  // Print
    (0xffea, 100), // Alt_R
    (0xff50, 102), // Home
    (0xff52, 103), // Up
    (0xff55, 104), // Prior
    (0xff51, 105), // Left
    (0xff53, 106), // Right
    (0xff57, 107), // End
    (0xff54, 108), // Down
    (0xff56, 109), // Next
    (0xff63, 110), // Insert
    (0xffff, 111), // Delete
    (0xff13, 119), // Pause
    (0xffeb, 125), // Super_L
    (0xffec, 126), // Super_R
    (0xff67, 127), // Menu
];

/// Keys that type characters on a US layout: 1 to =, q to ], a to `, and
/// \ to /.
pub const POOL: [u32; 47] = [
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, //
    16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, //
    30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, //
    43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53,
];

/// US layout rows in pool order, unshifted and shifted.
const US_PLAIN: &str = "1234567890-=qwertyuiop[]asdfghjkl;'`\\zxcvbnm,./";
const US_SHIFT: &str = "!@#$%^&*()_+QWERTYUIOP{}ASDFGHJKL:\"~|ZXCVBNM<>?";

/// The modifier bit a modifier keysym sets in the keymap of [`Page`]:
/// Shift, Control, Mod1 (Alt) or Mod4 (Super).
pub fn modifier_mask(sym: u32) -> u32 {
    match sym {
        0xffe1 | 0xffe2 => 1,
        0xffe3 | 0xffe4 => 4,
        0xffe9 | 0xffea => 8,
        0xffeb | 0xffec => 64,
        _ => 0,
    }
}

fn named(sym: u32) -> Option<u32> {
    if let Some(&(_, code)) = NAMED.iter().find(|(s, _)| *s == sym) {
        return Some(code);
    }
    // F1..F10, F11, F12, F13..F24
    match sym {
        0xffbe..=0xffc7 => Some(59 + sym - 0xffbe),
        0xffc8 => Some(87),
        0xffc9 => Some(88),
        0xffca..=0xffd5 => Some(183 + sym - 0xffca),
        _ => None,
    }
}

/// The US layout code of a character keysym.
fn natural(sym: u32) -> Option<u32> {
    let c = char::from_u32(sym).filter(|c| c.is_ascii())?;
    US_PLAIN
        .chars()
        .position(|p| p == c)
        .or_else(|| US_SHIFT.chars().position(|p| p == c))
        .map(|i| POOL[i])
}

/// One keymap: keysym to evdev code.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Page {
    codes: HashMap<u32, u32>,
}

impl Page {
    /// A keymap with every named key and as many of the character keysyms
    /// in `syms`, in order, as fit. Returns it with the number of leading
    /// keysyms of `syms` that it holds.
    pub fn build(syms: &[u32]) -> (Self, usize) {
        let mut codes: HashMap<u32, u32> = HashMap::new();
        for &(sym, code) in NAMED {
            codes.insert(sym, code);
        }
        for f in 0xffbe..=0xffd5 {
            codes.insert(f, named(f).expect("function key"));
        }
        let mut used: Vec<u32> = Vec::new();
        let mut taken = 0;
        for &sym in syms {
            if let std::collections::hash_map::Entry::Vacant(e) = codes.entry(sym) {
                let code = natural(sym)
                    .filter(|c| !used.contains(c))
                    .or_else(|| POOL.iter().copied().find(|c| !used.contains(c)));
                let Some(code) = code else { break };
                used.push(code);
                e.insert(code);
            }
            taken += 1;
        }
        (Self { codes }, taken)
    }

    pub fn code(&self, sym: u32) -> Option<u32> {
        self.codes.get(&sym).copied()
    }

    /// The keymap in XKB text format, NUL-terminated as the virtual
    /// keyboard protocol expects.
    pub fn keymap(&self) -> String {
        let mut by_code: Vec<(u32, u32)> = self.codes.iter().map(|(&s, &c)| (c, s)).collect();
        by_code.sort();
        let mut s =
            String::from("xkb_keymap {\nxkb_keycodes \"vncd\" {\nminimum = 8;\nmaximum = 255;\n");
        for (code, _) in &by_code {
            let _ = writeln!(s, "<K{code}> = {};", code + 8);
        }
        s.push_str("};\nxkb_types \"vncd\" { include \"complete\" };\n");
        s.push_str("xkb_compat \"vncd\" { include \"complete\" };\n");
        s.push_str("xkb_symbols \"vncd\" {\n");
        for (code, sym) in &by_code {
            let _ = writeln!(s, "key <K{code}> {{ [ 0x{sym:x} ] }};");
        }
        for (modifier, syms) in [
            ("Shift", &[0xffe1, 0xffe2][..]),
            ("Lock", &[0xffe5]),
            ("Control", &[0xffe3, 0xffe4]),
            ("Mod1", &[0xffe9, 0xffea]),
            ("Mod2", &[0xff7f]),
            ("Mod4", &[0xffeb, 0xffec]),
        ] {
            let keys: Vec<String> = syms
                .iter()
                .map(|s| format!("<K{}>", self.codes[s]))
                .collect();
            let _ = writeln!(s, "modifier_map {modifier} {{ {} }};", keys.join(", "));
        }
        s.push_str("};\n};\n\0");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ESC: u32 = 1;

    fn sym(c: char) -> u32 {
        crate::agent::char_keysym(c).unwrap()
    }

    #[test]
    fn named_keys_on_their_codes() {
        let (p, _) = Page::build(&[]);
        assert_eq!(p.code(0xff0d), Some(28)); // Return
        assert_eq!(p.code(0xffe3), Some(29)); // Control_L
        assert_eq!(p.code(0xffbe), Some(59)); // F1
        assert_eq!(p.code(0xffc9), Some(88)); // F12
        assert_eq!(p.code(0xffd5), Some(194)); // F24
        assert_eq!(p.code(sym(' ')), Some(57));
    }

    #[test]
    fn latin_letters_on_their_us_codes() {
        let (p, n) = Page::build(&[sym('c'), sym('a')]);
        assert_eq!(n, 2);
        assert_eq!(p.code(sym('a')), Some(30));
        assert_eq!(p.code(sym('c')), Some(46));
    }

    #[test]
    fn capital_and_small_letter_get_different_codes() {
        let (p, _) = Page::build(&[sym('a'), sym('A'), sym('!')]);
        assert_eq!(p.code(sym('a')), Some(30));
        let big = p.code(sym('A')).unwrap();
        assert_ne!(big, 30);
        assert!(POOL.contains(&big));
        assert!(POOL.contains(&p.code(sym('!')).unwrap()));
    }

    #[test]
    fn chinese_never_on_a_special_key() {
        let text: Vec<u32> = "中文測試aA".chars().map(sym).collect();
        let (p, n) = Page::build(&text);
        assert_eq!(n, text.len());
        for s in &text {
            let c = p.code(*s).unwrap();
            assert_ne!(c, ESC);
            assert!(POOL.contains(&c), "{s:x} on {c}");
        }
    }

    #[test]
    fn codes_are_unique() {
        let text: Vec<u32> = "中a文A1!".chars().map(sym).collect();
        let (p, _) = Page::build(&text);
        let mut codes: Vec<u32> = p.codes.values().copied().collect();
        let len = codes.len();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), len);
    }

    #[test]
    fn long_text_spans_pages() {
        let text: Vec<u32> = (0..60).map(|i| 0x0100_4e00 + i).collect();
        let (first, n) = Page::build(&text);
        assert_eq!(n, POOL.len());
        assert!(first.code(text[n - 1]).is_some());
        assert_eq!(first.code(text[n]), None);
        let (second, m) = Page::build(&text[n..]);
        assert_eq!(m, 60 - POOL.len());
        assert!(second.code(text[59]).is_some());
    }

    #[test]
    fn repeated_characters_take_one_code() {
        let text: Vec<u32> = std::iter::repeat_n(sym('中'), 100).collect();
        assert_eq!(Page::build(&text).1, 100);
    }

    #[test]
    fn modifier_bits_match_the_modifier_map() {
        assert_eq!(modifier_mask(0xffe3), 4); // Control_L
        assert_eq!(modifier_mask(0xffe2), 1); // Shift_R
        assert_eq!(modifier_mask(0xffe9), 8); // Alt_L
        assert_eq!(modifier_mask(0xffeb), 64); // Super_L
        assert_eq!(modifier_mask(sym('a')), 0);
    }

    #[test]
    fn keymap_text() {
        let (p, _) = Page::build(&[sym('中')]);
        let k = p.keymap();
        assert!(k.ends_with("};\n\0"));
        assert!(k.contains("<K2> = 10;"));
        assert!(k.contains("key <K2> { [ 0x1004e2d ] };"));
        assert!(k.contains("modifier_map Control { <K29>, <K97> };"));
    }
}
