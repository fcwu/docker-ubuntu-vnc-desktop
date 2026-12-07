//! Live screen resize through RANDR with the `xrandr` command.
//!
//! Xvnc changes its framebuffer when the output's mode changes, and tells
//! VNC clients the new size. For a size that has no mode yet, a mode named
//! `WxH` is created and added to the output. The screen size is not set with
//! `--fb`: xrandr derives it from the mode, and GNOME's mutter turned the
//! output off when both changed in one call.

use crate::config::Resolution;

/// What `xrandr` (without arguments) reports about screen 0.
#[derive(Debug, PartialEq, Eq)]
pub struct Screen {
    pub output: String,
    pub current: Resolution,
    pub modes: Vec<String>,
}

pub fn mode_name(res: Resolution) -> String {
    res.to_string()
}

pub fn parse(text: &str) -> Option<Screen> {
    let mut lines = text.lines();
    let header = lines.next()?;
    let current = header.split(", ").find_map(|part| {
        let mut it = part.strip_prefix("current ")?.split(" x ");
        let w = it.next()?.trim().parse().ok()?;
        let h = it.next()?.trim().parse().ok()?;
        Some(Resolution {
            width: w,
            height: h,
        })
    })?;
    let mut output = None;
    let mut modes = Vec::new();
    for line in lines {
        if line.starts_with(' ') {
            if output.is_some()
                && let Some(m) = line.split_whitespace().next()
            {
                modes.push(m.to_string());
            }
            continue;
        }
        if output.is_some() {
            break;
        }
        let mut it = line.split_whitespace();
        let name = it.next();
        if matches!(it.next(), Some("connected" | "disconnected")) {
            output = name.map(str::to_string);
        }
    }
    Some(Screen {
        output: output?,
        current,
        modes,
    })
}

/// `xrandr` argument lists that switch `screen` to `res`.
pub fn plan(screen: &Screen, res: Resolution) -> Vec<Vec<String>> {
    let name = mode_name(res);
    let mut cmds = Vec::new();
    if !screen.modes.contains(&name) {
        // Blanking that a virtual screen accepts; the clock gives 60 Hz.
        let (w, h) = (res.width, res.height);
        let (ht, vt) = (w + 160, h + 30);
        let clock = format!("{:.2}", f64::from(ht) * f64::from(vt) * 60.0 / 1e6);
        let mut newmode = vec!["--newmode".to_string(), name.clone(), clock];
        newmode.extend(
            [w, w + 48, w + 80, ht, h, h + 3, h + 8, vt]
                .iter()
                .map(u32::to_string),
        );
        cmds.push(newmode);
        cmds.push(vec![
            "--addmode".into(),
            screen.output.clone(),
            name.clone(),
        ]);
    }
    cmds.push(vec![
        "--output".into(),
        screen.output.clone(),
        "--mode".into(),
        name,
    ]);
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;

    const XVNC: &str = "\
Screen 0: minimum 32 x 32, current 1024 x 768, maximum 32768 x 32768
VNC-0 connected primary 1024x768+0+0 0mm x 0mm
   1024x768      60.00*+
   1920x1200     60.00
   1280x720      60.00
";

    fn r(width: u32, height: u32) -> Resolution {
        Resolution { width, height }
    }

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_screen() {
        let s = parse(XVNC).unwrap();
        assert_eq!(s.output, "VNC-0");
        assert_eq!(s.current, r(1024, 768));
        assert_eq!(s.modes, ["1024x768", "1920x1200", "1280x720"]);
    }

    #[test]
    fn parses_disconnected_output_and_garbage() {
        let s = parse(
            "Screen 0: minimum 1 x 1, current 900 x 650, maximum 8 x 8\n\
             DUMMY0 disconnected primary\n   900x650 60.00*+\n",
        )
        .unwrap();
        assert_eq!(s.output, "DUMMY0");
        assert_eq!(s.current, r(900, 650));
        assert_eq!(parse(""), None);
        assert_eq!(parse("Screen 0: minimum 1 x 1\n"), None);
    }

    #[test]
    fn existing_mode_is_set_directly() {
        let s = parse(XVNC).unwrap();
        assert_eq!(
            plan(&s, r(1280, 720)),
            vec![args(&["--output", "VNC-0", "--mode", "1280x720"])]
        );
    }

    #[test]
    fn missing_mode_is_created_first() {
        let s = parse(XVNC).unwrap();
        let p = plan(&s, r(1600, 900));
        assert_eq!(p.len(), 3);
        assert_eq!(p[0][..2], args(&["--newmode", "1600x900"]));
        // clock, then 4 horizontal and 4 vertical timings
        assert_eq!(p[0].len(), 2 + 1 + 8);
        assert_eq!(
            p[0][3..],
            args(&["1600", "1648", "1680", "1760", "900", "903", "908", "930"])
        );
        assert_eq!(p[0][2], "98.21");
        assert_eq!(p[1], args(&["--addmode", "VNC-0", "1600x900"]));
        assert_eq!(p[2], args(&["--output", "VNC-0", "--mode", "1600x900"]));
        assert_eq!(mode_name(r(1600, 900)), "1600x900");
    }
}
