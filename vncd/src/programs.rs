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
        browser_api_env(cfg, &mut self.env);
        self
    }
}

/// Tells the Chromium wrapper (`/etc/chromium.d/vncd-remote-debugging`) to
/// serve the DevTools protocol for the Browser API.
pub const BROWSER_API_ENV: &str = "DESKDUET_BROWSER_API";

fn browser_api_env(cfg: &Config, env: &mut Vec<(String, String)>) {
    if cfg.agent_api && !env.iter().any(|(k, _)| k == BROWSER_API_ENV) {
        env.push((BROWSER_API_ENV.into(), "1".into()));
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
        Desktop::Labwc => labwc(cfg, None),
        Desktop::GnomeWayland => gnome_wayland(cfg),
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

/// Name of labwc's Wayland socket in the runtime directory.
pub const WAYLAND_DISPLAY: &str = "wayland-0";

/// The session bus of the desktop user, in its runtime directory.
pub fn session_bus_socket(cfg: &Config) -> PathBuf {
    cfg.runtime_dir().join("bus")
}

/// Xwayland's display in the labwc flavor: labwc starts Xwayland on the first
/// free display, and the container has no other X server.
pub const XWAYLAND_DISPLAY: &str = ":0";

/// Point an extra program from conf.d at the desktop. It comes with
/// `DISPLAY=:1`, which exists only in the X11 flavors; on Wayland it gets
/// the compositor's socket, the session bus and Xwayland's display instead.
pub fn extra_program_env(cfg: &Config, spec: &mut ProgramSpec) {
    browser_api_env(cfg, &mut spec.env);
    if !cfg.desktop.is_wayland() {
        return;
    }
    spec.env.retain(|(k, _)| k != "DISPLAY");
    spec.env.extend([
        ("DISPLAY".into(), XWAYLAND_DISPLAY.into()),
        ("WAYLAND_DISPLAY".into(), WAYLAND_DISPLAY.into()),
        (
            "XDG_RUNTIME_DIR".into(),
            cfg.runtime_dir().display().to_string(),
        ),
        (
            "DBUS_SESSION_BUS_ADDRESS".into(),
            format!("unix:path={}", session_bus_socket(cfg).display()),
        ),
    ]);
    if cfg.desktop == Desktop::GnomeWayland {
        spec.env.push((
            "XAUTHORITY".into(),
            xwayland_auth_link(cfg).display().to_string(),
        ));
    }
}

/// A command that an agent runs with the MCP `exec` tool: `sh -c` as the
/// desktop user, in their home, with the environment of the desktop's
/// programs. Not supervised.
pub fn agent_command(cfg: &Config, command: &str) -> ProgramSpec {
    let mut p =
        ProgramSpec::new("exec", strings(&["/bin/sh", "-c", command]), 0).for_desktop_user(cfg);
    p.x_group = false;
    p.autostart = false;
    extra_program_env(cfg, &mut p);
    p
}

/// Chromium on the desktop as the desktop user, for the Browser API. It is
/// started on demand and not supervised: the user may close it.
pub fn browser(cfg: &Config) -> ProgramSpec {
    let mut p =
        ProgramSpec::new("chromium", strings(&["/usr/bin/chromium"]), 0).for_desktop_user(cfg);
    p.x_group = false;
    extra_program_env(cfg, &mut p);
    p
}

/// GNOME Shell gives Xwayland a cookie file with a random name in the
/// runtime directory. `vncd` keeps this link pointing at the current one,
/// so X11 programs started outside the shell can connect.
pub fn xwayland_auth_link(cfg: &Config) -> PathBuf {
    cfg.runtime_dir().join("vncd-xauthority")
}

/// Wayland socket that labwc creates.
pub fn wayland_socket(cfg: &Config) -> PathBuf {
    cfg.runtime_dir().join(WAYLAND_DISPLAY)
}

/// A program of the Wayland desktop: runs as the desktop user with the session
/// bus, and without the X display `:1` that Xvnc would provide. labwc sets
/// `DISPLAY` for its children once Xwayland is up.
fn wayland_program(cfg: &Config, name: &str, argv: &[&str], priority: i32) -> ProgramSpec {
    let mut p = ProgramSpec::new(name, strings(argv), priority).for_desktop_user(cfg);
    p.env.retain(|(k, _)| k != "DISPLAY");
    p.env.push((
        "DBUS_SESSION_BUS_ADDRESS".into(),
        format!("unix:path={}", session_bus_socket(cfg).display()),
    ));
    p.x_group = false;
    p
}

/// labwc on the wlroots headless backend with the pixman renderer, so it needs
/// neither a GPU nor input devices, plus what a session needs without systemd:
/// a session bus, PipeWire with its session manager and PulseAudio server, and
/// wayvnc on the VNC port once labwc's socket exists. `/api/reset` restarts
/// only labwc and wayvnc. `wayvnc_config` holds the listening address and the
/// credentials (see `setup`).
fn labwc(cfg: &Config, wayvnc_config: Option<&Path>) -> Vec<ProgramSpec> {
    let rt = cfg.runtime_dir();
    let bus = session_bus(cfg);

    let mut labwc = wayland_program(cfg, "labwc", &["/usr/bin/labwc"], 15);
    labwc.env.extend(
        [
            ("WLR_BACKENDS", "headless"),
            ("WLR_RENDERER", "pixman"),
            ("WLR_LIBINPUT_NO_DEVICES", "1"),
            ("WLR_HEADLESS_OUTPUTS", "1"),
            ("XDG_SESSION_TYPE", "wayland"),
            ("XDG_CURRENT_DESKTOP", "labwc:wlroots"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    labwc.ready_path = Some(wayland_socket(cfg));
    labwc.cleanup = vec![
        wayland_socket(cfg),
        rt.join(format!("{WAYLAND_DISPLAY}.lock")),
    ];
    labwc.x_group = true;

    // VNC clients may not resize the screen; the size comes from vncd.
    let port = VNC_PORT.to_string();
    let conf = wayvnc_config.map(|p| p.display().to_string());
    let args: Vec<&str> = match &conf {
        Some(c) => vec!["/usr/bin/wayvnc", "--disable-resizing", "--config", c],
        None => vec!["/usr/bin/wayvnc", "--disable-resizing", "0.0.0.0", &port],
    };
    let mut wayvnc = wayland_program(cfg, "wayvnc", &args, 16);
    wayvnc
        .env
        .push(("WAYLAND_DISPLAY".into(), WAYLAND_DISPLAY.into()));
    wayvnc.x_group = true;

    let mut v = vec![bus];
    v.extend(sound_server(cfg));
    v.extend([labwc, wayvnc]);
    v
}

/// Present once `vncd logind` owns `org.freedesktop.login1`.
pub const LOGIND_READY: &str = "/run/vncd-login1";
/// Config of the session bus in GNOME on Wayland: it lets root, and so
/// `vncd`, talk to GNOME Shell.
pub const SESSION_BUS_CONFIG: &str = "/etc/vncd/session-bus.conf";
/// Settings daemons GNOME Shell needs without gnome-session.
const GNOME_SETTINGS_DAEMONS: &[&str] = &[
    "gsd-xsettings",
    "gsd-keyboard",
    "gsd-media-keys",
    "gsd-a11y-settings",
    "gsd-sound",
    "gsd-housekeeping",
];

/// GNOME Shell as a headless Wayland compositor, without gnome-session and
/// systemd: a system bus with the logind stand-in of `vncd`, the session bus,
/// PipeWire, the shell in the Ubuntu session mode and the settings daemons.
/// The VNC server is part of `vncd`. `/api/reset` restarts the shell and the
/// settings daemons.
fn gnome_wayland(cfg: &Config) -> Vec<ProgramSpec> {
    let mut v = gnome(cfg, true);
    v.truncate(1);
    let mut logind = ProgramSpec::new(
        "logind",
        strings(&["/usr/local/bin/vncd", "logind", &cfg.user]),
        13,
    );
    logind.env.clear();
    logind.x_group = false;
    logind.ready_path = Some(PathBuf::from(LOGIND_READY));
    logind.cleanup = vec![PathBuf::from(LOGIND_READY)];
    v.push(logind);

    let mut bus = session_bus(cfg);
    let conf = format!("--config-file={SESSION_BUS_CONFIG}");
    bus.argv[1] = conf;
    v.push(bus);
    v.extend(sound_server(cfg));

    let mut shell = wayland_program(
        cfg,
        "gnome-shell",
        &["/usr/bin/gnome-shell", "--headless", "--wayland"],
        15,
    );
    shell.env.extend(
        [
            ("XDG_SESSION_TYPE", "wayland"),
            ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"),
            ("XDG_SESSION_DESKTOP", "ubuntu"),
            ("GNOME_SHELL_SESSION_MODE", "ubuntu"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    shell.ready_path = Some(wayland_socket(cfg));
    shell.cleanup = vec![
        wayland_socket(cfg),
        cfg.runtime_dir().join(format!("{WAYLAND_DISPLAY}.lock")),
    ];
    shell.x_group = true;
    v.push(shell);

    for d in GNOME_SETTINGS_DAEMONS {
        let path = format!("/usr/libexec/{d}");
        let mut p = wayland_program(cfg, d, &[&path], 16);
        extra_program_env(cfg, &mut p);
        p.x_group = true;
        v.push(p);
    }
    v
}

/// The desktop user's session bus at [`session_bus_socket`].
fn session_bus(cfg: &Config) -> ProgramSpec {
    let bus_socket = session_bus_socket(cfg);
    let bus_address = format!("--address=unix:path={}", bus_socket.display());
    let mut bus = wayland_program(
        cfg,
        "dbus-session",
        &[
            "/usr/bin/dbus-daemon",
            "--session",
            &bus_address,
            "--nofork",
            "--nopidfile",
        ],
        12,
    );
    bus.ready_path = Some(bus_socket.clone());
    bus.cleanup = vec![bus_socket];
    bus
}

/// PipeWire with its session manager and PulseAudio server.
fn sound_server(cfg: &Config) -> Vec<ProgramSpec> {
    let mut pipewire = wayland_program(cfg, "pipewire", &["/usr/bin/pipewire"], 13);
    pipewire.ready_path = Some(cfg.runtime_dir().join("pipewire-0"));
    let wireplumber = wayland_program(cfg, "wireplumber", &["/usr/bin/wireplumber"], 14);
    let pulse = wayland_program(cfg, "pipewire-pulse", &["/usr/bin/pipewire-pulse"], 14);
    vec![pipewire, wireplumber, pulse]
}

/// The display group in start order: Xvnc, then the desktop session; for a
/// Wayland desktop, the session alone, which brings its own VNC server or
/// is served by `vncd`. `password_file` is Xvnc's password file, or
/// wayvnc's config file.
pub fn x_group(cfg: &Config, res: Resolution, password_file: Option<&Path>) -> Vec<ProgramSpec> {
    match cfg.desktop {
        Desktop::Labwc => return labwc(cfg, password_file),
        Desktop::GnomeWayland => return gnome_wayland(cfg),
        Desktop::Xfce4 | Desktop::Gnome => {}
    }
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

    #[test]
    fn agent_command_runs_on_the_desktop() {
        let env = |p: &ProgramSpec, k: &str| {
            p.env
                .iter()
                .rev()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
        };
        let x = agent_command(&cfg(&[("USER", "doro")]), "id; ls");
        assert_eq!(x.argv, strings(&["/bin/sh", "-c", "id; ls"]));
        assert_eq!(x.user.as_deref(), Some("doro"));
        assert_eq!(x.directory, Some(PathBuf::from("/home/doro")));
        assert_eq!(env(&x, "DISPLAY").as_deref(), Some(":1"));
        assert_eq!(env(&x, "HOME").as_deref(), Some("/home/doro"));
        assert_eq!(
            env(&x, "XDG_RUNTIME_DIR").as_deref(),
            Some("/tmp/runtime-doro")
        );
        assert!(!x.autostart && !x.x_group);

        let w = agent_command(&cfg(&[("VNCD_DESKTOP", "labwc"), ("USER", "doro")]), "true");
        assert_eq!(env(&w, "WAYLAND_DISPLAY").as_deref(), Some("wayland-0"));
        assert_eq!(env(&w, "DISPLAY").as_deref(), Some(":0"));
        assert_eq!(
            env(&w, "DBUS_SESSION_BUS_ADDRESS").as_deref(),
            Some("unix:path=/tmp/runtime-doro/bus")
        );

        let root = agent_command(&cfg(&[]), "true");
        assert_eq!(root.user, None);
        assert_eq!(root.directory, Some(PathBuf::from("/root")));
    }

    #[test]
    fn extra_programs_find_the_desktop() {
        let extra = || {
            let mut p = ProgramSpec::new("clock", strings(&["/usr/bin/xclock"]), 999);
            p.env = vec![("DISPLAY".into(), ":1".into())];
            p
        };
        let mut x = extra();
        extra_program_env(&cfg(&[("AGENT_API", "false")]), &mut x);
        assert_eq!(x.env, [("DISPLAY".to_string(), ":1".to_string())]);

        let mut w = extra();
        extra_program_env(&cfg(&[("VNCD_DESKTOP", "labwc"), ("USER", "doro")]), &mut w);
        let get = |k: &str| w.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("DISPLAY"), Some(":0"));
        assert_eq!(get("WAYLAND_DISPLAY"), Some("wayland-0"));
        assert_eq!(get("XDG_RUNTIME_DIR"), Some("/tmp/runtime-doro"));
        assert_eq!(w.env.iter().filter(|(n, _)| n == "DISPLAY").count(), 1);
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
    fn gnome_wayland_group() {
        let c = cfg(&[("VNCD_DESKTOP", "gnome-wayland"), ("USER", "doro")]);
        let g = x_group(
            &c,
            Resolution {
                width: 800,
                height: 600,
            },
            None,
        );
        assert_eq!(
            names(&g),
            [
                "dbus-system",
                "logind",
                "dbus-session",
                "pipewire",
                "wireplumber",
                "pipewire-pulse",
                "gnome-shell",
                "gsd-xsettings",
                "gsd-keyboard",
                "gsd-media-keys",
                "gsd-a11y-settings",
                "gsd-sound",
                "gsd-housekeeping",
            ]
        );
        let by = |n: &str| g.iter().find(|p| p.name == n).unwrap();
        let env =
            |p: &ProgramSpec, k: &str| p.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());

        let logind = by("logind");
        assert_eq!(logind.argv, ["/usr/local/bin/vncd", "logind", "doro"]);
        assert_eq!(
            logind.user, None,
            "logind owns its name on the system bus as root"
        );
        assert!(logind.priority > by("dbus-system").priority);
        assert!(logind.priority < by("gnome-shell").priority);
        assert_eq!(logind.ready_path.as_deref(), Some(Path::new(LOGIND_READY)));
        assert!(!logind.x_group);

        let bus = by("dbus-session");
        assert!(
            bus.argv
                .contains(&format!("--config-file={SESSION_BUS_CONFIG}"))
        );
        assert!(!bus.argv.contains(&"--session".to_string()));
        assert_eq!(bus.user.as_deref(), Some("doro"));

        let shell = by("gnome-shell");
        assert_eq!(
            shell.argv,
            ["/usr/bin/gnome-shell", "--headless", "--wayland"]
        );
        assert_eq!(shell.user.as_deref(), Some("doro"));
        assert_eq!(
            env(shell, "GNOME_SHELL_SESSION_MODE").as_deref(),
            Some("ubuntu")
        );
        assert_eq!(env(shell, "XDG_SESSION_TYPE").as_deref(), Some("wayland"));
        assert_eq!(
            env(shell, "DISPLAY"),
            None,
            "the shell starts its own Xwayland"
        );
        assert_eq!(
            shell.ready_path.as_deref(),
            Some(Path::new("/tmp/runtime-doro/wayland-0"))
        );
        assert!(shell.x_group);

        let xs = by("gsd-xsettings");
        assert_eq!(xs.argv, ["/usr/libexec/gsd-xsettings"]);
        assert_eq!(env(xs, "DISPLAY").as_deref(), Some(":0"));
        assert_eq!(
            env(xs, "XAUTHORITY").as_deref(),
            Some("/tmp/runtime-doro/vncd-xauthority")
        );
        assert!(xs.priority > shell.priority && xs.x_group);
        assert!(g.iter().all(|p| p.name.starts_with("dbus-system")
            || p.name == "logind"
            || env(p, "DBUS_SESSION_BUS_ADDRESS").is_some()));
    }

    #[test]
    fn extra_programs_on_gnome_wayland() {
        let mut p = ProgramSpec::new("term", strings(&["/usr/bin/gnome-terminal"]), 999);
        p.env = vec![("DISPLAY".into(), ":1".into())];
        extra_program_env(
            &cfg(&[("VNCD_DESKTOP", "gnome-wayland"), ("USER", "doro")]),
            &mut p,
        );
        let get = |k: &str| p.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("DISPLAY"), Some(":0"));
        assert_eq!(get("WAYLAND_DISPLAY"), Some("wayland-0"));
        assert_eq!(get("XAUTHORITY"), Some("/tmp/runtime-doro/vncd-xauthority"));
        assert_eq!(
            get("DBUS_SESSION_BUS_ADDRESS"),
            Some("unix:path=/tmp/runtime-doro/bus")
        );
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

    fn env<'a>(p: &'a ProgramSpec, k: &str) -> Option<&'a str> {
        p.env
            .iter()
            .rev()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn browser_api_switch() {
        let has = |p: &ProgramSpec| p.env.iter().any(|(k, v)| k == BROWSER_API_ENV && v == "1");
        for flavor in ["xfce4", "labwc", "gnome"] {
            let off = cfg(&[("VNCD_DESKTOP", flavor), ("AGENT_API", "false")]);
            let on = cfg(&[("VNCD_DESKTOP", flavor)]);
            // The programs that run as the desktop user.
            let session = |c: &Config| {
                desktop(c)
                    .into_iter()
                    .filter(|p| p.directory.is_some())
                    .collect::<Vec<_>>()
            };
            assert!(!session(&on).is_empty(), "{flavor}");
            assert!(session(&on).iter().all(has), "{flavor}");
            assert!(!session(&off).iter().any(has), "{flavor}");
            let mut extra = ProgramSpec::new("x", strings(&["/bin/true"]), 99);
            extra_program_env(&on, &mut extra);
            extra_program_env(&on, &mut extra);
            assert_eq!(
                extra
                    .env
                    .iter()
                    .filter(|(k, _)| k == BROWSER_API_ENV)
                    .count(),
                1
            );
            let mut extra = ProgramSpec::new("x", strings(&["/bin/true"]), 99);
            extra_program_env(&off, &mut extra);
            assert!(!has(&extra));
        }
    }

    #[test]
    fn labwc_group_order() {
        let c = cfg(&[("VNCD_DESKTOP", "labwc"), ("USER", "doro")]);
        let g = x_group(
            &c,
            Resolution {
                width: 1024,
                height: 768,
            },
            None,
        );
        assert_eq!(
            names(&g),
            [
                "dbus-session",
                "pipewire",
                "wireplumber",
                "pipewire-pulse",
                "labwc",
                "wayvnc"
            ]
        );
        // start order: bus, PipeWire, its session manager and pulse server, compositor, VNC
        let prio = |n: &str| g.iter().find(|p| p.name == n).unwrap().priority;
        assert!(prio("dbus-session") < prio("pipewire"));
        assert!(prio("pipewire") < prio("wireplumber"));
        assert_eq!(prio("wireplumber"), prio("pipewire-pulse"));
        assert!(prio("pipewire-pulse") < prio("labwc"));
        assert!(prio("labwc") < prio("wayvnc"));

        let rt = "/tmp/runtime-doro";
        let get = |n: &str| g.iter().find(|p| p.name == n).unwrap();
        assert_eq!(
            get("dbus-session").ready_path.as_deref(),
            Some(Path::new("/tmp/runtime-doro/bus"))
        );
        assert_eq!(
            get("pipewire").ready_path.as_deref(),
            Some(Path::new("/tmp/runtime-doro/pipewire-0"))
        );
        assert_eq!(
            get("labwc").ready_path.as_deref(),
            Some(Path::new("/tmp/runtime-doro/wayland-0"))
        );
        assert!(
            get("labwc")
                .cleanup
                .contains(&PathBuf::from("/tmp/runtime-doro/wayland-0.lock"))
        );
        for p in &g {
            assert_eq!(
                p.user.as_deref(),
                Some("doro"),
                "{} runs as the user",
                p.name
            );
            assert_eq!(env(p, "XDG_RUNTIME_DIR"), Some(rt));
            assert_eq!(
                env(p, "DBUS_SESSION_BUS_ADDRESS"),
                Some("unix:path=/tmp/runtime-doro/bus")
            );
            assert_eq!(env(p, "DISPLAY"), None, "{} must not point at :1", p.name);
        }
        // /api/reset restarts only the compositor and the VNC server
        let restarted: Vec<&str> = g
            .iter()
            .filter(|p| p.x_group)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(restarted, ["labwc", "wayvnc"]);
    }

    #[test]
    fn wayvnc_reads_its_config() {
        let c = cfg(&[("VNCD_DESKTOP", "labwc")]);
        let conf = Path::new("/tmp/runtime-root/wayvnc.config");
        let g = x_group(
            &c,
            Resolution {
                width: 1024,
                height: 768,
            },
            Some(conf),
        );
        let wayvnc = g.iter().find(|p| p.name == "wayvnc").unwrap();
        assert_eq!(
            wayvnc.argv,
            [
                "/usr/bin/wayvnc",
                "--disable-resizing",
                "--config",
                "/tmp/runtime-root/wayvnc.config"
            ]
        );
    }

    #[test]
    fn labwc_headless() {
        let c = cfg(&[("VNCD_DESKTOP", "labwc")]);
        let g = x_group(
            &c,
            Resolution {
                width: 1024,
                height: 768,
            },
            None,
        );
        let labwc = g.iter().find(|p| p.name == "labwc").unwrap();
        assert_eq!(labwc.argv, ["/usr/bin/labwc"]);
        assert_eq!(env(labwc, "WLR_BACKENDS"), Some("headless"));
        assert_eq!(env(labwc, "WLR_RENDERER"), Some("pixman"));
        assert_eq!(env(labwc, "WLR_LIBINPUT_NO_DEVICES"), Some("1"));
        assert_eq!(env(labwc, "WLR_HEADLESS_OUTPUTS"), Some("1"));
        assert_eq!(env(labwc, "XDG_SESSION_TYPE"), Some("wayland"));
        assert_eq!(env(labwc, "XDG_CURRENT_DESKTOP"), Some("labwc:wlroots"));
        assert_eq!(
            env(labwc, "WAYLAND_DISPLAY"),
            None,
            "labwc picks its own socket"
        );
        let wayvnc = g.iter().find(|p| p.name == "wayvnc").unwrap();
        assert_eq!(
            wayvnc.argv,
            ["/usr/bin/wayvnc", "--disable-resizing", "0.0.0.0", "5900"]
        );
        assert_eq!(env(wayvnc, "WAYLAND_DISPLAY"), Some("wayland-0"));
        assert_eq!(labwc.user, None, "root desktop runs without privilege drop");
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
