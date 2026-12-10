//! One-time container preparation before any program starts.
//!
//! Runs single-threaded, before the tokio runtime exists, so it uses plain
//! blocking `std::process::Command` calls.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use nix::unistd::{Gid, Group, Uid, User, chown};
use tracing::{info, warn};

use crate::config::{Config, Desktop, VNC_PORT};
use crate::programs::VNC_PASSWORD_FILE;

const SKELETON: &[&str] = &[".config", ".gtkrc-2.0", ".asoundrc", "Desktop"];

/// Prepare users and files. Returns the VNC password file when one was
/// written.
pub fn run(cfg: &Config) -> Result<Option<PathBuf>> {
    if !cfg.is_root() {
        ensure_user(cfg)?;
    }
    let (uid, gid) = ids(&cfg.user)?;
    prepare_home(cfg, uid, gid)?;
    prepare_runtime_dir(cfg, uid, gid)?;
    if !cfg.is_root()
        && Path::new("/dev/snd").exists()
        && let Err(e) = chgrp_recursive(Path::new("/dev/snd"), "adm")
    {
        warn!("cannot hand /dev/snd to group adm: {e:#}");
    }
    match cfg.desktop {
        Desktop::Labwc => {
            let _ = fs::remove_file(VNC_PASSWORD_FILE);
            return write_wayvnc_config(cfg, uid, gid).map(Some);
        }
        // The VNC server is part of vncd and keeps the password in memory.
        Desktop::GnomeWayland => {
            let _ = fs::remove_file(VNC_PASSWORD_FILE);
            return Ok(None);
        }
        Desktop::Xfce4 | Desktop::Gnome => {}
    }
    let pw = match &cfg.vnc_password {
        Some(p) => Some(write_vnc_password(p)?),
        None => {
            let _ = fs::remove_file(VNC_PASSWORD_FILE);
            None
        }
    };
    Ok(pw)
}

/// wayvnc's config: the VNC port on all addresses and, with a password, the
/// desktop user's name and that password. wayvnc has no VncAuth; with
/// `relax_encryption` it adds Apple Remote Desktop security, the one noVNC
/// supports, to its RSA-AES types.
fn wayvnc_config(user: &str, password: Option<&str>) -> Result<String> {
    let mut c = format!("address=0.0.0.0\nport={VNC_PORT}\n");
    if let Some(p) = password {
        if p.contains(['\n', '\r']) {
            bail!("VNC_PASSWORD must not contain a line break");
        }
        c.push_str(&format!(
            "enable_auth=true\nusername={user}\npassword={p}\nrelax_encryption=true\n"
        ));
    }
    Ok(c)
}

/// Written to the runtime directory, which only the desktop user can enter.
fn write_wayvnc_config(cfg: &Config, uid: Uid, gid: Gid) -> Result<PathBuf> {
    let path = cfg.runtime_dir().join("wayvnc.config");
    let _ = fs::remove_file(&path);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("cannot create {}", path.display()))?;
    f.write_all(wayvnc_config(&cfg.user, cfg.vnc_password.as_deref())?.as_bytes())?;
    chown(&path, Some(uid), Some(gid))?;
    Ok(path)
}

fn ids(user: &str) -> Result<(Uid, Gid)> {
    let u = User::from_name(user)?.with_context(|| format!("user {user} does not exist"))?;
    Ok((u.uid, u.gid))
}

fn run_cmd(cmd: &mut Command, stdin: Option<&str>) -> Result<()> {
    let name = format!("{:?}", cmd.get_program());
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = cmd.spawn().with_context(|| format!("cannot run {name}"))?;
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(input.as_bytes())?;
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("{name} failed with {status}");
    }
    Ok(())
}

fn ensure_user(cfg: &Config) -> Result<()> {
    if User::from_name(&cfg.user)?.is_none() {
        info!("creating user {}", cfg.user);
        let mut groups = vec!["adm", "sudo"];
        groups.retain(|g| Group::from_name(g).ok().flatten().is_some());
        let mut cmd = Command::new("useradd");
        cmd.args(["--create-home", "--shell", "/bin/bash", "--user-group"]);
        if !groups.is_empty() {
            cmd.args(["--groups", &groups.join(",")]);
        }
        run_cmd(cmd.arg(&cfg.user), None)?;
    }
    // chpasswd reads "user:password" from stdin, so the password never shows
    // up in a process list.
    run_cmd(
        &mut Command::new("chpasswd"),
        Some(&format!("{}:{}\n", cfg.user, cfg.password)),
    )
}

fn prepare_home(cfg: &Config, uid: Uid, gid: Gid) -> Result<()> {
    let home = &cfg.home;
    fs::create_dir_all(home)?;
    if !cfg.is_root() {
        chown(home, Some(uid), Some(gid))?;
        for item in SKELETON {
            let src = Path::new("/root").join(item);
            let dst = home.join(item);
            if src.exists() && !dst.exists() {
                run_cmd(Command::new("cp").arg("-a").arg(&src).arg(&dst), None)?;
                chown_recursive(&dst, uid, gid)?;
            }
        }
    }
    match cfg.desktop {
        // The wlroots headless backend needs no seat, so labwc needs no logind.
        Desktop::Xfce4 | Desktop::Labwc => {}
        // gnome-shell uses logind when /run/systemd/seats exists, and
        // crashes when logind does not answer. The systemd package creates
        // the directory at build time and /run is part of the image.
        Desktop::Gnome | Desktop::GnomeWayland => {
            if let Err(e) = fs::remove_dir_all("/run/systemd/seats")
                && e.kind() != std::io::ErrorKind::NotFound
            {
                warn!("cannot remove /run/systemd/seats: {e}");
            }
            fs::create_dir_all("/run/dbus")?;
        }
    }
    let _ = chown(&home.join(".config"), Some(uid), Some(gid));
    Ok(())
}

fn prepare_runtime_dir(cfg: &Config, uid: Uid, gid: Gid) -> Result<()> {
    let dir = cfg.runtime_dir();
    fs::create_dir_all(&dir)?;
    chown(&dir, Some(uid), Some(gid))?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// The fixed key VNC uses to obfuscate stored passwords, with the bits of
/// each byte reversed for standard DES (VNC's d3des reads bits LSB first).
const VNC_PASSWORD_KEY: [u8; 8] = [0xe8, 0x4a, 0xd6, 0x60, 0xc4, 0x72, 0x1a, 0xe0];

/// Contents of a VNC password file (`-rfbauth`): the first 8 bytes of the
/// password, padded with zeros, encrypted with DES under the fixed key.
fn vnc_password_bytes(password: &str) -> [u8; 8] {
    use des::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
    let mut block = [0u8; 8];
    let p = password.as_bytes();
    let n = p.len().min(8);
    block[..n].copy_from_slice(&p[..n]);
    let cipher = des::Des::new(GenericArray::from_slice(&VNC_PASSWORD_KEY));
    cipher.encrypt_block(GenericArray::from_mut_slice(&mut block));
    block
}

fn write_vnc_password(password: &str) -> Result<PathBuf> {
    let path = PathBuf::from(VNC_PASSWORD_FILE);
    let _ = fs::remove_file(&path);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(&path)
        .with_context(|| format!("cannot create {VNC_PASSWORD_FILE}"))?;
    f.write_all(&vnc_password_bytes(password))?;
    Ok(path)
}

fn chown_recursive(path: &Path, uid: Uid, gid: Gid) -> Result<()> {
    run_cmd(
        Command::new("chown")
            .arg("-R")
            .arg(format!("{uid}:{gid}"))
            .arg(path),
        None,
    )
}

fn chgrp_recursive(path: &Path, group: &str) -> Result<()> {
    run_cmd(Command::new("chgrp").arg("-R").arg(group).arg(path), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// Expected bytes come from `x11vnc -storepasswd`; TigerVNC reads the
    /// same format.
    #[test]
    fn wayvnc_config_with_password() {
        let c = wayvnc_config("doro", Some("s3cr=t")).unwrap();
        let lines: Vec<&str> = c.lines().collect();
        assert_eq!(
            lines,
            [
                "address=0.0.0.0",
                "port=5900",
                "enable_auth=true",
                "username=doro",
                "password=s3cr=t",
                "relax_encryption=true",
            ]
        );
    }

    #[test]
    fn wayvnc_config_without_password() {
        let c = wayvnc_config("root", None).unwrap();
        assert_eq!(
            c.lines().collect::<Vec<_>>(),
            ["address=0.0.0.0", "port=5900"]
        );
    }

    #[test]
    fn wayvnc_password_on_one_line() {
        assert!(wayvnc_config("doro", Some("a\nenable_auth=false")).is_err());
        assert!(wayvnc_config("doro", Some("a\rb")).is_err());
    }

    #[test]
    fn vnc_password_file_matches_x11vnc() {
        assert_eq!(hex(&vnc_password_bytes("secret")), "2e2dbf576eb06c9e");
        assert_eq!(hex(&vnc_password_bytes("ab")), "f9b845297cb5d3f2");
        // Only the first 8 characters count.
        assert_eq!(
            hex(&vnc_password_bytes("password12345")),
            "dbd83cfd727a1458"
        );
    }
}
