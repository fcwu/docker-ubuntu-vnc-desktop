//! Action recording: the screen around each input, keeping only frames
//! that change.
//!
//! Input opens a window; the frame captured before agent input runs is
//! the "before" frame. While the window is open the screen is sampled
//! every `RECORD_INTERVAL_MS` and a sample is kept when it differs from
//! the last kept frame by more than `RECORD_THRESHOLD` percent. The
//! window closes `RECORD_AFTER_MS` after the last input with a settled
//! frame that is always kept.
//!
//! [`Window`] is the decision logic without clocks or captures;
//! [`Recorder`] runs it against the desktop.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Map, Value, json};
use tracing::{debug, info, warn};

use crate::agent::{self, Action, Agent, Bounds, Button, Picture};
use crate::settle::{Thumb, Until, Waiter};

/// Records kept in memory, and their frames' total size.
pub const MAX_RECORDS: usize = 500;
pub const MAX_BYTES: usize = 64 << 20;
/// Longest a window's still check runs; a window open longer than this
/// only reports its settled frame as not still.
const STILL_WATCH: Duration = Duration::from_secs(365 * 24 * 3600);
/// Quiet time after which a settled frame counts as a still screen.
pub const STILL_QUIET: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Agent,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    Agent,
    Person,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub after: Duration,
    pub interval: Duration,
    pub threshold: f64,
    pub text: bool,
    pub dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Agent,
            after: Duration::from_millis(5000),
            interval: Duration::from_millis(500),
            threshold: 0.1,
            text: false,
            dir: None,
        }
    }
}

impl Settings {
    /// Read `RECORD`, `RECORD_AFTER_MS`, `RECORD_INTERVAL_MS`,
    /// `RECORD_THRESHOLD`, `RECORD_TEXT` and `ACTION_LOG_DIR`. `get`
    /// returns `None` for unset or empty variables.
    pub fn parse(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let d = Self::default();
        let mode = match get("RECORD").map(|v| v.trim().to_ascii_lowercase()) {
            None => d.mode,
            Some(v) => match v.as_str() {
                "off" => Mode::Off,
                "agent" => Mode::Agent,
                "all" => Mode::All,
                _ => bail!("RECORD must be off, agent or all, got {v:?}"),
            },
        };
        let ms = |k: &str, default: Duration, min: u64| -> Result<Duration> {
            let Some(v) = get(k) else {
                return Ok(default);
            };
            let n: u64 = v
                .trim()
                .parse()
                .with_context(|| format!("{k} must be a number of milliseconds, got {v:?}"))?;
            if n < min {
                bail!("{k} must be at least {min}");
            }
            Ok(Duration::from_millis(n))
        };
        let threshold = match get("RECORD_THRESHOLD") {
            None => d.threshold,
            Some(v) => {
                let t: f64 = v
                    .trim()
                    .parse()
                    .with_context(|| format!("RECORD_THRESHOLD must be a percentage, got {v:?}"))?;
                if !(0.0..=100.0).contains(&t) {
                    bail!("RECORD_THRESHOLD must be between 0 and 100, got {v:?}");
                }
                t
            }
        };
        Ok(Self {
            mode,
            after: ms("RECORD_AFTER_MS", d.after, 0)?,
            interval: ms("RECORD_INTERVAL_MS", d.interval, 1)?,
            threshold,
            text: get("RECORD_TEXT")
                .map(|v| crate::config::parse_bool("RECORD_TEXT", &v))
                .transpose()?
                .unwrap_or(d.text),
            dir: get("ACTION_LOG_DIR").map(PathBuf::from),
        })
    }
}

/// One input, as stored in a record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Input {
    pub who: Who,
    /// Unix milliseconds.
    pub time: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// `action` and its fields.
    #[serde(flatten)]
    pub what: Map<String, Value>,
}

/// Describe the actions of one agent request. The note goes with the
/// first of them.
pub fn agent_inputs(actions: &[Action], note: Option<&str>, text: bool, time: u64) -> Vec<Input> {
    let mut out: Vec<Input> = actions
        .iter()
        .map(|a| {
            let what = match a {
                Action::Move { x, y } => json!({"action": "move", "x": x, "y": y}),
                Action::Click {
                    x,
                    y,
                    button,
                    count,
                } => {
                    let mut v = json!({"action": "click", "button": button_name(*button)});
                    if let (Some(x), Some(y)) = (x, y) {
                        v["x"] = json!(x);
                        v["y"] = json!(y);
                    }
                    if let Some(c) = count.filter(|c| *c != 1) {
                        v["count"] = json!(c);
                    }
                    v
                }
                Action::Down { button } => json!({"action": "down", "button": button_name(*button)}),
                Action::Up { button } => json!({"action": "up", "button": button_name(*button)}),
                Action::Drag { from, to, button } => {
                    json!({"action": "drag", "from": from, "to": to, "button": button_name(*button)})
                }
                Action::Scroll { x, y, dx, dy } => {
                    let mut v = json!({"action": "scroll", "dx": dx, "dy": dy});
                    if let (Some(x), Some(y)) = (x, y) {
                        v["x"] = json!(x);
                        v["y"] = json!(y);
                    }
                    v
                }
                Action::Key { keys } => json!({"action": "key", "keys": keys}),
                Action::Type { text: t } => return typed(Who::Agent, t, text, time),
                Action::Wait { ms } => json!({"action": "wait", "ms": ms}),
            };
            Input {
                who: Who::Agent,
                time,
                note: None,
                what: match what {
                    Value::Object(m) => m,
                    _ => Map::new(),
                },
            }
        })
        .collect();
    if let (Some(first), Some(n)) = (out.first_mut(), note) {
        first.note = Some(n.to_string());
    }
    out
}

pub fn button_name(b: Button) -> &'static str {
    match b {
        Button::Left => "left",
        Button::Middle => "middle",
        Button::Right => "right",
    }
}

/// Typed text: the text itself when `text`, else its length.
pub fn typed(who: Who, s: &str, text: bool, time: u64) -> Input {
    let mut what = Map::new();
    what.insert("action".into(), json!("type"));
    if text {
        what.insert("text".into(), json!(s));
    } else {
        what.insert("chars".into(), json!(s.chars().count()));
    }
    Input {
        who,
        time,
        note: None,
        what,
    }
}

/// Describe an MCP tool call that acts on the desktop without input
/// events: `exec`, `write_file` and `clipboard_set`. The command and the
/// clipboard text are kept only with `text`, like typed text; of a file
/// only its path and size. `None` for other tools and for arguments the
/// tool refuses.
pub fn tool_input(
    name: &str,
    args: &Value,
    note: Option<&str>,
    text: bool,
    time: u64,
) -> Option<Input> {
    let field = |k: &str| args.get(k).and_then(Value::as_str);
    let mut what = Map::new();
    what.insert("action".into(), json!(name));
    match name {
        "exec" | "clipboard_set" => {
            let key = if name == "exec" { "command" } else { "text" };
            let s = field(key)?;
            if text {
                what.insert(key.into(), json!(s));
            } else {
                what.insert("chars".into(), json!(s.chars().count()));
            }
        }
        "write_file" => {
            let path = field("path")?;
            let content = field("content")?;
            let bytes = match field("encoding") {
                Some("base64") => {
                    use base64::Engine;
                    base64::engine::general_purpose::STANDARD
                        .decode(content)
                        .ok()?
                        .len()
                }
                _ => content.len(),
            };
            what.insert("path".into(), json!(path));
            what.insert("bytes".into(), json!(bytes));
        }
        _ => return None,
    }
    Some(Input {
        who: Who::Agent,
        time,
        note: note.map(str::to_owned),
        what,
    })
}

/// Add inputs to a list, merging typing and wheel turns into the input
/// before them when that is the same kind by the same actor.
fn push_inputs(list: &mut Vec<Input>, inputs: Vec<Input>) {
    for i in inputs {
        if let Some(last) = list.last_mut()
            && last.who == i.who
            && i.note.is_none()
            && merge(&mut last.what, &i.what)
        {
            continue;
        }
        list.push(i);
    }
}

fn merge(last: &mut Map<String, Value>, new: &Map<String, Value>) -> bool {
    let action =
        |m: &Map<String, Value>| m.get("action").and_then(Value::as_str).map(str::to_owned);
    match (action(last).as_deref(), action(new).as_deref()) {
        (Some("type"), Some("type")) => {
            if let (Some(Value::String(a)), Some(Value::String(b))) =
                (last.get_mut("text"), new.get("text"))
            {
                a.push_str(b);
                return true;
            }
            if let (Some(a), Some(b)) = (
                last.get("chars").and_then(Value::as_u64),
                new.get("chars").and_then(Value::as_u64),
            ) {
                last.insert("chars".into(), json!(a + b));
                return true;
            }
            false
        }
        (Some("scroll"), Some("scroll"))
            if last.get("x") == new.get("x") && last.get("y") == new.get("y") =>
        {
            for k in ["dx", "dy"] {
                let sum = last.get(k).and_then(Value::as_i64).unwrap_or(0)
                    + new.get(k).and_then(Value::as_i64).unwrap_or(0);
                last.insert(k.into(), json!(sum));
            }
            true
        }
        _ => false,
    }
}

/// What a kept frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Before,
    Change,
    Settled,
    Event,
}

/// A frame [`Window`] decided to keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub kind: Kind,
    pub inputs: Vec<Input>,
    /// Percent changed against the last kept frame.
    pub changed: f64,
    /// For the settled frame: the screen was still for [`STILL_QUIET`].
    pub still: Option<bool>,
}

/// What [`Window::input`] did with input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// Not recorded.
    Ignored,
    /// Added to the open window.
    Added,
    /// Opened a window: the caller captures the before frame.
    New,
}

#[derive(Debug)]
struct Open {
    last_input: Instant,
    last_kept: Option<Thumb>,
    pending: Vec<Input>,
    /// The `wait` tool's idle check, to tell a still settled screen.
    still: Waiter,
}

/// Recording window decisions, driven with explicit times.
#[derive(Debug)]
pub struct Window {
    mode: Mode,
    after: Duration,
    threshold: f64,
    open: Option<Open>,
}

impl Window {
    pub fn new(s: &Settings) -> Self {
        Self {
            mode: s.mode,
            after: s.after,
            threshold: s.threshold,
            open: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Change the mode. Turning recording off closes an open window and
    /// gives back the inputs not yet attached to a kept frame.
    pub fn set_mode(&mut self, mode: Mode) -> Option<Vec<Input>> {
        self.mode = mode;
        if mode == Mode::Off {
            self.abandon()
        } else {
            None
        }
    }

    /// When the open window closes unless more input comes.
    pub fn closes_at(&self) -> Option<Instant> {
        self.open.as_ref().map(|o| o.last_input + self.after)
    }

    /// Input at `now` by `who`.
    pub fn input(&mut self, now: Instant, who: Who, inputs: Vec<Input>) -> Opened {
        if self.mode == Mode::Off {
            return Opened::Ignored;
        }
        let opens = who == Who::Agent || self.mode == Mode::All;
        match &mut self.open {
            Some(o) => {
                if opens {
                    o.last_input = now;
                }
                push_inputs(&mut o.pending, inputs);
                Opened::Added
            }
            None if opens => {
                let mut pending = Vec::new();
                push_inputs(&mut pending, inputs);
                self.open = Some(Open {
                    last_input: now,
                    last_kept: None,
                    pending,
                    still: Waiter::new(Until::Idle(STILL_QUIET), None, None, now, STILL_WATCH),
                });
                Opened::New
            }
            None => Opened::Ignored,
        }
    }

    /// The frame captured before the input that opened the window.
    pub fn before(&mut self, now: Instant, thumb: Thumb) -> Option<Kept> {
        let o = self.open.as_mut()?;
        if o.last_kept.is_some() {
            return None;
        }
        o.still.frame(thumb.clone(), now);
        o.last_kept = Some(thumb);
        Some(Kept {
            kind: Kind::Before,
            inputs: Vec::new(),
            changed: 0.0,
            still: None,
        })
    }

    /// A sample taken at `now`. Returns the frame to keep, if any; the
    /// sample at or after [`Self::closes_at`] is the settled frame and
    /// closes the window.
    pub fn sample(&mut self, now: Instant, thumb: Thumb) -> Option<Kept> {
        let closes = self.closes_at()?;
        let o = self.open.as_mut()?;
        let changed = o
            .last_kept
            .as_ref()
            .map_or(100.0, |k| k.changed_percent(&thumb));
        let still = o
            .still
            .frame(thumb.clone(), now)
            .is_some_and(|o| !o.timed_out);
        if now >= closes {
            let o = self.open.take()?;
            return Some(Kept {
                kind: Kind::Settled,
                inputs: o.pending,
                changed,
                still: Some(still),
            });
        }
        if changed <= self.threshold {
            return None;
        }
        o.last_kept = Some(thumb);
        Some(Kept {
            kind: Kind::Change,
            inputs: std::mem::take(&mut o.pending),
            changed,
            still: None,
        })
    }

    /// Close a window whose last sample could not be captured, giving
    /// back its pending inputs.
    pub fn abandon(&mut self) -> Option<Vec<Input>> {
        self.open.take().map(|o| o.pending)
    }
}

/// One entry of `/api/actions`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    pub seq: u64,
    pub time: u64,
    pub kind: Kind,
    /// Which recording window, counted from 1; 0 for events.
    pub window: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub still: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    pub inputs: Vec<Input>,
}

impl Record {
    pub fn new(kind: Kind, window: u64, time: u64, inputs: Vec<Input>) -> Self {
        Self {
            seq: 0,
            time,
            kind,
            window,
            width: None,
            height: None,
            changed: None,
            still: None,
            event: None,
            inputs,
        }
    }
}

/// Records in memory, oldest first.
pub struct Store {
    max_records: usize,
    max_bytes: usize,
    bytes: usize,
    next_seq: u64,
    records: VecDeque<(Record, Option<Arc<Vec<u8>>>)>,
}

impl Store {
    pub fn new(max_records: usize, max_bytes: usize) -> Self {
        Self {
            max_records,
            max_bytes,
            bytes: 0,
            next_seq: 1,
            records: VecDeque::new(),
        }
    }

    /// Add a record, numbering it; returns its sequence number.
    pub fn push(&mut self, mut rec: Record, jpg: Option<Vec<u8>>) -> u64 {
        rec.seq = self.next_seq;
        self.next_seq += 1;
        self.bytes += jpg.as_ref().map_or(0, Vec::len);
        self.records.push_back((rec, jpg.map(Arc::new)));
        while self.records.len() > self.max_records
            || (self.bytes > self.max_bytes && self.records.len() > 1)
        {
            if let Some((_, j)) = self.records.pop_front() {
                self.bytes -= j.map_or(0, |j| j.len());
            }
        }
        self.next_seq - 1
    }

    /// Records with `seq` greater than `since`.
    pub fn list(&self, since: u64) -> Vec<Record> {
        self.records
            .iter()
            .filter(|(r, _)| r.seq > since)
            .map(|(r, _)| r.clone())
            .collect()
    }

    pub fn jpg(&self, seq: u64) -> Option<Arc<Vec<u8>>> {
        self.records
            .iter()
            .find(|(r, _)| r.seq == seq)
            .and_then(|(_, j)| j.clone())
    }
}

/// Widest frame recording captures and stores.
pub const FRAME_WIDTH: u32 = 1280;
/// JPEG quality of stored frames.
pub const JPEG_QUALITY: u8 = 70;
/// Longest agent input waits for its before frame.
const BEFORE_WAIT: Duration = Duration::from_secs(2);

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn encode_jpeg(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let (w, h) = (u16::try_from(w)?, u16::try_from(h)?);
    jpeg_encoder::Encoder::new(&mut buf, JPEG_QUALITY).encode(
        rgb,
        w,
        h,
        jpeg_encoder::ColorType::Rgb,
    )?;
    Ok(buf)
}

struct Inner {
    window: Window,
    /// Counts opened windows; a window's sampler stops when it changes.
    window_id: u64,
    store: Store,
}

struct Shot {
    picture: Picture,
    thumb: Thumb,
}

/// Runs [`Window`] against the desktop and keeps the records.
pub struct Recorder {
    settings: Settings,
    agent: Arc<dyn Agent>,
    inner: Mutex<Inner>,
}

impl Recorder {
    pub fn new(settings: Settings, agent: Arc<dyn Agent>) -> Arc<Self> {
        if let Some(dir) = &settings.dir
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            warn!("ACTION_LOG_DIR {}: {e}", dir.display());
        }
        Arc::new(Self {
            inner: Mutex::new(Inner {
                window: Window::new(&settings),
                window_id: 0,
                store: Store::new(MAX_RECORDS, MAX_BYTES),
            }),
            settings,
            agent,
        })
    }

    /// The current mode; `RECORD` gives it at start.
    pub fn mode(&self) -> Mode {
        self.lock().window.mode()
    }

    /// Change the mode at run time. Turning recording off closes an open
    /// window, storing its pending inputs in a settled record without a
    /// frame. Returns whether the mode changed.
    pub fn set_mode(&self, mode: Mode) -> bool {
        let (was, abandoned, id) = {
            let mut i = self.lock();
            let was = i.window.mode();
            let abandoned = i.window.set_mode(mode);
            (was, abandoned, i.window_id)
        };
        if let Some(inputs) = abandoned.filter(|i| !i.is_empty()) {
            self.store(Record::new(Kind::Settled, id, now_ms(), inputs), None);
        }
        if was != mode {
            info!("recording mode changed from {was:?} to {mode:?}");
        }
        was != mode
    }

    /// Store typed text, not only its length.
    pub fn text(&self) -> bool {
        self.settings.text
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Note input. Returns the new window's id when it opened one.
    fn input(&self, who: Who, inputs: Vec<Input>) -> Option<u64> {
        let mut i = self.lock();
        match i.window.input(Instant::now(), who, inputs) {
            Opened::New => {
                i.window_id += 1;
                Some(i.window_id)
            }
            _ => None,
        }
    }

    /// Agent input, before it is performed. When it opens a window this
    /// waits until the before frame is captured.
    pub async fn agent_input(self: &Arc<Self>, inputs: Vec<Input>) {
        if let Some(id) = self.input(Who::Agent, inputs) {
            let (tx, rx) = tokio::sync::oneshot::channel();
            tokio::spawn(self.clone().run_window(id, Some(tx)));
            let _ = tokio::time::timeout(BEFORE_WAIT, rx).await;
        }
    }

    /// The person's input; it has already reached the desktop.
    pub fn person_input(self: &Arc<Self>, inputs: Vec<Input>) {
        if inputs.is_empty() {
            return;
        }
        if let Some(id) = self.input(Who::Person, inputs) {
            tokio::spawn(self.clone().run_window(id, None));
        }
    }

    /// Something without a frame, such as a Browser API client connecting.
    pub fn event(&self, text: impl Into<String>) {
        if self.mode() == Mode::Off {
            return;
        }
        let mut rec = Record::new(Kind::Event, 0, now_ms(), Vec::new());
        rec.event = Some(text.into());
        self.store(rec, None);
    }

    /// `/api/actions`.
    pub fn list(&self, since: u64) -> Value {
        let i = self.lock();
        json!({
            "mode": i.window.mode(),
            "recording": i.window.is_open(),
            "records": i.store.list(since),
        })
    }

    pub fn jpg(&self, seq: u64) -> Option<Arc<Vec<u8>>> {
        self.lock().store.jpg(seq)
    }

    fn store(&self, mut rec: Record, jpg: Option<Vec<u8>>) {
        let files = self.settings.dir.as_ref().map(|d| (d.clone(), jpg.clone()));
        rec.seq = self.lock().store.push(rec.clone(), jpg);
        if let Some((dir, jpg)) = files {
            let write = || -> std::io::Result<()> {
                if let Some(j) = jpg {
                    std::fs::write(dir.join(format!("{}.jpg", rec.seq)), j)?;
                }
                let json = serde_json::to_vec_pretty(&rec).unwrap_or_default();
                std::fs::write(dir.join(format!("{}.json", rec.seq)), json)
            };
            if let Err(e) = write() {
                warn!("ACTION_LOG_DIR {}: {e}", dir.display());
            }
        }
    }

    async fn capture(&self) -> Result<Shot> {
        let agent = self.agent.clone();
        tokio::task::spawn_blocking(move || {
            let picture = agent.picture()?;
            let thumb = Thumb::from_rgb(&picture.rgb, picture.width, picture.height);
            Ok(Shot { picture, thumb })
        })
        .await?
    }

    /// Store a kept frame; JPEG encoding runs off the async threads.
    /// Store a kept frame, scaled to [`FRAME_WIDTH`]; scaling and JPEG
    /// encoding run off the async threads.
    async fn keep(self: &Arc<Self>, id: u64, k: Kept, p: Picture) {
        let this = self.clone();
        let time = now_ms();
        let r = tokio::task::spawn_blocking(move || -> Result<()> {
            let max = Bounds {
                max_width: Some(FRAME_WIDTH),
                max_height: None,
            };
            let (w, h) = agent::fit(p.width, p.height, max);
            let rgb = agent::scale_rgb(&p.rgb, p.width, p.height, w, h);
            let jpg = encode_jpeg(&rgb, w, h)?;
            let mut rec = Record::new(k.kind, id, time, k.inputs);
            rec.width = Some(w);
            rec.height = Some(h);
            if k.kind != Kind::Before {
                rec.changed = Some((k.changed * 100.0).round() / 100.0);
            }
            rec.still = k.still;
            this.store(rec, Some(jpg));
            Ok(())
        })
        .await;
        if let Err(e) = r.map_err(anyhow::Error::from).and_then(|r| r) {
            warn!("recording: cannot store a frame: {e:#}");
        }
    }

    /// One window: the before frame, then samples until it closes.
    async fn run_window(
        self: Arc<Self>,
        id: u64,
        before_done: Option<tokio::sync::oneshot::Sender<()>>,
    ) {
        match self.capture().await {
            Ok(shot) => {
                let kept = {
                    let mut i = self.lock();
                    (i.window_id == id)
                        .then(|| i.window.before(Instant::now(), shot.thumb))
                        .flatten()
                };
                if let Some(k) = kept {
                    self.keep(id, k, shot.picture).await;
                }
            }
            Err(e) => debug!("recording: no before frame: {e:#}"),
        }
        if let Some(tx) = before_done {
            let _ = tx.send(());
        }
        let interval = self.settings.interval;
        let mut next = Instant::now() + interval;
        loop {
            let closes = {
                let i = self.lock();
                match i.window.closes_at() {
                    Some(c) if i.window_id == id => c,
                    _ => break,
                }
            };
            let at = next.min(closes);
            tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await;
            if at == next {
                next += interval;
            }
            match self.capture().await {
                Ok(shot) => {
                    let kept = {
                        let mut i = self.lock();
                        (i.window_id == id)
                            .then(|| i.window.sample(Instant::now(), shot.thumb))
                            .flatten()
                    };
                    if let Some(k) = kept {
                        self.keep(id, k, shot.picture).await;
                    }
                }
                Err(e) => {
                    debug!("recording: capture failed: {e:#}");
                    let abandoned = {
                        let mut i = self.lock();
                        let over = i.window.closes_at().is_some_and(|c| Instant::now() >= c);
                        (i.window_id == id && over)
                            .then(|| i.window.abandon())
                            .flatten()
                    };
                    if let Some(inputs) = abandoned {
                        self.store(Record::new(Kind::Settled, id, now_ms(), inputs), None);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(mode: Mode) -> Settings {
        Settings {
            mode,
            ..Settings::default()
        }
    }

    fn thumb(v: u8) -> Thumb {
        Thumb::from_rgb(&vec![v; 160 * 90 * 3], 160, 90)
    }

    fn click(who: Who) -> Vec<Input> {
        let mut what = Map::new();
        what.insert("action".into(), json!("click"));
        vec![Input {
            who,
            time: 0,
            note: None,
            what,
        }]
    }

    #[test]
    fn tools_that_act_on_the_desktop_are_inputs() {
        let what = |name, args: Value, text| {
            Value::Object(tool_input(name, &args, Some("why"), text, 7).unwrap().what)
        };
        assert_eq!(
            what("exec", json!({"command": "rm -rf ~/x"}), false),
            json!({"action": "exec", "chars": 10})
        );
        assert_eq!(
            what("exec", json!({"command": "ls", "timeout_ms": 5}), true),
            json!({"action": "exec", "command": "ls"})
        );
        assert_eq!(
            what("clipboard_set", json!({"text": "hunter2"}), false),
            json!({"action": "clipboard_set", "chars": 7})
        );
        assert_eq!(
            what("clipboard_set", json!({"text": "hunter2"}), true),
            json!({"action": "clipboard_set", "text": "hunter2"})
        );
        // The path is kept, the content never, whatever RECORD_TEXT says.
        assert_eq!(
            what(
                "write_file",
                json!({"path": "a.txt", "content": "secret"}),
                true
            ),
            json!({"action": "write_file", "path": "a.txt", "bytes": 6})
        );
        assert_eq!(
            what(
                "write_file",
                json!({"path": "b", "content": "AAEC", "encoding": "base64"}),
                true
            ),
            json!({"action": "write_file", "path": "b", "bytes": 3})
        );
        let i = tool_input("exec", &json!({"command": "ls"}), Some("why"), false, 7).unwrap();
        assert_eq!(
            (i.who, i.time, i.note.as_deref()),
            (Who::Agent, 7, Some("why"))
        );
        // Reads, other tools and arguments the tool refuses are not inputs.
        for (name, args) in [
            ("read_file", json!({"path": "a"})),
            ("clipboard_get", json!({})),
            ("click", json!({"x": 1, "y": 1})),
            ("exec", json!({})),
            ("exec", json!({"command": 1})),
            ("write_file", json!({"path": "a"})),
            (
                "write_file",
                json!({"path": "a", "content": "%", "encoding": "base64"}),
            ),
        ] {
            assert!(
                tool_input(name, &args, None, true, 0).is_none(),
                "{name} {args}"
            );
        }
    }

    fn env(vars: &[(&str, &str)]) -> Result<Settings> {
        Settings::parse(|k| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
                .filter(|v| !v.is_empty())
        })
    }

    #[test]
    fn settings_defaults_and_values() {
        assert_eq!(env(&[]).unwrap(), Settings::default());
        let s = env(&[
            ("RECORD", "ALL"),
            ("RECORD_AFTER_MS", "3000"),
            ("RECORD_INTERVAL_MS", "250"),
            ("RECORD_THRESHOLD", "1.5"),
            ("RECORD_TEXT", "true"),
            ("ACTION_LOG_DIR", "/var/log/actions"),
        ])
        .unwrap();
        assert_eq!(s.mode, Mode::All);
        assert_eq!(s.after, Duration::from_millis(3000));
        assert_eq!(s.interval, Duration::from_millis(250));
        assert_eq!(s.threshold, 1.5);
        assert!(s.text);
        assert_eq!(s.dir, Some(PathBuf::from("/var/log/actions")));
        assert_eq!(env(&[("RECORD", "off")]).unwrap().mode, Mode::Off);
    }

    #[test]
    fn settings_errors_name_the_variable() {
        for (k, v) in [
            ("RECORD", "sometimes"),
            ("RECORD_AFTER_MS", "soon"),
            ("RECORD_INTERVAL_MS", "0"),
            ("RECORD_THRESHOLD", "-1"),
            ("RECORD_THRESHOLD", "101"),
            ("RECORD_TEXT", "maybe"),
        ] {
            let e = format!("{:#}", env(&[(k, v)]).unwrap_err());
            assert!(e.contains(k), "{k}={v}: {e}");
        }
    }

    #[test]
    fn agent_input_text_is_counted_unless_asked() {
        let actions: Vec<Action> = serde_json::from_str(
            r#"[{"type":"click","x":10,"y":20},{"type":"type","text":"秘密 pw"},{"type":"key","keys":"Return"}]"#,
        )
        .unwrap();
        let ins = agent_inputs(&actions, Some("log in"), false, 7);
        let v = serde_json::to_value(&ins).unwrap();
        assert_eq!(
            v,
            json!([
                {"who":"agent","time":7,"note":"log in","action":"click","x":10,"y":20,"button":"left"},
                {"who":"agent","time":7,"action":"type","chars":5},
                {"who":"agent","time":7,"action":"key","keys":"Return"},
            ])
        );
        let ins = agent_inputs(&actions[1..2], None, true, 7);
        assert_eq!(ins[0].what["text"], json!("秘密 pw"));
    }

    #[test]
    fn agent_input_opens_a_window_and_asks_for_the_before_frame() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::Agent));
        assert!(!w.is_open());
        assert_eq!(w.input(t0, Who::Agent, click(Who::Agent)), Opened::New);
        assert_eq!(w.closes_at(), Some(t0 + Duration::from_secs(5)));
        let k = w.before(t0, thumb(0)).unwrap();
        assert_eq!(k.kind, Kind::Before);
        assert!(k.inputs.is_empty(), "the before frame precedes the input");
    }

    #[test]
    fn only_changed_samples_are_kept_with_the_inputs_since_the_last() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        w.before(t0, thumb(0));
        assert_eq!(w.sample(ms(500), thumb(0)), None, "unchanged");
        let k = w.sample(ms(1000), thumb(200)).unwrap();
        assert_eq!(k.kind, Kind::Change);
        assert_eq!(k.inputs, click(Who::Agent));
        assert_eq!(k.changed, 100.0);
        assert_eq!(w.sample(ms(1500), thumb(200)), None);
    }

    #[test]
    fn the_window_closes_with_a_settled_frame() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        w.before(t0, thumb(0));
        for n in 1..10 {
            assert_eq!(w.sample(ms(n * 500), thumb(0)), None);
        }
        let k = w.sample(ms(5000), thumb(0)).unwrap();
        assert_eq!(k.kind, Kind::Settled);
        assert_eq!(k.inputs, click(Who::Agent), "inputs not yet shown");
        assert_eq!(k.still, Some(true));
        assert!(!w.is_open());
        assert_eq!(w.sample(ms(5500), thumb(0)), None);
    }

    #[test]
    fn a_settled_frame_still_changing_is_not_still() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        w.before(t0, thumb(0));
        for n in 1..10 {
            w.sample(ms(n * 500), thumb(if n % 2 == 0 { 0 } else { 200 }));
        }
        let k = w.sample(ms(5000), thumb(200)).unwrap();
        assert_eq!((k.kind, k.still), (Kind::Settled, Some(false)));
    }

    #[test]
    fn new_input_extends_the_window() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        w.before(t0, thumb(0));
        assert_eq!(
            w.input(ms(4000), Who::Agent, click(Who::Agent)),
            Opened::Added
        );
        assert_eq!(w.closes_at(), Some(ms(9000)));
        assert_eq!(w.sample(ms(5000), thumb(0)), None, "still open");
        let k = w.sample(ms(9000), thumb(0)).unwrap();
        assert_eq!(k.kind, Kind::Settled);
        assert_eq!(k.inputs.len(), 2);
    }

    #[test]
    fn person_input_with_the_agent_mode() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut w = Window::new(&settings(Mode::Agent));
        assert_eq!(
            w.input(t0, Who::Person, click(Who::Person)),
            Opened::Ignored
        );
        assert!(!w.is_open());
        w.input(t0, Who::Agent, click(Who::Agent));
        assert_eq!(
            w.input(ms(4000), Who::Person, click(Who::Person)),
            Opened::Added,
            "listed inside an agent window"
        );
        assert_eq!(w.closes_at(), Some(ms(5000)), "but does not extend it");
    }

    #[test]
    fn person_input_with_the_all_mode() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::All));
        assert_eq!(w.input(t0, Who::Person, click(Who::Person)), Opened::New);
    }

    #[test]
    fn nothing_with_recording_off() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::Off));
        assert_eq!(w.input(t0, Who::Agent, click(Who::Agent)), Opened::Ignored);
        assert_eq!(w.before(t0, thumb(0)), None);
        assert_eq!(w.sample(t0, thumb(0)), None);
    }

    #[test]
    fn a_missing_before_frame_keeps_the_first_sample() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        let k = w.sample(t0 + Duration::from_millis(500), thumb(0)).unwrap();
        assert_eq!(k.kind, Kind::Change);
    }

    #[test]
    fn person_typing_is_merged() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::All));
        w.input(t0, Who::Person, person_key_typed('a', false, 1));
        w.input(t0, Who::Person, person_key_typed('b', false, 2));
        let k = w.sample(t0 + Duration::from_secs(5), thumb(0)).unwrap();
        let v = serde_json::to_value(&k.inputs).unwrap();
        assert_eq!(
            v,
            json!([{"who":"person","time":1,"action":"type","chars":2}])
        );

        let mut w = Window::new(&settings(Mode::All));
        w.input(t0, Who::Person, person_key_typed('a', true, 1));
        w.input(t0, Who::Person, person_key_typed('b', true, 2));
        let k = w.sample(t0 + Duration::from_secs(5), thumb(0)).unwrap();
        assert_eq!(k.inputs[0].what["text"], json!("ab"));
    }

    #[test]
    fn turning_recording_off_closes_the_window() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        assert_eq!(w.set_mode(Mode::All), None, "other modes keep the window");
        assert!(w.is_open());
        assert_eq!(w.set_mode(Mode::Off), Some(click(Who::Agent)));
        assert!(!w.is_open());
        assert_eq!(w.mode(), Mode::Off);
        assert_eq!(w.input(t0, Who::Agent, click(Who::Agent)), Opened::Ignored);
        assert_eq!(w.set_mode(Mode::Agent), None);
        assert_eq!(w.input(t0, Who::Agent, click(Who::Agent)), Opened::New);
    }

    #[test]
    fn abandon_returns_pending_inputs() {
        let t0 = Instant::now();
        let mut w = Window::new(&settings(Mode::Agent));
        w.input(t0, Who::Agent, click(Who::Agent));
        assert_eq!(w.abandon(), Some(click(Who::Agent)));
        assert!(!w.is_open());
        assert_eq!(w.abandon(), None);
    }

    fn person_key_typed(c: char, text: bool, time: u64) -> Vec<Input> {
        vec![typed(Who::Person, &c.to_string(), text, time)]
    }

    #[test]
    fn store_drops_the_oldest() {
        let mut s = Store::new(3, 10);
        let rec = |kind| Record::new(kind, 1, 0, Vec::new());
        assert_eq!(s.push(rec(Kind::Before), Some(vec![0; 4])), 1);
        assert_eq!(s.push(rec(Kind::Change), Some(vec![0; 4])), 2);
        // 12 bytes of frames: the first goes.
        assert_eq!(s.push(rec(Kind::Change), Some(vec![0; 4])), 3);
        assert_eq!(s.list(0).iter().map(|r| r.seq).collect::<Vec<_>>(), [2, 3]);
        assert!(s.jpg(1).is_none());
        assert_eq!(s.jpg(2).unwrap().len(), 4);
        s.push(rec(Kind::Event), None);
        s.push(rec(Kind::Event), None);
        assert_eq!(
            s.list(0).iter().map(|r| r.seq).collect::<Vec<_>>(),
            [3, 4, 5],
            "at most 3"
        );
        assert_eq!(s.list(4).iter().map(|r| r.seq).collect::<Vec<_>>(), [5]);
    }
}
