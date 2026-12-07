//! Definitions of the supervised programs.

use std::path::{Path, PathBuf};

use crate::config::{Config, DISPLAY, DISPLAY_NUM, Desktop, Resolution, VNC_PORT};

pub const VNC_PASSWORD_FILE: &str = "/.password2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramSpec {
    pub name: String,
    pub argv: Vec<String>,
    /// `None` runs as root.
    pub user: Option<String>,
    pub env: Vec<(String, String)>,
    pub directory: Option<PathBuf>,
    /// Lower starts first; programs with equal priority start together.
    pub priority: i32,
    /// Part of the X group that `/api/reset` restarts.
    pub x_group: bool,
    pub autostart: bool,
    /// Path that must exist before programs with a higher priority start.
    pub ready_path: Option<PathBuf>,
    /// Stale files removed before each start.
    pub cleanup: Vec<PathBuf>,
}

impl ProgramSpec {
    fn new(name: &str, argv: Vec<String>, priority: i32) -> Self {
        Self {
            name: name.into(),
            argv,
            user: None,
            env: vec![("DISPLAY".into(), DISPLAY.into())],
            directory: None,
            priority,
            x_group: true,
            autostart: true,
            ready_path: None,
            cleanup: Vec::new(),
        }
    }

    fn for_desktop_user(mut self, cfg: &Config) -> Self {
        let home = cfg.home.display().to_string();
        if !cfg.is_root() {
            self.user = Some(cfg.user.clone());
        }
        self.directory = Some(cfg.home.clone());
        self.env.extend([
            ("HOME".into(), home),
            ("USER".into(), cfg.user.clone()),
            ("LOGNAME".into(), cfg.user.clone()),
            ("SHELL".into(), "/bin/bash".into()),
            (
                "XDG_RUNTIME_DIR".into(),
                cfg.runtime_dir().display().to_string(),
            ),
        ]);
        self
    }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

pub fn x_socket() -> PathBuf {
    PathBuf::from(format!("/tmp/.X11-unix/X{DISPLAY_NUM}"))
}

pub fn xvfb(res: Resolution) -> ProgramSpec {
    let mut p = ProgramSpec::new(
        "xvfb",
        strings(&[
            "/usr/bin/Xvfb",
            DISPLAY,
            "-screen",
            "0",
            &format!("{res}x24"),
            "-nolisten",
            "tcp",
        ]),
        10,
    );
    p.ready_path = Some(x_socket());
    p.cleanup = vec![
        PathBuf::from(format!("/tmp/.X{DISPLAY_NUM}-lock")),
        x_socket(),
    ];
    p
}

pub fn x11vnc(cfg: &Config, password_file: Option<&Path>) -> ProgramSpec {
    let mut argv = strings(&[
        "x11vnc",
        "-display",
        DISPLAY,
        "-xkb",
        "-forever",
        "-shared",
        "-repeat",
        "-capslock",
    ]);
    argv.extend(["-rfbport".into(), VNC_PORT.to_string()]);
    match password_file {
        Some(f) => argv.extend(["-rfbauth".into(), f.display().to_string()]),
        None => argv.push("-nopw".into()),
    }
    argv.extend(cfg.x11vnc_args.iter().cloned());
    ProgramSpec::new("x11vnc", argv, 20)
}

pub fn desktop(cfg: &Config) -> Vec<ProgramSpec> {
    match cfg.desktop {
        Desktop::Lxde => {
            let mut wm = strings(&["/usr/bin/openbox"]);
            wm.extend(cfg.openbox_args.iter().cloned());
            vec![
                ProgramSpec::new("wm", wm, 15).for_desktop_user(cfg),
                ProgramSpec::new(
                    "lxpanel",
                    strings(&["/usr/bin/lxpanel", "--profile", "LXDE"]),
                    15,
                )
                .for_desktop_user(cfg),
                ProgramSpec::new(
                    "pcmanfm",
                    strings(&["/usr/bin/pcmanfm", "--desktop", "--profile", "LXDE"]),
                    15,
                )
                .for_desktop_user(cfg),
            ]
        }
        Desktop::Lxqt => vec![
            ProgramSpec::new(
                "lxqt",
                strings(&[
                    "/usr/bin/dbus-launch",
                    "--exit-with-session",
                    "/usr/bin/startlxqt",
                ]),
                15,
            )
            .for_desktop_user(cfg),
        ],
        Desktop::Xfce4 => {
            vec![
                ProgramSpec::new("xfce4", strings(&["/usr/bin/startxfce4"]), 15)
                    .for_desktop_user(cfg),
            ]
        }
    }
}

/// The X group in start order: Xvfb, desktop session, x11vnc.
pub fn x_group(cfg: &Config, res: Resolution, password_file: Option<&Path>) -> Vec<ProgramSpec> {
    let mut v = vec![xvfb(res)];
    v.extend(desktop(cfg));
    v.push(x11vnc(cfg, password_file));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(vars: &[(&str, &str)]) -> Config {
        let m: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| m.get(k).cloned()).unwrap()
    }

    fn names(v: &[ProgramSpec]) -> Vec<&str> {
        v.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn lxde_group_order_and_args() {
        let c = cfg(&[
            ("OPENBOX_ARGS", "--startup /usr/bin/xterm"),
            ("X11VNC_ARGS", "-multiptr"),
        ]);
        let g = x_group(
            &c,
            Resolution {
                width: 1280,
                height: 720,
            },
            None,
        );
        assert_eq!(names(&g), ["xvfb", "wm", "lxpanel", "pcmanfm", "x11vnc"]);
        assert_eq!(g[0].argv[4], "1280x720x24");
        assert_eq!(
            g[1].argv,
            ["/usr/bin/openbox", "--startup", "/usr/bin/xterm"]
        );
        assert_eq!(g[1].user, None, "root desktop runs without privilege drop");
        let vnc = &g[4].argv;
        assert!(vnc.contains(&"-nopw".to_string()));
        assert_eq!(vnc.last().unwrap(), "-multiptr");
        assert!(
            g.iter()
                .all(|p| p.env.contains(&("DISPLAY".into(), ":1".into())))
        );
    }

    #[test]
    fn password_file_and_user() {
        let c = cfg(&[("USER", "doro")]);
        let g = x_group(
            &c,
            Resolution {
                width: 800,
                height: 600,
            },
            Some(Path::new(VNC_PASSWORD_FILE)),
        );
        let vnc = &g.last().unwrap().argv;
        assert!(vnc.windows(2).any(|w| w == ["-rfbauth", VNC_PASSWORD_FILE]));
        assert!(!vnc.contains(&"-nopw".to_string()));
        let wm = &g[1];
        assert_eq!(wm.user.as_deref(), Some("doro"));
        assert!(wm.env.contains(&("HOME".into(), "/home/doro".into())));
        assert_eq!(wm.directory.as_deref(), Some(Path::new("/home/doro")));
        assert_eq!(g[0].user, None, "Xvfb stays root");
    }

    #[test]
    fn other_flavors() {
        let g = x_group(
            &cfg(&[("VNCD_DESKTOP", "lxqt")]),
            Resolution {
                width: 800,
                height: 600,
            },
            None,
        );
        assert_eq!(names(&g), ["xvfb", "lxqt", "x11vnc"]);
        let g = x_group(
            &cfg(&[("VNCD_DESKTOP", "xfce4")]),
            Resolution {
                width: 800,
                height: 600,
            },
            None,
        );
        assert_eq!(names(&g), ["xvfb", "xfce4", "x11vnc"]);
        assert_eq!(g[1].argv, ["/usr/bin/startxfce4"]);
    }

    #[test]
    fn xvfb_waits_for_socket() {
        let x = xvfb(Resolution {
            width: 1,
            height: 1,
        });
        assert_eq!(x.ready_path, Some(PathBuf::from("/tmp/.X11-unix/X1")));
        assert!(x.cleanup.contains(&PathBuf::from("/tmp/.X1-lock")));
    }
}
