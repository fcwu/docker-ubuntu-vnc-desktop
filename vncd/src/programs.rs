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

/// TigerVNC's Xvnc: the X server on `:1` and the VNC server on port 5900 in
/// one process. It changes its screen size through RANDR, which lets
/// `/api/reset` resize without restarting the desktop. Clients may not resize
/// it themselves, so the size `vncd` reports stays the real one.
pub fn xvnc(cfg: &Config, res: Resolution, password_file: Option<&Path>) -> ProgramSpec {
    let mut argv = strings(&[
        "/usr/bin/Xvnc",
        DISPLAY,
        "-geometry",
        &res.to_string(),
        "-depth",
        "24",
        "-nolisten",
        "tcp",
        "-AlwaysShared",
        "-AcceptSetDesktopSize=0",
    ]);
    argv.extend(["-rfbport".into(), VNC_PORT.to_string()]);
    match password_file {
        Some(f) => argv.extend([
            "-SecurityTypes".into(),
            "VncAuth".into(),
            "-rfbauth".into(),
            f.display().to_string(),
        ]),
        None => argv.extend(["-SecurityTypes".into(), "None".into()]),
    }
    argv.extend(cfg.xvnc_args.iter().cloned());
    let mut p = ProgramSpec::new("xvnc", argv, 10);
    p.ready_path = Some(x_socket());
    p.cleanup = vec![
        PathBuf::from(format!("/tmp/.X{DISPLAY_NUM}-lock")),
        x_socket(),
    ];
    p
}

pub fn desktop(cfg: &Config) -> Vec<ProgramSpec> {
    match cfg.desktop {
        Desktop::Gnome => gnome(cfg, Path::new(UBUNTU_XSESSION).exists()),
        Desktop::Xfce4 => {
            vec![
                ProgramSpec::new("xfce4", strings(&["/usr/bin/startxfce4"]), 15)
                    .for_desktop_user(cfg),
            ]
        }
    }
}

/// Present when the Ubuntu GNOME session is installed.
const UBUNTU_XSESSION: &str = "/usr/share/xsessions/ubuntu-xorg.desktop";
pub const SYSTEM_BUS_SOCKET: &str = "/run/dbus/system_bus_socket";

/// GNOME on X11 without systemd: a system bus first (gnome-shell and
/// gnome-settings-daemon call it at startup), then gnome-session, which
/// falls back to its non-systemd startup when systemd is not on the bus.
/// `ubuntu_session` selects the Ubuntu session and its look.
fn gnome(cfg: &Config, ubuntu_session: bool) -> Vec<ProgramSpec> {
    let mut bus = ProgramSpec::new(
        "dbus-system",
        strings(&[
            "/usr/bin/dbus-daemon",
            "--system",
            "--nofork",
            "--nopidfile",
        ]),
        12,
    );
    bus.ready_path = Some(PathBuf::from(SYSTEM_BUS_SOCKET));
    bus.cleanup = vec![PathBuf::from(SYSTEM_BUS_SOCKET)];

    // llvmpipe fails gnome-session's hardware acceleration check.
    let mut argv = strings(&[
        "/usr/bin/dbus-launch",
        "--exit-with-session",
        "/usr/bin/gnome-session",
        "--disable-acceleration-check",
    ]);
    let (current, mode) = if ubuntu_session {
        argv.push("--session=ubuntu".into());
        ("ubuntu:GNOME", "ubuntu")
    } else {
        ("GNOME", "user")
    };
    let mut session = ProgramSpec::new("gnome", argv, 15).for_desktop_user(cfg);
    session.env.extend(
        [
            ("XDG_CURRENT_DESKTOP", current),
            ("XDG_SESSION_DESKTOP", mode),
            ("GNOME_SHELL_SESSION_MODE", mode),
            ("XDG_SESSION_TYPE", "x11"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    vec![bus, session]
}

/// The X group in start order: Xvnc, then the desktop session.
pub fn x_group(cfg: &Config, res: Resolution, password_file: Option<&Path>) -> Vec<ProgramSpec> {
    let mut v = vec![xvnc(cfg, res, password_file)];
    v.extend(desktop(cfg));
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
    fn group_order_and_args() {
        let c = cfg(&[("XVNC_ARGS", "-ZlibLevel 1")]);
        let g = x_group(
            &c,
            Resolution {
                width: 1280,
                height: 720,
            },
            None,
        );
        assert_eq!(names(&g), ["xvnc", "xfce4"]);
        let x = &g[0].argv;
        assert_eq!(x[0], "/usr/bin/Xvnc");
        assert_eq!(x[1], ":1");
        assert!(x.windows(2).any(|w| w == ["-geometry", "1280x720"]));
        assert!(x.windows(2).any(|w| w == ["-rfbport", "5900"]));
        assert!(x.windows(2).any(|w| w == ["-SecurityTypes", "None"]));
        assert!(x.contains(&"-AcceptSetDesktopSize=0".to_string()));
        assert!(x.contains(&"-AlwaysShared".to_string()));
        assert_eq!(x[x.len() - 2..], ["-ZlibLevel", "1"]);
        assert_eq!(g[1].argv, ["/usr/bin/startxfce4"]);
        assert_eq!(g[1].user, None, "root desktop runs without privilege drop");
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
        let x = &g[0].argv;
        assert!(x.windows(2).any(|w| w == ["-SecurityTypes", "VncAuth"]));
        assert!(x.windows(2).any(|w| w == ["-rfbauth", VNC_PASSWORD_FILE]));
        assert!(!x.contains(&"None".to_string()));
        let session = &g[1];
        assert_eq!(session.user.as_deref(), Some("doro"));
        assert!(session.env.contains(&("HOME".into(), "/home/doro".into())));
        assert_eq!(session.directory.as_deref(), Some(Path::new("/home/doro")));
        assert_eq!(g[0].user, None, "Xvnc stays root");
    }

    #[test]
    fn gnome_group() {
        let g = x_group(
            &cfg(&[("VNCD_DESKTOP", "gnome")]),
            Resolution {
                width: 800,
                height: 600,
            },
            None,
        );
        assert_eq!(names(&g), ["xvnc", "dbus-system", "gnome"]);
    }

    #[test]
    fn gnome_sessions() {
        let c = cfg(&[("VNCD_DESKTOP", "gnome"), ("USER", "doro")]);
        let g = gnome(&c, true);
        assert_eq!(names(&g), vec!["dbus-system", "gnome"]);
        assert!(g[0].priority < g[1].priority, "system bus starts first");
        assert_eq!(
            g[0].ready_path.as_deref(),
            Some(Path::new(SYSTEM_BUS_SOCKET))
        );
        assert_eq!(g[0].user, None, "system bus runs as root");
        assert_eq!(g[1].user.as_deref(), Some("doro"));
        assert!(g[1].argv.contains(&"--session=ubuntu".to_string()));
        assert!(
            g[1].env
                .contains(&("XDG_CURRENT_DESKTOP".into(), "ubuntu:GNOME".into()))
        );

        let g = gnome(&c, false);
        assert!(!g[1].argv.iter().any(|a| a.starts_with("--session")));
        assert!(
            g[1].env
                .contains(&("XDG_CURRENT_DESKTOP".into(), "GNOME".into()))
        );
    }

    #[test]
    fn xvnc_waits_for_socket() {
        let x = xvnc(
            &cfg(&[]),
            Resolution {
                width: 1,
                height: 1,
            },
            None,
        );
        assert_eq!(x.ready_path, Some(PathBuf::from("/tmp/.X11-unix/X1")));
        assert!(x.cleanup.contains(&PathBuf::from("/tmp/.X1-lock")));
    }
}
