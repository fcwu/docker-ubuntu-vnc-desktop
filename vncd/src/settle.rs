//! Whether the screen changed or settled, decided on small grayscale
//! thumbnails so that a blinking text cursor or a panel clock does not
//! count.
//!
//! Nothing here knows about X, Wayland or HTTP: feed [`Waiter`] thumbnails
//! of the pictures the display hands out and it says when to stop. The
//! `wait` agent tool uses it, and screen recording can use the same
//! [`Until::Idle`] check to decide that a step's screen has settled.

use std::time::{Duration, Instant};

use serde::Deserialize;

/// Side of the square cells a picture is reduced to, in screen pixels.
pub const CELL: u32 = 8;
/// Change of a cell's mean gray value, out of 255, that counts.
pub const CELL_DELTA: u8 = 16;
/// Of every this many cells, one may change without the picture counting
/// as changed: about 16 cells, a 32x32 pixel square, on 1280x800.
pub const SPARE_CELLS_PER: usize = 1000;

/// A rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Mean gray value of each [`CELL`]x[`CELL`] cell of a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    /// Size of the picture in pixels.
    pub width: u32,
    pub height: u32,
    cols: u32,
    rows: u32,
    cells: Vec<u8>,
}

impl Thumb {
    /// Thumbnail of packed RGB, `width`x`height` pixels.
    pub fn from_rgb(rgb: &[u8], width: u32, height: u32) -> Self {
        let cols = width.div_ceil(CELL);
        let rows = height.div_ceil(CELL);
        let mut sums = vec![0u32; (cols * rows) as usize];
        let mut counts = vec![0u32; sums.len()];
        for y in 0..height {
            let row = (y / CELL * cols) as usize;
            let line = &rgb[(y * width * 3) as usize..((y + 1) * width * 3) as usize];
            for (x, px) in line.as_chunks::<3>().0.iter().enumerate() {
                // BT.601 luma in fixed point.
                let gray =
                    (77 * u32::from(px[0]) + 150 * u32::from(px[1]) + 29 * u32::from(px[2])) >> 8;
                let i = row + x / CELL as usize;
                sums[i] += gray;
                counts[i] += 1;
            }
        }
        let cells = sums
            .iter()
            .zip(&counts)
            .map(|(&s, &n)| ((s + n / 2) / n.max(1)) as u8)
            .collect();
        Self {
            width,
            height,
            cols,
            rows,
            cells,
        }
    }

    /// Cells covering `region`, clipped to the picture, as
    /// `(col0, row0, col1, row1)`; `None` when nothing is left.
    fn span(&self, region: Option<Region>) -> Option<(u32, u32, u32, u32)> {
        let Some(r) = region else {
            return Some((0, 0, self.cols, self.rows));
        };
        let x1 = r.x.saturating_add(r.width).min(self.width);
        let y1 = r.y.saturating_add(r.height).min(self.height);
        if r.x >= x1 || r.y >= y1 {
            return None;
        }
        Some((r.x / CELL, r.y / CELL, x1.div_ceil(CELL), y1.div_ceil(CELL)))
    }

    /// Whether `self` and `other` differ in `region` (the whole picture
    /// when `None`) by more than the cursor-sized allowance. Pictures of
    /// different sizes always differ.
    pub fn differs(&self, other: &Thumb, region: Option<Region>) -> bool {
        if (self.width, self.height) != (other.width, other.height) {
            return true;
        }
        let Some((c0, r0, c1, r1)) = self.span(region) else {
            return false;
        };
        let total = ((c1 - c0) * (r1 - r0)) as usize;
        let spare = total / SPARE_CELLS_PER;
        let mut changed = 0;
        for row in r0..r1 {
            let at = (row * self.cols) as usize;
            let (a, b) = (
                &self.cells[at + c0 as usize..at + c1 as usize],
                &other.cells[at + c0 as usize..at + c1 as usize],
            );
            changed += a
                .iter()
                .zip(b)
                .filter(|(x, y)| x.abs_diff(**y) >= CELL_DELTA)
                .count();
            if changed > spare {
                return true;
            }
        }
        false
    }

    /// Percent of cells whose gray value changed by [`CELL_DELTA`] or
    /// more, for recording, which keeps a frame above a set percentage.
    /// Pictures of different sizes differ completely.
    pub fn changed_percent(&self, other: &Thumb) -> f64 {
        if (self.width, self.height) != (other.width, other.height) || self.cells.is_empty() {
            return 100.0;
        }
        let changed = self
            .cells
            .iter()
            .zip(&other.cells)
            .filter(|(x, y)| x.abs_diff(**y) >= CELL_DELTA)
            .count();
        changed as f64 * 100.0 / self.cells.len() as f64
    }

    /// Whether `region` covers any of the picture.
    pub fn contains(&self, region: Region) -> bool {
        self.span(Some(region)).is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Until {
    /// The first picture that differs from the reference.
    Change,
    /// The screen has not changed for this long.
    Idle(Duration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub timed_out: bool,
    /// Whether any change was seen.
    pub changed: bool,
    pub elapsed: Duration,
}

/// The state of one wait. Call [`Waiter::frame`] with each picture and
/// [`Waiter::tick`] when [`Waiter::deadline`] passed without one; either
/// returns the outcome once the wait is over.
#[derive(Debug)]
pub struct Waiter {
    until: Until,
    region: Option<Region>,
    start: Instant,
    timeout_at: Instant,
    reference: Option<Thumb>,
    last_change: Instant,
    changed: bool,
}

impl Waiter {
    /// `reference` is what the screen is compared with; `None` takes the
    /// first picture.
    pub fn new(
        until: Until,
        region: Option<Region>,
        reference: Option<Thumb>,
        start: Instant,
        timeout: Duration,
    ) -> Self {
        Self {
            until,
            region,
            start,
            timeout_at: start + timeout,
            reference,
            last_change: start,
            changed: false,
        }
    }

    /// When to call [`Waiter::tick`] if no picture came.
    pub fn deadline(&self) -> Instant {
        match self.until {
            Until::Change => self.timeout_at,
            Until::Idle(idle) => (self.last_change + idle).min(self.timeout_at),
        }
    }

    pub fn frame(&mut self, thumb: Thumb, now: Instant) -> Option<Outcome> {
        match &self.reference {
            None => self.reference = Some(thumb),
            Some(r) if r.differs(&thumb, self.region) => {
                self.reference = Some(thumb);
                self.changed = true;
                self.last_change = now;
                if self.until == Until::Change {
                    return Some(self.outcome(false, now));
                }
            }
            Some(_) => {}
        }
        self.tick(now)
    }

    pub fn tick(&mut self, now: Instant) -> Option<Outcome> {
        if let Until::Idle(idle) = self.until
            && now >= self.last_change + idle
        {
            return Some(self.outcome(false, now));
        }
        (now >= self.timeout_at).then(|| self.outcome(true, now))
    }

    fn outcome(&self, timed_out: bool, now: Instant) -> Outcome {
        Outcome {
            timed_out,
            changed: self.changed,
            elapsed: now.saturating_duration_since(self.start),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 1280;
    const H: u32 = 800;

    /// A light-gray screen.
    fn screen() -> Vec<u8> {
        vec![220; (W * H * 3) as usize]
    }

    fn fill(rgb: &mut [u8], x: u32, y: u32, w: u32, h: u32, v: u8) {
        for yy in y..y + h {
            for xx in x..x + w {
                let p = ((yy * W + xx) * 3) as usize;
                rgb[p..p + 3].fill(v);
            }
        }
    }

    fn thumb(rgb: &[u8]) -> Thumb {
        Thumb::from_rgb(rgb, W, H)
    }

    #[test]
    fn mean_gray_per_cell() {
        let mut rgb = vec![0u8; 16 * 8 * 3];
        // Left cell pure red, right cell white.
        for y in 0..8 {
            for x in 0..16 {
                let p = (y * 16 + x) * 3;
                let px = if x < 8 { [255, 0, 0] } else { [255, 255, 255] };
                rgb[p..p + 3].copy_from_slice(&px);
            }
        }
        let t = Thumb::from_rgb(&rgb, 16, 8);
        assert_eq!((t.cols, t.rows), (2, 1));
        assert!((70..=80).contains(&t.cells[0]), "{}", t.cells[0]);
        assert_eq!(t.cells[1], 255);
    }

    #[test]
    fn partial_cells_at_the_edges() {
        let t = Thumb::from_rgb(&vec![100; 10 * 9 * 3], 10, 9);
        assert_eq!((t.cols, t.rows), (2, 2));
        assert!(t.cells.iter().all(|&c| c == 100));
    }

    #[test]
    fn same_picture_does_not_differ() {
        assert!(!thumb(&screen()).differs(&thumb(&screen()), None));
    }

    #[test]
    fn blinking_cursor_does_not_count() {
        let a = screen();
        let mut b = screen();
        // A 2x17 text cursor across cell borders.
        fill(&mut b, 403, 205, 2, 17, 0);
        assert!(!thumb(&a).differs(&thumb(&b), None));
    }

    #[test]
    fn clock_digits_do_not_count() {
        let a = screen();
        let mut b = screen();
        // Two digits of a panel clock, 7x12 each.
        fill(&mut b, 1230, 6, 7, 12, 30);
        fill(&mut b, 1240, 6, 7, 12, 30);
        assert!(!thumb(&a).differs(&thumb(&b), None));
    }

    #[test]
    fn dialog_counts() {
        let a = screen();
        let mut b = screen();
        fill(&mut b, 500, 300, 300, 150, 40);
        assert!(thumb(&a).differs(&thumb(&b), None));
    }

    #[test]
    fn faint_change_does_not_count() {
        let a = screen();
        let mut b = screen();
        fill(&mut b, 0, 0, W, H, 230);
        assert!(!thumb(&a).differs(&thumb(&b), None));
    }

    #[test]
    fn size_change_counts() {
        let a = thumb(&screen());
        let b = Thumb::from_rgb(&vec![220; 640 * 480 * 3], 640, 480);
        assert!(a.differs(&b, None));
    }

    #[test]
    fn region_sees_small_changes_inside_only() {
        let a = screen();
        let mut b = screen();
        // A progress bar growing by 4 pixels.
        fill(&mut b, 600, 400, 4, 8, 0);
        let bar = Region {
            x: 500,
            y: 396,
            width: 200,
            height: 16,
        };
        let elsewhere = Region {
            x: 0,
            y: 0,
            width: 300,
            height: 300,
        };
        assert!(!thumb(&a).differs(&thumb(&b), None));
        assert!(thumb(&a).differs(&thumb(&b), Some(bar)));
        assert!(!thumb(&a).differs(&thumb(&b), Some(elsewhere)));
    }

    #[test]
    fn changed_percent_counts_cells() {
        let a = thumb(&screen());
        assert_eq!(a.changed_percent(&a), 0.0);
        let mut faint = screen();
        fill(&mut faint, 0, 0, W, H, 230);
        assert_eq!(a.changed_percent(&thumb(&faint)), 0.0);
        // The cursor and the clock stay far below recording's 0.1%.
        let mut noise = screen();
        fill(&mut noise, 403, 205, 2, 17, 0);
        fill(&mut noise, 1230, 6, 7, 12, 30);
        fill(&mut noise, 1240, 6, 7, 12, 30);
        assert!(a.changed_percent(&thumb(&noise)) < 0.1);
        // A 104x80 menu on cell borders: 13x10 of the 160x100 cells.
        let mut menu = screen();
        fill(&mut menu, 400, 240, 104, 80, 255);
        fill(&mut menu, 400, 240, 104, 80, 60);
        assert!((a.changed_percent(&thumb(&menu)) - 0.8125).abs() < 1e-9);
        let small = Thumb::from_rgb(&vec![220; 640 * 480 * 3], 640, 480);
        assert_eq!(a.changed_percent(&small), 100.0);
    }

    #[test]
    fn region_outside_the_screen() {
        let t = thumb(&screen());
        let off = Region {
            x: W,
            y: 0,
            width: 10,
            height: 10,
        };
        assert!(!t.contains(off));
        let empty = Region {
            x: 0,
            y: 0,
            width: 0,
            height: 10,
        };
        assert!(!t.contains(empty));
        let clipped = Region {
            x: W - 4,
            y: H - 4,
            width: 100,
            height: 100,
        };
        assert!(t.contains(clipped));
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn dialog() -> Thumb {
        let mut b = screen();
        fill(&mut b, 500, 300, 300, 150, 40);
        thumb(&b)
    }

    #[test]
    fn change_from_the_first_picture() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Change, None, None, t0, ms(1000));
        assert_eq!(w.deadline(), t0 + ms(1000));
        assert_eq!(w.frame(thumb(&screen()), t0 + ms(10)), None);
        assert_eq!(w.frame(thumb(&screen()), t0 + ms(20)), None);
        let o = w.frame(dialog(), t0 + ms(300)).unwrap();
        assert_eq!(
            o,
            Outcome {
                timed_out: false,
                changed: true,
                elapsed: ms(300)
            }
        );
    }

    #[test]
    fn change_from_a_reference() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Change, None, Some(thumb(&screen())), t0, ms(1000));
        let o = w.frame(dialog(), t0 + ms(5)).unwrap();
        assert!(o.changed && !o.timed_out);
    }

    #[test]
    fn change_times_out() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Change, None, None, t0, ms(1000));
        assert_eq!(w.frame(thumb(&screen()), t0), None);
        assert_eq!(w.tick(t0 + ms(999)), None);
        let o = w.tick(t0 + ms(1000)).unwrap();
        assert_eq!(
            o,
            Outcome {
                timed_out: true,
                changed: false,
                elapsed: ms(1000)
            }
        );
    }

    #[test]
    fn idle_on_a_still_screen() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Idle(ms(500)), None, None, t0, ms(5000));
        assert_eq!(w.frame(thumb(&screen()), t0 + ms(10)), None);
        assert_eq!(w.deadline(), t0 + ms(500));
        assert_eq!(w.tick(t0 + ms(499)), None);
        let o = w.tick(t0 + ms(500)).unwrap();
        assert!(!o.timed_out && !o.changed);
    }

    #[test]
    fn idle_restarts_on_change() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Idle(ms(500)), None, None, t0, ms(5000));
        assert_eq!(w.frame(thumb(&screen()), t0), None);
        assert_eq!(w.frame(dialog(), t0 + ms(400)), None);
        assert_eq!(w.deadline(), t0 + ms(900));
        assert_eq!(w.tick(t0 + ms(899)), None);
        let o = w.tick(t0 + ms(900)).unwrap();
        assert!(!o.timed_out && o.changed);
        assert_eq!(o.elapsed, ms(900));
    }

    #[test]
    fn idle_ignores_a_blinking_cursor() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Idle(ms(500)), None, None, t0, ms(5000));
        let mut on = screen();
        fill(&mut on, 403, 205, 2, 17, 0);
        assert_eq!(w.frame(thumb(&screen()), t0), None);
        assert_eq!(w.frame(thumb(&on), t0 + ms(250)), None);
        let o = w.frame(thumb(&screen()), t0 + ms(500)).unwrap();
        assert!(!o.timed_out && !o.changed);
    }

    #[test]
    fn idle_compares_with_the_last_change_not_the_last_picture() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Idle(ms(500)), None, None, t0, ms(5000));
        assert_eq!(w.frame(thumb(&screen()), t0), None);
        // A slow fade: each step is faint, together they are not.
        let mut now = t0;
        for v in [212u8, 204, 196, 188, 180] {
            now += ms(100);
            assert_eq!(w.frame(thumb(&vec![v; (W * H * 3) as usize]), now), None);
        }
        assert!(w.changed);
        // The last change was at 188, 400 ms in.
        assert_eq!(w.deadline(), t0 + ms(900));
    }

    #[test]
    fn idle_times_out_while_busy() {
        let t0 = Instant::now();
        let mut w = Waiter::new(Until::Idle(ms(500)), None, None, t0, ms(1000));
        assert_eq!(w.frame(thumb(&screen()), t0), None);
        assert_eq!(w.frame(dialog(), t0 + ms(800)), None);
        assert_eq!(w.deadline(), t0 + ms(1000));
        let o = w.tick(t0 + ms(1000)).unwrap();
        assert!(o.timed_out && o.changed);
    }
}
