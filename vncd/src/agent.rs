//! Agent API model: input actions, key names and screenshot encoding.
//!
//! Everything here is independent of X so it can be tested without a
//! display. [`crate::xagent`] performs the plans on `:1`,
//! [`crate::wlagent`] on labwc.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::settle::Thumb;

pub const MAX_ACTIONS: usize = 100;
pub const MAX_TEXT_CHARS: usize = 10_000;
pub const MAX_WAIT: Duration = Duration::from_secs(10);
pub const MAX_CLICKS: u32 = 3;
pub const MAX_SCROLL: i32 = 50;

/// Desktop access for agents. The methods block and are called from
/// `spawn_blocking`.
pub trait Agent: Send + Sync + 'static {
    fn screen_size(&self) -> Result<(u32, u32)>;
    /// The whole screen now, as packed RGB.
    fn picture(&self) -> Result<Picture>;
    fn run(&self, steps: &[Step]) -> Result<()>;
    fn windows(&self) -> Result<WindowList>;

    /// Pictures of the screen as it changes, for `wait`. The watch has
    /// its own connection and holds no lock that input needs.
    fn watch(&self) -> Result<Box<dyn Watch>>;

    fn screenshot(&self, max: Bounds) -> Result<Screenshot> {
        let p = self.picture()?;
        Screenshot::from_rgb(&p.rgb, p.width, p.height, max)
    }

    /// Type text the user composed with an input method (`/api/type`).
    fn type_text(&self, syms: Vec<u32>, _text: &str) -> Result<()> {
        self.run(&[Step::Text(syms)])
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct Bounds {
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
}

pub struct Screenshot {
    pub screen_width: u32,
    pub screen_height: u32,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
    /// The whole screen, for comparing with later pictures.
    pub thumb: Thumb,
}

impl Screenshot {
    /// PNG of a `w`x`h` RGB screen, scaled down to fit `max`.
    pub fn from_rgb(rgb: &[u8], w: u32, h: u32, max: Bounds) -> Result<Self> {
        let thumb = Thumb::from_rgb(rgb, w, h);
        let (nw, nh) = fit(w, h, max);
        let scaled = scale_rgb(rgb, w, h, nw, nh);
        Ok(Self {
            screen_width: w,
            screen_height: h,
            width: nw,
            height: nh,
            png: encode_png(&scaled, nw, nh)?,
            thumb,
        })
    }
}

/// The whole screen as packed RGB.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The screen as it changes. `next` returns the current picture on the
/// first call; afterwards a picture once the display reported a change,
/// or `None` at `deadline`. A picture is a hint that something may have
/// changed, not that it did: [`crate::settle`] decides.
pub trait Watch: Send {
    fn next(&mut self, deadline: Instant) -> Result<Option<Picture>>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Window {
    pub id: u32,
    pub title: String,
    pub class: String,
    /// Geometry in screen pixels; `None` in the labwc flavor, whose
    /// foreign-toplevel protocol does not tell it.
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowList {
    pub active: Option<u32>,
    pub windows: Vec<Window>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Middle,
    Right,
}

impl Button {
    pub fn x_button(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Middle => 2,
            Self::Right => 3,
        }
    }
}

/// One action of `POST /api/input`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    Move {
        x: i64,
        y: i64,
    },
    Click {
        x: Option<i64>,
        y: Option<i64>,
        #[serde(default)]
        button: Button,
        count: Option<u32>,
    },
    Down {
        #[serde(default)]
        button: Button,
    },
    Up {
        #[serde(default)]
        button: Button,
    },
    Drag {
        from: [i64; 2],
        to: [i64; 2],
        #[serde(default)]
        button: Button,
    },
    Scroll {
        x: Option<i64>,
        y: Option<i64>,
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
    },
    Key {
        keys: String,
    },
    Type {
        text: String,
    },
    Wait {
        ms: u64,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputRequest {
    pub actions: Vec<Action>,
    /// Why the agent acts, for the action log.
    pub note: Option<String>,
}

/// A low-level step for the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Motion(i16, i16),
    Button(u8, bool),
    /// Press the keysyms in order, then release them in reverse.
    Chord(Vec<u32>),
    /// Type text character by character.
    Text(Vec<u32>),
    Sleep(Duration),
}

/// Pause between the press and the release of a drag, so applications see
/// the pointer move with the button held.
const DRAG_PAUSE: Duration = Duration::from_millis(50);
/// A drag moves in steps of about this many pixels, with at least
/// `DRAG_MIN_STEPS` and at most `DRAG_MAX_STEPS` motions.
const DRAG_STEP_PIXELS: f64 = 20.0;
const DRAG_MIN_STEPS: i64 = 8;
const DRAG_MAX_STEPS: i64 = 50;
const DRAG_STEP_PAUSE: Duration = Duration::from_millis(10);

/// Validate `actions` against a screen of `size` and turn them into steps.
/// Nothing is performed unless the whole list is valid.
pub fn plan(actions: &[Action], size: (u32, u32)) -> Result<Vec<Step>> {
    if actions.len() > MAX_ACTIONS {
        bail!("at most {MAX_ACTIONS} actions per request");
    }
    let chars: usize = actions
        .iter()
        .map(|a| match a {
            Action::Type { text } => text.chars().count(),
            _ => 0,
        })
        .sum();
    if chars > MAX_TEXT_CHARS {
        bail!("at most {MAX_TEXT_CHARS} characters of text per request");
    }
    let point = |x: i64, y: i64| -> Result<Step> {
        let (w, h) = size;
        if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
            bail!("point ({x}, {y}) is outside the {w}x{h} screen");
        }
        Ok(Step::Motion(x as i16, y as i16))
    };
    let optional_point = |x: Option<i64>, y: Option<i64>| -> Result<Option<Step>> {
        match (x, y) {
            (Some(x), Some(y)) => point(x, y).map(Some),
            (None, None) => Ok(None),
            _ => bail!("give both x and y, or neither"),
        }
    };
    let mut steps = Vec::new();
    for (i, a) in actions.iter().enumerate() {
        let at = |e: anyhow::Error| e.context(format!("action {}", i + 1));
        match a {
            Action::Move { x, y } => steps.push(point(*x, *y).map_err(at)?),
            Action::Click {
                x,
                y,
                button,
                count,
            } => {
                steps.extend(optional_point(*x, *y).map_err(at)?);
                let n = count.unwrap_or(1);
                if n == 0 || n > MAX_CLICKS {
                    return Err(at(anyhow::anyhow!("count must be 1 to {MAX_CLICKS}")));
                }
                for _ in 0..n {
                    steps.push(Step::Button(button.x_button(), true));
                    steps.push(Step::Button(button.x_button(), false));
                }
            }
            Action::Down { button } => steps.push(Step::Button(button.x_button(), true)),
            Action::Up { button } => steps.push(Step::Button(button.x_button(), false)),
            Action::Drag { from, to, button } => {
                let a = point(from[0], from[1]).map_err(at)?;
                point(to[0], to[1]).map_err(at)?;
                steps.extend([
                    a,
                    Step::Button(button.x_button(), true),
                    Step::Sleep(DRAG_PAUSE),
                ]);
                // Window managers and toolkits start a drag only after a few
                // motions with the button held, so walk along the line.
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let dist = ((dx * dx + dy * dy) as f64).sqrt();
                let n =
                    ((dist / DRAG_STEP_PIXELS).ceil() as i64).clamp(DRAG_MIN_STEPS, DRAG_MAX_STEPS);
                for i in 1..=n {
                    let x = from[0] + dx * i / n;
                    let y = from[1] + dy * i / n;
                    steps.push(Step::Motion(x as i16, y as i16));
                    steps.push(Step::Sleep(DRAG_STEP_PAUSE));
                }
                steps.extend([
                    Step::Sleep(DRAG_PAUSE),
                    Step::Button(button.x_button(), false),
                ]);
            }
            Action::Scroll { x, y, dx, dy } => {
                steps.extend(optional_point(*x, *y).map_err(at)?);
                if dx.abs() > MAX_SCROLL || dy.abs() > MAX_SCROLL {
                    return Err(at(anyhow::anyhow!(
                        "scroll at most {MAX_SCROLL} clicks per axis"
                    )));
                }
                // X buttons 4/5 scroll up/down, 6/7 left/right.
                let wheel = |n: i32, neg: u8, pos: u8, steps: &mut Vec<Step>| {
                    let b = if n < 0 { neg } else { pos };
                    for _ in 0..n.unsigned_abs() {
                        steps.push(Step::Button(b, true));
                        steps.push(Step::Button(b, false));
                    }
                };
                wheel(*dy, 4, 5, &mut steps);
                wheel(*dx, 6, 7, &mut steps);
            }
            Action::Key { keys } => steps.push(Step::Chord(parse_keys(keys).map_err(at)?)),
            Action::Type { text } => {
                let syms = text
                    .chars()
                    .map(char_keysym)
                    .collect::<Result<Vec<_>>>()
                    .map_err(at)?;
                if !syms.is_empty() {
                    steps.push(Step::Text(syms));
                }
            }
            Action::Wait { ms } => {
                let d = Duration::from_millis(*ms);
                if d > MAX_WAIT {
                    return Err(at(anyhow::anyhow!(
                        "wait at most {} ms",
                        MAX_WAIT.as_millis()
                    )));
                }
                steps.push(Step::Sleep(d));
            }
        }
    }
    Ok(steps)
}

/// Keysym typed for a character: Latin-1 maps directly, everything else
/// to the Unicode keysym range.
pub fn char_keysym(c: char) -> Result<u32> {
    let cp = u32::from(c);
    Ok(match c {
        '\n' | '\r' => 0xff0d,
        '\t' => 0xff09,
        ' '..='~' | '\u{a0}'..='\u{ff}' => cp,
        c if c.is_control() => bail!("cannot type control character U+{cp:04X}"),
        _ => 0x0100_0000 + cp,
    })
}

/// Named keys in xdotool spelling, matched case-insensitively, plus
/// common aliases.
const KEY_NAMES: &[(&str, u32)] = &[
    ("ctrl", 0xffe3),
    ("control", 0xffe3),
    ("control_l", 0xffe3),
    ("control_r", 0xffe4),
    ("shift", 0xffe1),
    ("shift_l", 0xffe1),
    ("shift_r", 0xffe2),
    ("alt", 0xffe9),
    ("alt_l", 0xffe9),
    ("alt_r", 0xffea),
    ("super", 0xffeb),
    ("super_l", 0xffeb),
    ("super_r", 0xffec),
    ("win", 0xffeb),
    ("cmd", 0xffeb),
    ("meta", 0xffeb),
    ("return", 0xff0d),
    ("enter", 0xff0d),
    ("kp_enter", 0xff8d),
    ("tab", 0xff09),
    ("escape", 0xff1b),
    ("esc", 0xff1b),
    ("backspace", 0xff08),
    ("delete", 0xffff),
    ("del", 0xffff),
    ("insert", 0xff63),
    ("home", 0xff50),
    ("end", 0xff57),
    ("left", 0xff51),
    ("up", 0xff52),
    ("right", 0xff53),
    ("down", 0xff54),
    ("page_up", 0xff55),
    ("pageup", 0xff55),
    ("prior", 0xff55),
    ("page_down", 0xff56),
    ("pagedown", 0xff56),
    ("next", 0xff56),
    ("space", 0x20),
    ("plus", 0x2b),
    ("minus", 0x2d),
    ("equal", 0x3d),
    ("comma", 0x2c),
    ("period", 0x2e),
    ("slash", 0x2f),
    ("backslash", 0x5c),
    ("semicolon", 0x3b),
    ("apostrophe", 0x27),
    ("grave", 0x60),
    ("bracketleft", 0x5b),
    ("bracketright", 0x5d),
    ("menu", 0xff67),
    ("print", 0xff61),
    ("pause", 0xff13),
    ("caps_lock", 0xffe5),
    ("num_lock", 0xff7f),
    ("scroll_lock", 0xff14),
];

/// Name of a keysym in xdotool style, such as `Return` or `F5`, for the
/// action log. Unnamed keysyms are written in hex.
pub fn keysym_name(sym: u32) -> String {
    if (0xffbe..0xffbe + 24).contains(&sym) {
        return format!("F{}", sym - 0xffbe + 1);
    }
    match KEY_NAMES.iter().find(|(_, s)| *s == sym) {
        Some((n, _)) => {
            let mut c = n.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        }
        None => format!("0x{sym:x}"),
    }
}

/// Parse a key or chord such as `Return`, `ctrl+shift+t` or `super`.
pub fn parse_keys(keys: &str) -> Result<Vec<u32>> {
    let keys = keys.trim();
    if keys.is_empty() {
        bail!("keys is empty");
    }
    // A lone `+` is the plus key, not a separator.
    if keys == "+" {
        return Ok(vec![0x2b]);
    }
    keys.split('+')
        .map(|name| {
            let name = name.trim();
            let lower = name.to_ascii_lowercase();
            if let Some(&(_, sym)) = KEY_NAMES.iter().find(|(n, _)| *n == lower) {
                return Ok(sym);
            }
            if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u32>().ok())
                && (1..=24).contains(&n)
            {
                return Ok(0xffbe + n - 1);
            }
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => char_keysym(c),
                _ => bail!("unknown key {name:?}"),
            }
        })
        .collect()
}

/// Size that fits `w`x`h` into `bounds`, keeping the aspect ratio and
/// never scaling up.
pub fn fit(w: u32, h: u32, bounds: Bounds) -> (u32, u32) {
    let sx = bounds
        .max_width
        .map_or(1.0, |m| f64::from(m) / f64::from(w));
    let sy = bounds
        .max_height
        .map_or(1.0, |m| f64::from(m) / f64::from(h));
    let s = sx.min(sy).min(1.0);
    if s >= 1.0 {
        return (w, h);
    }
    let scale = |v: u32| ((f64::from(v) * s).round() as u32).max(1);
    (scale(w), scale(h))
}

/// Pixel layout of an X `ZPixmap` image.
#[derive(Debug, Clone, Copy)]
pub struct PixelFormat {
    pub bits_per_pixel: u8,
    pub msb_first: bool,
    pub red_mask: u32,
    pub green_mask: u32,
    pub blue_mask: u32,
}

/// Convert a `ZPixmap` with rows of `stride` bytes to packed RGB.
pub fn to_rgb(data: &[u8], w: u32, h: u32, stride: usize, f: PixelFormat) -> Result<Vec<u8>> {
    let bpp = match f.bits_per_pixel {
        16 => 2,
        24 => 3,
        32 => 4,
        b => bail!("unsupported {b} bits per pixel"),
    };
    let (w, h) = (w as usize, h as usize);
    if stride < w * bpp || data.len() < stride * h.saturating_sub(1) + w * bpp {
        bail!("image data is too short");
    }
    let channel = |px: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 0;
        }
        let v = (px & mask) >> mask.trailing_zeros();
        let max = mask >> mask.trailing_zeros();
        ((v * 255 + max / 2) / max) as u8
    };
    let mut out = Vec::with_capacity(w * h * 3);
    for row in 0..h {
        let line = &data[row * stride..];
        for col in 0..w {
            let b = &line[col * bpp..col * bpp + bpp];
            let mut px = 0u32;
            for i in 0..bpp {
                let byte = if f.msb_first { b[i] } else { b[bpp - 1 - i] };
                px = (px << 8) | u32::from(byte);
            }
            out.extend([
                channel(px, f.red_mask),
                channel(px, f.green_mask),
                channel(px, f.blue_mask),
            ]);
        }
    }
    Ok(out)
}

/// Scale packed RGB down to `nw`x`nh` with a box filter.
pub fn scale_rgb(rgb: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    if (nw, nh) == (w, h) {
        return rgb.to_vec();
    }
    let (w, h, nw, nh) = (w as usize, h as usize, nw as usize, nh as usize);
    let mut out = Vec::with_capacity(nw * nh * 3);
    for oy in 0..nh {
        let y0 = oy * h / nh;
        let y1 = ((oy + 1) * h / nh).max(y0 + 1);
        for ox in 0..nw {
            let x0 = ox * w / nw;
            let x1 = ((ox + 1) * w / nw).max(x0 + 1);
            let mut sum = [0usize; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = (y * w + x) * 3;
                    for c in 0..3 {
                        sum[c] += usize::from(rgb[p + c]);
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

pub fn encode_png(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut enc = png::Encoder::new(&mut buf, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgb)?;
    writer.finish()?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(json: &str) -> Vec<Action> {
        serde_json::from_str::<InputRequest>(json).unwrap().actions
    }

    #[test]
    fn plans_actions() {
        let a = actions(
            r#"{"actions":[
                {"type":"click","x":10,"y":20},
                {"type":"click","button":"right","count":2},
                {"type":"scroll","dy":-2,"dx":1},
                {"type":"key","keys":"ctrl+l"},
                {"type":"type","text":"a中"},
                {"type":"wait","ms":5}
            ]}"#,
        );
        let s = plan(&a, (100, 100)).unwrap();
        assert_eq!(
            s,
            vec![
                Step::Motion(10, 20),
                Step::Button(1, true),
                Step::Button(1, false),
                Step::Button(3, true),
                Step::Button(3, false),
                Step::Button(3, true),
                Step::Button(3, false),
                Step::Button(4, true),
                Step::Button(4, false),
                Step::Button(4, true),
                Step::Button(4, false),
                Step::Button(7, true),
                Step::Button(7, false),
                Step::Chord(vec![0xffe3, 0x6c]),
                Step::Text(vec![0x61, 0x0100_4e2d]),
                Step::Sleep(Duration::from_millis(5)),
            ]
        );
    }

    #[test]
    fn drag_holds_the_button() {
        let a = actions(r#"{"actions":[{"type":"drag","from":[1,2],"to":[3,4]}]}"#);
        let s = plan(&a, (10, 10)).unwrap();
        assert_eq!(s[0], Step::Motion(1, 2));
        assert_eq!(s[1], Step::Button(1, true));
        assert_eq!(s[s.len() - 1], Step::Button(1, false));
        let last_motion = s.iter().rev().find(|s| matches!(s, Step::Motion(..)));
        assert_eq!(last_motion, Some(&Step::Motion(3, 4)));
    }

    #[test]
    fn drag_moves_through_intermediate_points() {
        // Window managers start moving a window only after several pointer
        // motions with the button held, so one jump to the end is not enough.
        let a = actions(r#"{"actions":[{"type":"drag","from":[700,75],"to":[600,200]}]}"#);
        let s = plan(&a, (1024, 768)).unwrap();
        let pressed = s.iter().position(|s| *s == Step::Button(1, true)).unwrap();
        let released = s.iter().position(|s| *s == Step::Button(1, false)).unwrap();
        let motions: Vec<(i16, i16)> = s[pressed..released]
            .iter()
            .filter_map(|s| match s {
                Step::Motion(x, y) => Some((*x, *y)),
                _ => None,
            })
            .collect();
        assert!(motions.len() >= 5, "{motions:?}");
        assert_eq!(motions[motions.len() - 1], (600, 200));
        // Each motion moves toward the end.
        for w in motions.windows(2) {
            assert!(w[1].0 <= w[0].0 && w[1].1 >= w[0].1, "{motions:?}");
        }
        // A zero-length drag still presses and releases at the point.
        let a = actions(r#"{"actions":[{"type":"drag","from":[5,5],"to":[5,5]}]}"#);
        let s = plan(&a, (10, 10)).unwrap();
        assert_eq!(s[0], Step::Motion(5, 5));
        assert_eq!(s[s.len() - 1], Step::Button(1, false));
    }

    #[test]
    fn rejects_invalid_lists() {
        let err = |json: &str| plan(&actions(json), (100, 50)).unwrap_err().to_string();
        let e = format!(
            "{:#}",
            plan(
                &actions(
                    r#"{"actions":[{"type":"click"},{"type":"key","keys":"ctrl+nosuchkey"}]}"#
                ),
                (10, 10)
            )
            .unwrap_err()
        );
        assert!(e.contains("action 2") && e.contains("nosuchkey"), "{e}");
        assert!(err(r#"{"actions":[{"type":"move","x":100,"y":0}]}"#).contains("action 1"));
        assert!(err(r#"{"actions":[{"type":"click","x":1}]}"#).contains("action 1"));
        assert!(err(r#"{"actions":[{"type":"click","count":9}]}"#).contains("action 1"));
        assert!(err(r#"{"actions":[{"type":"wait","ms":20000}]}"#).contains("action 1"));
        assert!(err(r#"{"actions":[{"type":"scroll","dy":500}]}"#).contains("action 1"));
        let many = format!(
            r#"{{"actions":[{}]}}"#,
            vec![r#"{"type":"up"}"#; MAX_ACTIONS + 1].join(",")
        );
        assert!(err(&many).contains("at most"));
        let long = format!(
            r#"{{"actions":[{{"type":"type","text":"{}"}}]}}"#,
            "x".repeat(MAX_TEXT_CHARS + 1)
        );
        assert!(err(&long).contains("characters"));
        // Unknown actions and fields fail to parse.
        assert!(serde_json::from_str::<InputRequest>(r#"{"actions":[{"type":"jump"}]}"#).is_err());
        assert!(
            serde_json::from_str::<InputRequest>(r#"{"actions":[{"type":"up","z":1}]}"#).is_err()
        );
    }

    #[test]
    fn key_names() {
        assert_eq!(parse_keys("Return").unwrap(), vec![0xff0d]);
        assert_eq!(
            parse_keys("ctrl+shift+T").unwrap(),
            vec![0xffe3, 0xffe1, 0x54]
        );
        assert_eq!(parse_keys("super").unwrap(), vec![0xffeb]);
        assert_eq!(parse_keys("Page_Down").unwrap(), vec![0xff56]);
        assert_eq!(parse_keys("F12").unwrap(), vec![0xffc9]);
        assert_eq!(parse_keys("ctrl+plus").unwrap(), vec![0xffe3, 0x2b]);
        assert_eq!(parse_keys("+").unwrap(), vec![0x2b]);
        assert_eq!(parse_keys("alt+中").unwrap(), vec![0xffe9, 0x0100_4e2d]);
        assert!(parse_keys("").is_err());
        assert!(parse_keys("F25").is_err());
        assert!(parse_keys("ctrl+").is_err());
    }

    #[test]
    fn character_keysyms() {
        assert_eq!(char_keysym('a').unwrap(), 0x61);
        assert_eq!(char_keysym('é').unwrap(), 0xe9);
        assert_eq!(char_keysym('\n').unwrap(), 0xff0d);
        assert_eq!(char_keysym('測').unwrap(), 0x0100_6e2c);
        assert!(char_keysym('\u{7}').is_err());
    }

    #[test]
    fn fitting() {
        let b = |w, h| Bounds {
            max_width: w,
            max_height: h,
        };
        assert_eq!(fit(1920, 1080, b(Some(1280), None)), (1280, 720));
        assert_eq!(fit(1920, 1080, b(Some(1280), Some(400))), (711, 400));
        assert_eq!(fit(800, 600, b(Some(1280), None)), (800, 600));
        assert_eq!(fit(800, 600, b(None, None)), (800, 600));
    }

    #[test]
    fn converts_bgrx() {
        let f = PixelFormat {
            bits_per_pixel: 32,
            msb_first: false,
            red_mask: 0xff0000,
            green_mask: 0x00ff00,
            blue_mask: 0x0000ff,
        };
        // Two pixels per row, stride padded to 12 bytes.
        let data = [
            0x03, 0x02, 0x01, 0, 0xff, 0, 0, 0, 9, 9, 9, 9, //
            0, 0xff, 0, 0, 0, 0, 0xff, 0, 9, 9, 9, 9,
        ];
        let rgb = to_rgb(&data, 2, 2, 12, f).unwrap();
        assert_eq!(rgb, [1, 2, 3, 0, 0, 255, 0, 255, 0, 255, 0, 0]);
        assert!(to_rgb(&data[..10], 2, 2, 12, f).is_err());
    }

    #[test]
    fn converts_rgb565() {
        let f = PixelFormat {
            bits_per_pixel: 16,
            msb_first: false,
            red_mask: 0xf800,
            green_mask: 0x07e0,
            blue_mask: 0x001f,
        };
        let rgb = to_rgb(&[0x00, 0xf8, 0x1f, 0x00], 2, 1, 4, f).unwrap();
        assert_eq!(rgb, [255, 0, 0, 0, 0, 255]);
    }

    #[test]
    fn scales_and_encodes() {
        // 4x2: left half white, right half black.
        let mut rgb = Vec::new();
        for _ in 0..2 {
            rgb.extend([255; 6]);
            rgb.extend([0; 6]);
        }
        let small = scale_rgb(&rgb, 4, 2, 2, 1);
        assert_eq!(small, [255, 255, 255, 0, 0, 0]);
        let png = encode_png(&small, 2, 1).unwrap();
        let dec = png::Decoder::new(std::io::Cursor::new(png));
        let reader = dec.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (2, 1));
    }
}
