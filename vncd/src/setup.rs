//! One-time container preparation before any program starts.
//!
//! Runs single-threaded, before the tokio runtime exists, so it uses plain
//! blocking `std::process::Command` calls.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use nix::unistd::{Gid, Group, Uid, User, chown};
use tracing::{info, warn};

use crate::config::{Config, Desktop};
use crate::programs::VNC_PASSWORD_FILE;

const SKELETON: &[&str] = &[".config", ".gtkrc-2.0", ".asoundrc"];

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
    let pw = match &cfg.vnc_password {
        Some(p) => Some(write_vnc_password(p)?),
        None => {
            let _ = fs::remove_file(VNC_PASSWORD_FILE);
            None
        }
    };
    Ok(pw)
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
        Desktop::Xfce4 => {}
        // gnome-shell uses logind when /run/systemd/seats exists, and
        // crashes when logind does not answer. The systemd package creates
        // the directory at build time and /run is part of the image.
        Desktop::Gnome => {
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

fn write_vnc_password(password: &str) -> Result<PathBuf> {
    let path = PathBuf::from(VNC_PASSWORD_FILE);
    let _ = fs::remove_file(&path);
    // Runs before any other process exists in the container, so the password
    // on this short-lived command line is not visible to anything else.
    run_cmd(
        Command::new("x11vnc")
            .args(["-storepasswd", password, VNC_PASSWORD_FILE])
            .stdout(Stdio::null()),
        None,
    )?;
    if !path.exists() {
        bail!("x11vnc did not write {VNC_PASSWORD_FILE}");
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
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
