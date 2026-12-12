//! The `wait` agent tool and `POST /api/wait`: return when the screen
//! changes or settles, instead of taking screenshots in a loop.
//!
//! The display tells [`Agent::watch`] when something was drawn;
//! [`crate::settle`] decides whether that counts as a change.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agent::{Agent, Bounds, Picture, Screenshot};
use crate::settle::{Region, Thumb, Until, Waiter};

pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;
/// Below the tool-call timeouts of common MCP clients.
pub const MAX_TIMEOUT_MS: u64 = 60_000;
pub const DEFAULT_IDLE_MS: u64 = 1000;
pub const MIN_IDLE_MS: u64 = 100;
/// Least time between two pictures read from the display, so a video
/// does not keep a core busy.
const MIN_INTERVAL: Duration = Duration::from_millis(100);

/// What the agent last saw: the screen of the last screenshot the agent
/// API returned, for every caller together, since MCP has no sessions.
pub struct Seen(Mutex<Option<Thumb>>);

impl Seen {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub fn remember(&self, thumb: &Thumb) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(thumb.clone());
    }

    fn get(&self) -> Option<Thumb> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The process-wide record that `screenshot` and `wait` share.
pub static SEEN: Seen = Seen::new();

/// A request the caller has to fix; HTTP answers 400.
#[derive(Debug)]
pub struct BadRequest(pub String);

impl std::fmt::Display for BadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadRequest {}

fn bad(msg: impl Into<String>) -> anyhow::Error {
    BadRequest(msg.into()).into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum UntilName {
    Change,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Since {
    Screenshot,
    Now,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    until: UntilName,
    timeout_ms: Option<u64>,
    idle_ms: Option<u64>,
    since: Option<Since>,
    region: Option<Region>,
    #[serde(default)]
    screenshot: bool,
    max_width: Option<u32>,
    max_height: Option<u32>,
}

/// A checked wait request.
#[derive(Debug, Clone)]
pub struct Request {
    until: Until,
    timeout: Duration,
    since: Since,
    region: Option<Region>,
    screenshot: Option<Bounds>,
}

impl Request {
    /// Parse and check the JSON arguments; errors are [`BadRequest`].
    pub fn parse(args: Value) -> Result<Self> {
        let raw: Raw = serde_json::from_value(args).map_err(|e| bad(format!("{e}")))?;
        let timeout_ms = raw.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
        if !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms) {
            bail!(bad(format!(
                "timeout_ms must be 1 to {MAX_TIMEOUT_MS}, not {timeout_ms}"
            )));
        }
        let until = match raw.until {
            UntilName::Change => {
                if raw.idle_ms.is_some() {
                    bail!(bad("idle_ms is only for until \"idle\""));
                }
                Until::Change
            }
            UntilName::Idle => {
                if raw.since.is_some() {
                    bail!(bad("since is only for until \"change\""));
                }
                let idle_ms = raw.idle_ms.unwrap_or(DEFAULT_IDLE_MS);
                if idle_ms < MIN_IDLE_MS || idle_ms >= timeout_ms {
                    bail!(bad(format!(
                        "idle_ms must be at least {MIN_IDLE_MS} and below timeout_ms ({timeout_ms}), not {idle_ms}"
                    )));
                }
                Until::Idle(Duration::from_millis(idle_ms))
            }
        };
        if let Some(r) = raw.region
            && (r.width == 0 || r.height == 0)
        {
            bail!(bad("region must not be empty"));
        }
        if !raw.screenshot && (raw.max_width.is_some() || raw.max_height.is_some()) {
            bail!(bad(
                "max_width and max_height are only for screenshot: true"
            ));
        }
        if raw.max_width == Some(0) || raw.max_height == Some(0) {
            bail!(bad("max_width and max_height must be at least 1"));
        }
        Ok(Self {
            until,
            timeout: Duration::from_millis(timeout_ms),
            since: raw.since.unwrap_or(Since::Screenshot),
            region: raw.region,
            screenshot: raw.screenshot.then_some(Bounds {
                max_width: raw.max_width,
                max_height: raw.max_height,
            }),
        })
    }
}

pub struct Answer {
    pub timed_out: bool,
    pub changed: bool,
    pub elapsed_ms: u64,
    pub screen_width: u32,
    pub screen_height: u32,
    pub shot: Option<Screenshot>,
}

impl Answer {
    /// The answer without the picture.
    pub fn summary(&self) -> Value {
        json!({
            "timed_out": self.timed_out,
            "changed": self.changed,
            "elapsed_ms": self.elapsed_ms,
            "screen_width": self.screen_width,
            "screen_height": self.screen_height,
        })
    }

    /// The answer of `POST /api/wait`, with the picture as base64 PNG.
    pub fn json(&self) -> Value {
        let mut v = self.summary();
        if let Some(s) = &self.shot {
            v["image"] = json!(base64::engine::general_purpose::STANDARD.encode(&s.png));
            v["width"] = json!(s.width);
            v["height"] = json!(s.height);
        }
        v
    }
}

fn sleep_until(t: Instant) {
    let now = Instant::now();
    if t > now {
        std::thread::sleep(t - now);
    }
}

/// Wait as `req` says. Blocks; call from `spawn_blocking`.
pub fn run(agent: &dyn Agent, seen: &Seen, req: &Request) -> Result<Answer> {
    let start = Instant::now();
    let reference = match (req.until, req.since) {
        (Until::Change, Since::Screenshot) => seen.get(),
        _ => None,
    };
    let mut watch = agent.watch()?;
    let mut waiter = Waiter::new(req.until, req.region, reference, start, req.timeout);
    let mut latest: Option<Picture> = None;
    let mut last_read: Option<Instant> = None;
    let outcome = loop {
        if let Some(t) = last_read {
            sleep_until((t + MIN_INTERVAL).min(waiter.deadline()));
        }
        let deadline = waiter.deadline();
        if latest.is_some()
            && Instant::now() >= deadline
            && let Some(o) = waiter.tick(Instant::now())
        {
            break o;
        }
        let Some(p) = watch.next(deadline)? else {
            if let Some(o) = waiter.tick(Instant::now()) {
                break o;
            }
            continue;
        };
        last_read = Some(Instant::now());
        let thumb = Thumb::from_rgb(&p.rgb, p.width, p.height);
        if let Some(r) = req.region
            && !thumb.contains(r)
        {
            bail!(bad(format!(
                "region is outside the {}x{} screen",
                p.width, p.height
            )));
        }
        latest = Some(p);
        if let Some(o) = waiter.frame(thumb, Instant::now()) {
            break o;
        }
    };
    let Some(p) = latest else {
        bail!("the display sent no screen picture");
    };
    let shot = match req.screenshot {
        Some(bounds) => {
            let s = Screenshot::from_rgb(&p.rgb, p.width, p.height, bounds)?;
            seen.remember(&s.thumb);
            Some(s)
        }
        None => None,
    };
    Ok(Answer {
        timed_out: outcome.timed_out,
        changed: outcome.changed,
        elapsed_ms: u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX),
        screen_width: p.width,
        screen_height: p.height,
        shot,
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::agent::{Step, Watch, WindowList};

    pub const W: u32 = 64;
    pub const H: u32 = 48;

    pub fn gray(v: u8) -> Picture {
        Picture {
            width: W,
            height: H,
            rgb: vec![v; (W * H * 3) as usize],
        }
    }

    /// Pictures at fixed times after the watch was made.
    pub struct Script {
        start: Instant,
        frames: std::collections::VecDeque<(u64, Picture)>,
    }

    impl Script {
        pub fn new(frames: Vec<(u64, Picture)>) -> Self {
            Self {
                start: Instant::now(),
                frames: frames.into(),
            }
        }
    }

    impl Watch for Script {
        fn next(&mut self, deadline: Instant) -> Result<Option<Picture>> {
            let due = self
                .frames
                .front()
                .map(|(ms, _)| self.start + Duration::from_millis(*ms));
            match due {
                Some(t) if t <= deadline => {
                    sleep_until(t);
                    Ok(self.frames.pop_front().map(|(_, p)| p))
                }
                _ => {
                    sleep_until(deadline);
                    Ok(None)
                }
            }
        }
    }

    /// Agent whose watch plays a script.
    pub struct ScriptAgent(pub Mutex<Option<Vec<(u64, Picture)>>>);

    impl ScriptAgent {
        pub fn new(frames: Vec<(u64, Picture)>) -> Self {
            Self(Mutex::new(Some(frames)))
        }
    }

    impl Agent for ScriptAgent {
        fn screen_size(&self) -> Result<(u32, u32)> {
            Ok((W, H))
        }
        fn screenshot(&self, max: Bounds) -> Result<Screenshot> {
            Screenshot::from_rgb(&gray(200).rgb, W, H, max)
        }
        fn run(&self, _: &[Step]) -> Result<()> {
            Ok(())
        }
        fn windows(&self) -> Result<WindowList> {
            bail!("no windows")
        }
        fn watch(&self) -> Result<Box<dyn Watch>> {
            let frames = self.0.lock().unwrap().take().unwrap_or_default();
            Ok(Box::new(Script::new(frames)))
        }
    }

    fn req(v: Value) -> Request {
        Request::parse(v).unwrap()
    }

    fn parse_err(v: Value) -> String {
        let e = Request::parse(v).unwrap_err();
        assert!(e.is::<BadRequest>(), "{e:#}");
        e.to_string()
    }

    #[test]
    fn defaults() {
        let r = req(json!({"until": "idle"}));
        assert_eq!(r.until, Until::Idle(Duration::from_millis(1000)));
        assert_eq!(r.timeout, Duration::from_millis(10_000));
        assert!(r.screenshot.is_none() && r.region.is_none());
        let r = req(json!({"until": "change"}));
        assert_eq!((r.until, r.since), (Until::Change, Since::Screenshot));
    }

    #[test]
    fn rejects_bad_requests() {
        assert!(parse_err(json!({})).contains("until"));
        assert!(parse_err(json!({"until": "soon"})).contains("soon"));
        assert!(parse_err(json!({"until": "change", "timeout_ms": 0})).contains("timeout_ms"));
        assert!(parse_err(json!({"until": "change", "timeout_ms": 60_001})).contains("timeout_ms"));
        assert!(parse_err(json!({"until": "idle", "idle_ms": 50})).contains("idle_ms"));
        assert!(
            parse_err(json!({"until": "idle", "idle_ms": 2000, "timeout_ms": 2000}))
                .contains("idle_ms")
        );
        assert!(parse_err(json!({"until": "change", "idle_ms": 500})).contains("idle_ms"));
        assert!(parse_err(json!({"until": "idle", "since": "now"})).contains("since"));
        assert!(
            parse_err(
                json!({"until": "change", "region": {"x": 0, "y": 0, "width": 0, "height": 5}})
            )
            .contains("region")
        );
        assert!(parse_err(json!({"until": "change", "max_width": 100})).contains("screenshot"));
        assert!(parse_err(json!({"until": "change", "speed": 1})).contains("speed"));
    }

    #[test]
    fn change_times_out_on_a_still_screen() {
        let agent = ScriptAgent::new(vec![(0, gray(200)), (50, gray(201))]);
        let a = run(
            &agent,
            &Seen::new(),
            &req(json!({"until": "change", "since": "now", "timeout_ms": 300})),
        )
        .unwrap();
        assert!(a.timed_out && !a.changed && a.shot.is_none());
        assert!((300..600).contains(&a.elapsed_ms), "{}", a.elapsed_ms);
        assert_eq!((a.screen_width, a.screen_height), (W, H));
    }

    #[test]
    fn change_returns_on_the_first_change() {
        let agent = ScriptAgent::new(vec![(0, gray(200)), (150, gray(40))]);
        let a = run(
            &agent,
            &Seen::new(),
            &req(json!({"until": "change", "since": "now", "timeout_ms": 5000})),
        )
        .unwrap();
        assert!(!a.timed_out && a.changed);
        assert!((150..1000).contains(&a.elapsed_ms), "{}", a.elapsed_ms);
    }

    #[test]
    fn change_since_the_last_screenshot() {
        let seen = Seen::new();
        seen.remember(&Thumb::from_rgb(&gray(200).rgb, W, H));
        let agent = ScriptAgent::new(vec![(0, gray(40))]);
        let a = run(&agent, &seen, &req(json!({"until": "change"}))).unwrap();
        assert!(!a.timed_out && a.changed);
        assert!(a.elapsed_ms < 500, "{}", a.elapsed_ms);
    }

    #[test]
    fn since_now_ignores_the_last_screenshot() {
        let seen = Seen::new();
        seen.remember(&Thumb::from_rgb(&gray(200).rgb, W, H));
        let agent = ScriptAgent::new(vec![(0, gray(40))]);
        let a = run(
            &agent,
            &seen,
            &req(json!({"until": "change", "since": "now", "timeout_ms": 200})),
        )
        .unwrap();
        assert!(a.timed_out && !a.changed);
    }

    #[test]
    fn idle_after_the_screen_settles() {
        let agent = ScriptAgent::new(vec![
            (0, gray(200)),
            (120, gray(40)),
            (240, gray(200)),
            (360, gray(40)),
        ]);
        let a = run(
            &agent,
            &Seen::new(),
            &req(json!({"until": "idle", "idle_ms": 300, "timeout_ms": 5000})),
        )
        .unwrap();
        assert!(!a.timed_out && a.changed);
        assert!((660..1200).contains(&a.elapsed_ms), "{}", a.elapsed_ms);
    }

    #[test]
    fn idle_times_out_while_the_screen_keeps_changing() {
        let frames = (0..20)
            .map(|i| (i * 100, gray(if i % 2 == 0 { 200 } else { 40 })))
            .collect();
        let agent = ScriptAgent::new(frames);
        let a = run(
            &agent,
            &Seen::new(),
            &req(json!({"until": "idle", "idle_ms": 500, "timeout_ms": 800})),
        )
        .unwrap();
        assert!(a.timed_out && a.changed);
    }

    #[test]
    fn screenshot_is_returned_and_remembered() {
        let seen = Seen::new();
        let agent = ScriptAgent::new(vec![(0, gray(200))]);
        let a = run(
            &agent,
            &seen,
            &req(json!({"until": "idle", "idle_ms": 100, "timeout_ms": 1000,
                        "screenshot": true, "max_width": 32})),
        )
        .unwrap();
        let s = a.shot.as_ref().unwrap();
        assert_eq!((s.width, s.height), (32, 24));
        assert_eq!(seen.get(), Some(s.thumb.clone()));
        let v = a.json();
        assert_eq!(v["width"], 32);
        assert!(v["image"].as_str().unwrap().starts_with("iVBOR"));
        assert!(a.summary().get("image").is_none());
    }

    #[test]
    fn region_outside_the_screen_is_refused() {
        let agent = ScriptAgent::new(vec![(0, gray(200))]);
        let e = run(
            &agent,
            &Seen::new(),
            &req(
                json!({"until": "change", "region": {"x": 500, "y": 0, "width": 10, "height": 10}}),
            ),
        )
        .err()
        .unwrap();
        assert!(e.is::<BadRequest>(), "{e:#}");
    }

    #[test]
    fn no_picture_at_all() {
        let agent = ScriptAgent::new(vec![]);
        let e = run(
            &agent,
            &Seen::new(),
            &req(json!({"until": "change", "timeout_ms": 100})),
        )
        .err()
        .unwrap();
        assert!(!e.is::<BadRequest>());
    }
}
