//! Agent operations on GNOME Shell: screenshots from the screen cast, input
//! through Mutter's remote desktop session, text and windows through the
//! vncd shell extension.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use tracing::{debug, warn};

use super::Gnome;
use super::mutter::{AXIS_HORIZONTAL, AXIS_VERTICAL, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use super::screen::Screen;
use crate::agent::{self, Agent, Picture, PixelFormat, Step, Watch, Window, WindowList};
use crate::webrtc::capture::Frame;

/// How long keys sent to Mutter take to reach the focused program.
const KEYS_SETTLE: Duration = Duration::from_millis(50);

pub struct GnomeAgent {
    gnome: Arc<Gnome>,
    rt: tokio::runtime::Handle,
}

impl GnomeAgent {
    pub fn new(gnome: Arc<Gnome>) -> Self {
        Self {
            gnome,
            rt: tokio::runtime::Handle::current(),
        }
    }

    fn block<T>(&self, f: impl std::future::Future<Output = Result<T>>) -> Result<T> {
        self.rt.block_on(f)
    }

    fn frame(&self) -> Result<Arc<Frame>> {
        if let Some((_, f)) = self.gnome.screen.latest() {
            return Ok(f);
        }
        self.gnome
            .screen
            .wait_after(0, Instant::now() + Duration::from_secs(2))
            .map(|(_, f)| f)
            .context("GNOME Shell sent no screen picture in time")
    }

    async fn step(&self, step: &Step) -> Result<()> {
        let g = &self.gnome;
        match step {
            Step::Motion(x, y) => g.motion(f64::from(*x), f64::from(*y)).await?,
            Step::Button(b, press) => match b {
                1 => g.button(BTN_LEFT, *press).await?,
                2 => g.button(BTN_MIDDLE, *press).await?,
                3 => g.button(BTN_RIGHT, *press).await?,
                4..=7 => {
                    if *press {
                        let axis = if *b <= 5 {
                            AXIS_VERTICAL
                        } else {
                            AXIS_HORIZONTAL
                        };
                        let steps = if b % 2 == 0 { -1 } else { 1 };
                        g.axis(axis, steps).await?;
                    }
                }
                _ => bail!("unknown button {b}"),
            },
            Step::Chord(syms) => {
                for &s in syms {
                    g.key(s, true).await?;
                }
                for &s in syms.iter().rev() {
                    g.key(s, false).await?;
                }
            }
            Step::Text(syms) => {
                for &s in syms {
                    g.key(s, true).await?;
                    g.key(s, false).await?;
                }
            }
            Step::Sleep(d) => tokio::time::sleep(*d).await,
        }
        Ok(())
    }
}

/// Characters every layout has as keys; Mutter finds no key for the rest.
pub fn on_keyboard(c: char) -> bool {
    c.is_ascii_graphic() || matches!(c, ' ' | '\n' | '\t')
}

/// Split text into runs typed with keys (`true`) and runs committed through
/// the input method (`false`), keeping each character's keysym.
pub fn runs(text: &str, syms: &[u32]) -> Vec<(bool, String, Vec<u32>)> {
    let mut out: Vec<(bool, String, Vec<u32>)> = Vec::new();
    for (c, &s) in text.chars().zip(syms) {
        let keys = on_keyboard(c);
        match out.last_mut() {
            Some((k, t, v)) if *k == keys => {
                t.push(c);
                v.push(s);
            }
            _ => out.push((keys, c.to_string(), vec![s])),
        }
    }
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShellWindow {
    id: u32,
    title: String,
    app_id: String,
    focus: bool,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

pub fn parse_windows(json: &str) -> Result<WindowList> {
    let list: Vec<ShellWindow> = serde_json::from_str(json).context("bad window list")?;
    Ok(WindowList {
        active: list.iter().find(|w| w.focus).map(|w| w.id),
        windows: list
            .into_iter()
            .map(|w| Window {
                id: w.id,
                title: w.title,
                class: w.app_id,
                x: Some(w.x),
                y: Some(w.y),
                width: Some(w.width),
                height: Some(w.height),
            })
            .collect(),
    })
}

/// The screen as it changes: the screen cast sends a frame after each
/// change.
struct GnomeWatch {
    screen: Arc<Screen>,
    /// Sequence number of the last frame handed out.
    seq: Option<u64>,
}

impl Watch for GnomeWatch {
    fn next(&mut self, deadline: Instant) -> Result<Option<Picture>> {
        let next = match self.seq {
            None => self
                .screen
                .latest()
                .or_else(|| self.screen.wait_after(0, deadline)),
            Some(seq) => self.screen.wait_after(seq, deadline),
        };
        let Some((seq, f)) = next else {
            return Ok(None);
        };
        self.seq = Some(seq);
        Ok(Some(Picture {
            width: f.width,
            height: f.height,
            rgb: frame_rgb(&f)?,
        }))
    }
}

fn frame_rgb(f: &Frame) -> Result<Vec<u8>> {
    let format = PixelFormat {
        bits_per_pixel: 32,
        msb_first: false,
        red_mask: 0x00ff_0000,
        green_mask: 0x0000_ff00,
        blue_mask: 0x0000_00ff,
    };
    agent::to_rgb(&f.data, f.width, f.height, f.width as usize * 4, format)
}

impl Agent for GnomeAgent {
    fn screen_size(&self) -> Result<(u32, u32)> {
        let f = self.frame()?;
        Ok((f.width, f.height))
    }

    fn picture(&self) -> Result<Picture> {
        let f = self.frame()?;
        Ok(Picture {
            width: f.width,
            height: f.height,
            rgb: frame_rgb(&f)?,
        })
    }

    fn watch(&self) -> Result<Box<dyn Watch>> {
        Ok(Box::new(GnomeWatch {
            screen: self.gnome.screen.clone(),
            seq: None,
        }))
    }

    fn run(&self, steps: &[Step]) -> Result<()> {
        self.block(async {
            for s in steps {
                self.step(s).await?;
            }
            Ok(())
        })
    }

    fn windows(&self) -> Result<WindowList> {
        parse_windows(&self.block(self.gnome.windows_json())?)
    }

    fn type_text(&self, syms: Vec<u32>, text: &str) -> Result<()> {
        self.block(async {
            let mut keys_sent = false;
            for (keys, run, syms) in runs(text, &syms) {
                if !keys {
                    // Mutter handles keys on its input thread, the commit on
                    // the main thread: let the keys land first.
                    if keys_sent {
                        tokio::time::sleep(KEYS_SETTLE).await;
                    }
                    if self.gnome.commit_text(&run).await? {
                        debug!("committed {} characters", run.chars().count());
                        continue;
                    }
                    warn!("no program has text input focus; typing {run:?} as keysyms");
                }
                self.step(&Step::Text(syms)).await?;
                keys_sent = true;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_text_by_how_it_is_typed() {
        let text = "aA中文 hi!測\n";
        let syms: Vec<u32> = text
            .chars()
            .map(|c| agent::char_keysym(c).unwrap())
            .collect();
        let r = runs(text, &syms);
        let shape: Vec<(bool, &str)> = r.iter().map(|(k, t, _)| (*k, t.as_str())).collect();
        assert_eq!(
            shape,
            [
                (true, "aA"),
                (false, "中文"),
                (true, " hi!"),
                (false, "測"),
                (true, "\n")
            ]
        );
        assert_eq!(r[0].2, [0x61, 0x41]);
        assert_eq!(
            r.iter().map(|x| x.2.len()).sum::<usize>(),
            text.chars().count()
        );
    }

    #[test]
    fn window_list_from_the_extension() {
        let l = parse_windows(
            r#"[{"id":3,"title":"Terminal","appId":"org.gnome.Terminal","focus":false,"x":10,"y":20,"width":700,"height":500},
                {"id":5,"title":"New Tab - Chromium","appId":"chromium","focus":true,"x":0,"y":32,"width":1024,"height":736}]"#,
        )
        .unwrap();
        assert_eq!(l.active, Some(5));
        assert_eq!(l.windows.len(), 2);
        assert_eq!(l.windows[0].class, "org.gnome.Terminal");
        assert_eq!((l.windows[1].x, l.windows[1].width), (Some(0), Some(1024)));
        assert!(parse_windows("nope").is_err());
    }
}
