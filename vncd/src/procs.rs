//! Child process spawning and reaping.
//!
//! `vncd` is PID 1 (or a child subreaper), so it has to reap every exited
//! descendant. A blanket `waitpid(-1)` would also collect children spawned
//! through `tokio::process`, so every child is spawned through [`spawn`],
//! which records its pid in a registry. The reaper hands exit statuses of
//! registered pids to their waiter and silently reaps everything else.

use std::collections::HashMap;
use std::ffi::CString;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::{Gid, Pid, Uid, User};
use tokio::sync::oneshot;
use tracing::{debug, warn};

/// How a child ended: exit code, or `128 + signal` like a shell reports it.
pub type ExitCode = i32;

struct Registry {
    waiters: Mutex<HashMap<i32, oneshot::Sender<ExitCode>>>,
}

fn registry() -> &'static Registry {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(|| Registry {
        waiters: Mutex::new(HashMap::new()),
    })
}

/// Become a child subreaper so orphaned descendants are re-parented to us
/// even when we are not PID 1 (e.g. under `docker run --init`).
pub fn become_subreaper() {
    if let Err(e) = nix::sys::prctl::set_child_subreaper(true) {
        warn!("cannot become child subreaper: {e}");
    }
}

/// Start the reaper task. Must run inside a tokio runtime before any call to
/// [`spawn`].
pub fn start_reaper() -> Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut sigchld = signal(SignalKind::child()).context("cannot listen for SIGCHLD")?;
    tokio::spawn(async move {
        // The periodic tick covers coalesced or early signals.
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = sigchld.recv() => {}
                _ = tick.tick() => {}
            }
            reap_all();
        }
    });
    Ok(())
}

fn reap_all() {
    loop {
        match waitpid(Pid::from_raw(-1), Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) | Err(Errno::ECHILD) => return,
            Ok(WaitStatus::Exited(pid, code)) => deliver(pid, code),
            Ok(WaitStatus::Signaled(pid, sig, _)) => deliver(pid, 128 + sig as i32),
            Ok(_) => continue,
            Err(Errno::EINTR) => continue,
            Err(e) => {
                warn!("waitpid failed: {e}");
                return;
            }
        }
    }
}

fn deliver(pid: Pid, code: ExitCode) {
    let waiter = registry().waiters.lock().unwrap().remove(&pid.as_raw());
    match waiter {
        Some(tx) => {
            let _ = tx.send(code);
        }
        None => debug!("reaped orphan pid {pid} (status {code})"),
    }
}

/// A spawned child: stdio handles in `child`, exit status from `exit`.
pub struct Spawned {
    pub child: Child,
    pub pid: Pid,
    pub exit: oneshot::Receiver<ExitCode>,
}

/// Identity a child should run as.
#[derive(Debug, Clone)]
pub struct Identity {
    pub name: CString,
    pub uid: Uid,
    pub gid: Gid,
}

impl Identity {
    pub fn lookup(name: &str) -> Result<Self> {
        let user =
            User::from_name(name)?.with_context(|| format!("user {name:?} does not exist"))?;
        Ok(Self {
            name: CString::new(name)?,
            uid: user.uid,
            gid: user.gid,
        })
    }
}

/// Spawn `cmd` in a new session, optionally as `identity`, and register it
/// with the reaper.
pub fn spawn(cmd: &mut Command, identity: Option<&Identity>) -> io::Result<Spawned> {
    let ident = identity.cloned();
    let switch = ident
        .as_ref()
        .is_some_and(|i| !i.uid.is_root() || !Uid::current().is_root());
    // SAFETY: only async-signal-safe-ish libc calls between fork and exec;
    // all allocations (CString) happen before fork.
    unsafe {
        cmd.pre_exec(move || {
            nix::unistd::setsid().map_err(io::Error::from)?;
            if let (true, Some(i)) = (switch, &ident) {
                nix::unistd::initgroups(&i.name, i.gid).map_err(io::Error::from)?;
                nix::unistd::setgid(i.gid).map_err(io::Error::from)?;
                nix::unistd::setuid(i.uid).map_err(io::Error::from)?;
            }
            Ok(())
        });
    }
    let reg = registry();
    let mut waiters = reg.waiters.lock().unwrap();
    let child = cmd.spawn()?;
    let pid = Pid::from_raw(child.id() as i32);
    let (tx, rx) = oneshot::channel();
    waiters.insert(pid.as_raw(), tx);
    drop(waiters);
    Ok(Spawned {
        child,
        pid,
        exit: rx,
    })
}

/// Signal the whole process group of a child started by [`spawn`].
pub fn signal_group(pid: Pid, sig: Signal) {
    match killpg(pid, sig) {
        Ok(()) | Err(Errno::ESRCH) => {}
        Err(e) => warn!("killpg({pid}, {sig}) failed: {e}"),
    }
}

/// Stop a process group: `sig` first, SIGKILL after `grace`.
pub async fn stop_group(
    pid: Pid,
    sig: Signal,
    exit: &mut oneshot::Receiver<ExitCode>,
    grace: Duration,
) -> ExitCode {
    signal_group(pid, sig);
    if let Ok(r) = tokio::time::timeout(grace, &mut *exit).await {
        // The leader is gone; make sure the rest of its group follows.
        signal_group(pid, Signal::SIGKILL);
        return r.unwrap_or(-1);
    }
    warn!("pid {pid} ignored {sig} for {grace:?}, sending SIGKILL");
    signal_group(pid, Signal::SIGKILL);
    tokio::time::timeout(Duration::from_secs(5), exit)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(-1)
}

/// Run a short command to completion and collect stdout.
pub async fn output(cmd: &mut Command, timeout: Duration) -> Result<(ExitCode, Vec<u8>)> {
    use tokio::io::AsyncReadExt;
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped());
    let mut sp = spawn(cmd, None).with_context(|| format!("cannot run {:?}", cmd.get_program()))?;
    let stdout = sp.child.stdout.take().expect("stdout is piped");
    let mut pipe = tokio::net::unix::pipe::Receiver::from_owned_fd(stdout.into())?;
    let mut buf = Vec::new();
    let read = async {
        pipe.read_to_end(&mut buf).await?;
        Ok::<_, io::Error>(())
    };
    match tokio::time::timeout(timeout, read).await {
        Ok(r) => r?,
        Err(_) => {
            signal_group(sp.pid, Signal::SIGKILL);
            anyhow::bail!("{:?} timed out", cmd.get_program());
        }
    }
    let code = tokio::time::timeout(timeout, sp.exit)
        .await
        .context("timed out waiting for exit")??;
    Ok((code, buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn exit_code_and_output() {
        start_reaper().unwrap();
        let (code, out) = output(
            Command::new("sh").args(["-c", "echo hi; exit 3"]),
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(code, 3);
        assert_eq!(out, b"hi\n");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stop_group_kills_children() {
        // Orphaned group members must be reaped by us, or they linger as
        // zombies that still count as group members.
        become_subreaper();
        start_reaper().unwrap();
        let mut sp = spawn(
            Command::new("sh").args(["-c", "sleep 100 & sleep 100; wait"]),
            None,
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let code = stop_group(
            sp.pid,
            Signal::SIGTERM,
            &mut sp.exit,
            Duration::from_secs(2),
        )
        .await;
        assert_eq!(code, 128 + Signal::SIGTERM as i32);
        let mut gone = false;
        for _ in 0..40 {
            if killpg(sp.pid, None) == Err(Errno::ESRCH) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(gone, "process group still alive");
    }
}
