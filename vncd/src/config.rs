//! Runtime configuration read from environment variables.
//!
//! The variable names are the ones the original shell/nginx/supervisord
//! image documented, so existing `docker run -e ...` lines keep working.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};

pub const DISPLAY: &str = ":1";
pub const DISPLAY_NUM: u32 = 1;
pub const VNC_PORT: u16 = 5900;
pub const INTERNAL_API_PORT: u16 = 6079;
pub const NOVNC_PORT: u16 = 6081;
pub const DEFAULT_RESOLUTION: Resolution = Resolution {
    width: 1024,
    height: 768,
};
pub const MAX_DIMENSION: u32 = 8192;
/// Written by the image build for `FLAVOR=gnome` on Ubuntu 26.04, which runs
/// on Wayland although the flavor is still called `gnome`.
pub const DESKTOP_FILE: &str = "/etc/vncd/desktop";

/// Variables that carry secrets. They are removed from the environment of
/// every child process.
pub const SECRET_VARS: &[&str] = &["PASSWORD", "VNC_PASSWORD", "WEB_PASSWORD", "HTTP_PASSWORD"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl Resolution {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
            bail!("resolution {width}x{height} is out of range 1..={MAX_DIMENSION}");
        }
        Ok(Self { width, height })
    }

    pub fn parse(s: &str) -> Result<Self> {
        let (w, h) = s
            .trim()
            .split_once(['x', 'X'])
            .with_context(|| format!("RESOLUTION must look like 1280x720, got {s:?}"))?;
        let w = w
            .trim()
            .parse()
            .with_context(|| format!("bad width in {s:?}"))?;
        let h = h
            .trim()
            .parse()
            .with_context(|| format!("bad height in {s:?}"))?;
        Self::new(w, h)
    }
}

impl std::fmt::Display for Resolution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Xfce4,
    /// GNOME Shell on X11 (Ubuntu session on Ubuntu).
    Gnome,
    /// labwc on the wlroots headless backend, served by wayvnc.
    Labwc,
    /// GNOME Shell as a headless Wayland compositor (Ubuntu 26.04), served
    /// by the VNC server in `vncd`.
    GnomeWayland,
}

impl Desktop {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "xfce" | "xfce4" => Ok(Self::Xfce4),
            "gnome" => Ok(Self::Gnome),
            "labwc" => Ok(Self::Labwc),
            "gnome-wayland" => Ok(Self::GnomeWayland),
            other => bail!("unknown desktop {other:?}, expected xfce4, gnome or labwc"),
        }
    }

    /// The desktop runs on a Wayland compositor instead of Xvnc.
    pub fn is_wayland(self) -> bool {
        matches!(self, Self::Labwc | Self::GnomeWayland)
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Desktop user. `root` unless `USER` names another account.
    pub user: String,
    pub home: PathBuf,
    /// Where `/api/upload` stores files: `home` unless `VNCD_UPLOAD_DIR`
    /// names another directory.
    pub upload_dir: PathBuf,
    /// Login password for a non-root user (`PASSWORD`, default `ubuntu`).
    pub password: String,
    pub vnc_password: Option<String>,
    pub xvnc_args: Vec<String>,
    /// Fixed resolution from `RESOLUTION`. When set the web client does not
    /// resize the screen to the browser window.
    pub resolution: Option<Resolution>,
    pub http_port: u16,
    /// UDP port shared by every WebRTC peer (labwc flavor).
    pub webrtc_port: u16,
    /// Address put in the ICE candidate instead of the request's host.
    pub webrtc_host: Option<String>,
    /// `WEB_PASSWORD`: guards the web page, the WebSockets and the API.
    pub web_password: Option<String>,
    /// URL prefix without leading or trailing slash.
    pub relative_url_root: Option<String>,
    pub desktop: Desktop,
    pub frontend_dir: PathBuf,
    pub extra_program_dir: PathBuf,
    /// ffmpeg found on `PATH`, which WebRTC needs; only the Wayland
    /// images install it.
    pub ffmpeg: Option<PathBuf>,
    /// `AGENT_API`, on unless set false: serve screenshots, input
    /// injection, the window list, the MCP endpoint and the Browser API.
    pub agent_api: bool,
    /// `CONTROL`: who controls the desktop at start, `shared` by default.
    pub control: crate::control::Mode,
    /// `TOP_BAR`: the top bar's items for every page, `none` for no bar
    /// and no dock; unset keeps the dock.
    pub top_bar: Option<String>,
}

impl Config {
    /// The image records its desktop in [`DESKTOP_FILE`] when the flavor
    /// name alone does not say it; that wins over `VNCD_DESKTOP`.
    pub fn from_env() -> Result<Self> {
        let image_desktop = std::fs::read_to_string(DESKTOP_FILE).ok();
        Self::from_lookup(|k| match (k, &image_desktop) {
            ("VNCD_DESKTOP", Some(d)) => Some(d.trim().to_string()),
            _ => std::env::var(k).ok(),
        })
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());

        let user = get("USER").unwrap_or_else(|| "root".into());
        if !is_valid_username(&user) {
            bail!("USER {user:?} is not a valid user name");
        }
        let home = if user == "root" {
            PathBuf::from("/root")
        } else {
            PathBuf::from(format!("/home/{user}"))
        };

        let split = |k: &str| -> Result<Vec<String>> {
            match get(k) {
                Some(v) => shell_words::split(&v).with_context(|| format!("cannot parse {k}")),
                None => Ok(Vec::new()),
            }
        };

        let port = |k: &str| -> Result<Option<u16>> {
            get(k)
                .map(|v| {
                    v.trim()
                        .parse::<u16>()
                        .with_context(|| format!("{k} must be a port number"))
                })
                .transpose()
        };

        let relative_url_root = get("RELATIVE_URL_ROOT")
            .map(|v| v.trim_matches('/').to_string())
            .filter(|v| !v.is_empty());

        let web_password = get("WEB_PASSWORD");
        if web_password.is_none() && get("HTTP_PASSWORD").is_some() {
            bail!(
                "HTTP_PASSWORD is no longer read: rename it to WEB_PASSWORD, \
                 or the web page and API would have no password"
            );
        }
        Ok(Self {
            password: get("PASSWORD").unwrap_or_else(|| "ubuntu".into()),
            vnc_password: get("VNC_PASSWORD"),
            xvnc_args: split("XVNC_ARGS")?,
            resolution: get("RESOLUTION")
                .map(|v| Resolution::parse(&v))
                .transpose()?,
            http_port: port("HTTP_PORT")?.unwrap_or(80),
            webrtc_port: port("WEBRTC_PORT")?.unwrap_or(8443),
            webrtc_host: get("WEBRTC_HOST")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            web_password,
            relative_url_root,
            desktop: Desktop::parse(&get("VNCD_DESKTOP").unwrap_or_else(|| "xfce4".into()))?,
            frontend_dir: get("VNCD_FRONTEND_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| "/usr/local/lib/web/frontend".into()),
            extra_program_dir: get("VNCD_PROGRAM_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| "/etc/supervisor/conf.d".into()),
            ffmpeg: get("PATH").and_then(|p| find_in_path(&p, "ffmpeg")),
            upload_dir: get("VNCD_UPLOAD_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.clone()),
            agent_api: get("AGENT_API")
                .map(|v| parse_bool("AGENT_API", &v))
                .transpose()?
                .unwrap_or(true),
            control: get("CONTROL")
                .map(|v| crate::control::Mode::parse(&v))
                .transpose()?
                .unwrap_or(crate::control::Mode::Shared),
            top_bar: get("TOP_BAR")
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            user,
            home,
        })
    }

    pub fn is_root(&self) -> bool {
        self.user == "root"
    }

    /// wayvnc takes no Xvnc options, so the labwc flavor ignores `XVNC_ARGS`.
    pub fn ignored_xvnc_args_warning(&self) -> Option<String> {
        (self.desktop.is_wayland() && !self.xvnc_args.is_empty()).then(|| {
            let server = match self.desktop {
                Desktop::GnomeWayland => "GNOME on Wayland is served by vncd",
                _ => "the labwc flavor runs wayvnc",
            };
            format!("XVNC_ARGS is set, but {server} instead of Xvnc: XVNC_ARGS is ignored")
        })
    }

    /// Warning to log when nothing guards the web side.
    pub fn open_web_warning(&self) -> Option<String> {
        if self.web_password.is_some() {
            return None;
        }
        Some(if self.agent_api {
            "no WEB_PASSWORD is set and AGENT_API is on: anyone who reaches the web port can control the desktop through the agent API without a password. Set WEB_PASSWORD"
                .to_string()
        } else {
            "no WEB_PASSWORD is set: the web page and API need no password".to_string()
        })
    }

    pub fn initial_resolution(&self) -> Resolution {
        self.resolution.unwrap_or(DEFAULT_RESOLUTION)
    }

    pub fn runtime_dir(&self) -> PathBuf {
        PathBuf::from(format!("/tmp/runtime-{}", self.user))
    }
}

fn is_valid_username(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c == '_')
        && s.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn parse_bool(key: &str, v: &str) -> Result<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => bail!("{key} must be true or false, got {v:?}"),
    }
}

/// First executable file named `name` in a `PATH`-style list.
fn find_in_path(path: &str, name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    path.split(':').filter(|d| !d.is_empty()).find_map(|d| {
        let p = PathBuf::from(d).join(name);
        let m = std::fs::metadata(&p).ok()?;
        (m.is_file() && m.permissions().mode() & 0o111 != 0).then_some(p)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(vars: &[(&str, &str)]) -> Result<Config> {
        let m: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| m.get(k).cloned())
    }

    #[test]
    fn x11vnc_args_are_ignored() {
        let c = cfg(&[("X11VNC_ARGS", "-multiptr")]).unwrap();
        assert!(c.xvnc_args.is_empty());
    }

    #[test]
    fn defaults() {
        let c = cfg(&[]).unwrap();
        assert_eq!(c.user, "root");
        assert_eq!(c.home, PathBuf::from("/root"));
        assert_eq!(c.http_port, 80);
        assert_eq!(c.resolution, None);
        assert_eq!(c.initial_resolution(), DEFAULT_RESOLUTION);
        assert_eq!(c.desktop, Desktop::Xfce4);
        assert!(c.xvnc_args.is_empty());
        assert!(c.agent_api);
    }

    #[test]
    fn xvnc_args_are_ignored_on_wayland() {
        let c = cfg(&[("VNCD_DESKTOP", "labwc"), ("XVNC_ARGS", "-ZlibLevel 1")]).unwrap();
        let w = c.ignored_xvnc_args_warning().unwrap();
        assert!(w.contains("XVNC_ARGS") && w.contains("labwc"), "{w}");
        let g = cfg(&[
            ("VNCD_DESKTOP", "gnome-wayland"),
            ("XVNC_ARGS", "-ZlibLevel 1"),
        ])
        .unwrap()
        .ignored_xvnc_args_warning()
        .unwrap();
        assert!(g.contains("XVNC_ARGS") && g.contains("GNOME"), "{g}");
        assert_eq!(
            cfg(&[("VNCD_DESKTOP", "labwc")])
                .unwrap()
                .ignored_xvnc_args_warning(),
            None
        );
        assert_eq!(
            cfg(&[("XVNC_ARGS", "-ZlibLevel 1")])
                .unwrap()
                .ignored_xvnc_args_warning(),
            None
        );
    }

    #[test]
    fn webrtc_settings() {
        let c = cfg(&[]).unwrap();
        assert_eq!(c.webrtc_port, 8443);
        assert_eq!(c.webrtc_host, None);
        let c = cfg(&[("WEBRTC_PORT", "9000"), ("WEBRTC_HOST", " desk.example ")]).unwrap();
        assert_eq!(c.webrtc_port, 9000);
        assert_eq!(c.webrtc_host.as_deref(), Some("desk.example"));
        assert_eq!(cfg(&[("WEBRTC_HOST", "")]).unwrap().webrtc_host, None);
        let e = cfg(&[("WEBRTC_PORT", "udp")]).unwrap_err().to_string();
        assert!(e.contains("WEBRTC_PORT"), "{e}");
    }

    #[test]
    fn desktops() {
        assert_eq!(Desktop::parse("xfce4").unwrap(), Desktop::Xfce4);
        assert_eq!(Desktop::parse("GNOME").unwrap(), Desktop::Gnome);
        assert_eq!(Desktop::parse("labwc").unwrap(), Desktop::Labwc);
        assert_eq!(
            Desktop::parse("gnome-wayland").unwrap(),
            Desktop::GnomeWayland
        );
        assert!(Desktop::Labwc.is_wayland() && Desktop::GnomeWayland.is_wayland());
        assert!(!Desktop::Xfce4.is_wayland() && !Desktop::Gnome.is_wayland());
        let e = Desktop::parse("lxde").unwrap_err().to_string();
        assert!(
            e.contains("xfce4") && e.contains("gnome") && e.contains("labwc"),
            "{e}"
        );
    }

    #[test]
    fn control_and_top_bar() {
        use crate::control::Mode;
        let c = cfg(&[]).unwrap();
        assert_eq!(c.control, Mode::Shared);
        assert_eq!(c.top_bar, None);
        assert_eq!(cfg(&[("CONTROL", "agent")]).unwrap().control, Mode::Agent);
        assert_eq!(cfg(&[("CONTROL", "Person")]).unwrap().control, Mode::Person);
        let e = cfg(&[("CONTROL", "robot")]).unwrap_err().to_string();
        assert!(e.contains("CONTROL"), "{e}");
        let c = cfg(&[("TOP_BAR", " control,logout ")]).unwrap();
        assert_eq!(c.top_bar.as_deref(), Some("control,logout"));
        assert_eq!(cfg(&[("TOP_BAR", "  ")]).unwrap().top_bar, None);
    }

    #[test]
    fn agent_api_switch() {
        assert!(cfg(&[]).unwrap().agent_api, "on by default");
        assert!(!cfg(&[("AGENT_API", "0")]).unwrap().agent_api);
        assert!(cfg(&[("AGENT_API", "true")]).unwrap().agent_api);
        assert!(cfg(&[("AGENT_API", "1")]).unwrap().agent_api);
        assert!(cfg(&[("AGENT_API", "Yes")]).unwrap().agent_api);
        assert!(!cfg(&[("AGENT_API", "false")]).unwrap().agent_api);
        assert!(cfg(&[("AGENT_API", "maybe")]).is_err());
    }

    #[test]
    fn custom_user_and_args() {
        let c = cfg(&[
            ("USER", "doro"),
            ("PASSWORD", "secret"),
            ("XVNC_ARGS", "-ZlibLevel 1 -CompareFB 0"),
            ("RESOLUTION", "1920x1080"),
            ("RELATIVE_URL_ROOT", "/approot/"),
            ("VNCD_DESKTOP", "xfce4"),
        ])
        .unwrap();
        assert_eq!(c.home, PathBuf::from("/home/doro"));
        assert_eq!(c.password, "secret");
        assert_eq!(c.xvnc_args, vec!["-ZlibLevel", "1", "-CompareFB", "0"]);
        assert_eq!(
            c.resolution,
            Some(Resolution {
                width: 1920,
                height: 1080
            })
        );
        assert_eq!(c.relative_url_root.as_deref(), Some("approot"));
        assert_eq!(c.desktop, Desktop::Xfce4);
    }

    #[test]
    fn empty_values_mean_unset() {
        let c = cfg(&[("USER", ""), ("RELATIVE_URL_ROOT", "/"), ("RESOLUTION", "")]).unwrap();
        assert_eq!(c.user, "root");
        assert_eq!(c.relative_url_root, None);
        assert_eq!(c.resolution, None);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(cfg(&[("RESOLUTION", "big")]).is_err());
        assert!(cfg(&[("RESOLUTION", "0x10")]).is_err());
        assert!(cfg(&[("RESOLUTION", "99999x10")]).is_err());
        assert!(cfg(&[("USER", "bad user")]).is_err());
        assert!(cfg(&[("USER", "../etc")]).is_err());
        assert!(cfg(&[("VNCD_DESKTOP", "kde")]).is_err());
    }

    #[test]
    fn web_password_without_the_old_name() {
        let c = cfg(&[("WEB_PASSWORD", "a")]).unwrap();
        assert_eq!(c.web_password.as_deref(), Some("a"));
        let e = cfg(&[("HTTP_PASSWORD", "b")]).unwrap_err().to_string();
        assert!(e.contains("WEB_PASSWORD"), "{e}");
        let e = cfg(&[("WEB_PASSWORD", ""), ("HTTP_PASSWORD", "b")])
            .unwrap_err()
            .to_string();
        assert!(e.contains("WEB_PASSWORD"), "{e}");
        let c = cfg(&[("WEB_PASSWORD", "a"), ("HTTP_PASSWORD", "b")]).unwrap();
        assert_eq!(c.web_password.as_deref(), Some("a"));
        assert_eq!(cfg(&[("HTTP_PASSWORD", "")]).unwrap().web_password, None);
        assert_eq!(cfg(&[]).unwrap().web_password, None);
    }

    #[test]
    fn open_web_warning() {
        assert_eq!(
            cfg(&[("WEB_PASSWORD", "a")]).unwrap().open_web_warning(),
            None
        );
        let w = cfg(&[("AGENT_API", "false")])
            .unwrap()
            .open_web_warning()
            .unwrap();
        assert!(w.contains("no password"), "{w}");
        let w = cfg(&[]).unwrap().open_web_warning().unwrap();
        assert!(
            w.contains("WEB_PASSWORD") && w.contains("control the desktop"),
            "{w}"
        );
    }

    #[test]
    fn ffmpeg_lookup() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(cfg(&[]).unwrap().ffmpeg, None);
        let empty = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        let ff = bin.path().join("ffmpeg");
        std::fs::write(&ff, "#!/bin/sh\n").unwrap();
        let path = format!("{}:{}", empty.path().display(), bin.path().display());
        // Not executable yet: ignored.
        assert_eq!(cfg(&[("PATH", &path)]).unwrap().ffmpeg, None);
        std::fs::set_permissions(&ff, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(cfg(&[("PATH", &path)]).unwrap().ffmpeg, Some(ff));
    }
}
