//! Commands an agent runs on the desktop with the MCP `exec` tool.
//!
//! The command runs through `sh -c` as the desktop user (see
//! [`programs::agent_command`]) in its own process group. stdout and stderr
//! are kept up to [`MAX_OUTPUT`] bytes each; the rest is read and dropped so
//! the command never blocks on a full pipe.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use nix::sys::signal::Signal;
use nix::unistd::Uid;
use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe;

use crate::config::Config;
use crate::procs;
use crate::programs::{self, ProgramSpec};
use crate::supervisor::build_command;

/// stdout and stderr are each cut after this many bytes.
pub const MAX_OUTPUT: usize = 64 * 1024;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_TIMEOUT: Duration = Duration::from_secs(600);
/// After the shell exits, how long to wait for the end of its output.
/// Programs it left in the background may keep the pipes open for good.
const LINGER: Duration = Duration::from_millis(300);
/// After the kill on timeout, how long to wait for the shell to be reaped.
const KILL_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Output {
    /// Exit code, or `128 + signal` like a shell reports it; `None` when
    /// the shell could not be reaped after the kill.
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stdout_truncated: bool,
    pub stderr: String,
    pub stderr_truncated: bool,
}

#[derive(Default)]
struct Capture {
    data: Vec<u8>,
    truncated: bool,
}

impl Capture {
    fn push(&mut self, chunk: &[u8]) {
        let room = MAX_OUTPUT.saturating_sub(self.data.len());
        if chunk.len() > room {
            self.truncated = true;
        }
        self.data.extend_from_slice(&chunk[..chunk.len().min(room)]);
    }

    /// The text, without a UTF-8 sequence that the cap split.
    fn text(&self) -> String {
        let mut data = &self.data[..];
        if self.truncated
            && let Err(e) = std::str::from_utf8(data)
            && e.error_len().is_none()
        {
            data = &data[..e.valid_up_to()];
        }
        String::from_utf8_lossy(data).into_owned()
    }
}

/// Read `pipe` to its end into `cap`, in the background.
fn drain(mut pipe: pipe::Receiver, cap: Arc<Mutex<Capture>>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match pipe.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => cap.lock().unwrap().push(&buf[..n]),
            }
        }
    })
}

/// The command an agent asked for, ready to run on the desktop.
pub fn command_spec(cfg: &Config, command: &str) -> ProgramSpec {
    let mut spec = programs::agent_command(cfg, command);
    if !cfg.desktop.is_wayland()
        && let Some(bus) = x11_session_bus(&cfg.user)
    {
        spec.env.push(("DBUS_SESSION_BUS_ADDRESS".into(), bus));
    }
    spec
}

/// The session bus of an X11 desktop: `dbus-launch` gives it a random
/// address, which the session's processes carry in their environment.
/// Without `CAP_SYS_PTRACE` even root may read the environment of another
/// user's process only with that user's file system uid.
fn x11_session_bus(user: &str) -> Option<String> {
    let uid = nix::unistd::User::from_name(user).ok()??.uid;
    let ident = (!uid.is_root())
        .then(|| crate::procs::Identity::lookup(user).ok())
        .flatten();
    let _id = crate::homefs::FsIdentity::switch(ident.as_ref());
    let mut found = None;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let owner = std::fs::metadata(entry.path()).map(|m| {
            use std::os::unix::fs::MetadataExt;
            Uid::from_raw(m.uid())
        });
        if owner.ok() != Some(uid) {
            continue;
        }
        let Ok(environ) = std::fs::read(format!("/proc/{pid}/environ")) else {
            continue;
        };
        if let Some(addr) = env_var(&environ, "DBUS_SESSION_BUS_ADDRESS") {
            // The oldest process with a bus is the session itself.
            if found.as_ref().is_none_or(|(p, _)| pid < *p) {
                found = Some((pid, addr));
            }
        }
    }
    found.map(|(_, a)| a)
}

/// The value of `key` in a `/proc/<pid>/environ` block.
fn env_var(environ: &[u8], key: &str) -> Option<String> {
    environ.split(|&b| b == 0).find_map(|kv| {
        let v = kv.strip_prefix(key.as_bytes())?.strip_prefix(b"=")?;
        Some(String::from_utf8_lossy(v).into_owned()).filter(|v| !v.is_empty())
    })
}

/// Run `spec` until it exits or `timeout` passes, then kill its process
/// group.
pub async fn run(spec: &ProgramSpec, timeout: Duration) -> Result<Output> {
    let (mut cmd, ident) = build_command(spec)?;
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut sp = procs::spawn(&mut cmd, ident.as_ref()).context("cannot start sh")?;
    let out = Arc::new(Mutex::new(Capture::default()));
    let err = Arc::new(Mutex::new(Capture::default()));
    let stdout = sp.child.stdout.take().expect("stdout is piped");
    let stderr = sp.child.stderr.take().expect("stderr is piped");
    let readers = [
        drain(pipe::Receiver::from_owned_fd(stdout.into())?, out.clone()),
        drain(pipe::Receiver::from_owned_fd(stderr.into())?, err.clone()),
    ];
    let (exit_code, timed_out) = match tokio::time::timeout(timeout, &mut sp.exit).await {
        Ok(code) => (code.ok(), false),
        Err(_) => {
            procs::signal_group(sp.pid, Signal::SIGKILL);
            let code = tokio::time::timeout(KILL_GRACE, &mut sp.exit).await;
            (code.ok().and_then(Result::ok), true)
        }
    };
    let _ = tokio::time::timeout(LINGER, async {
        for r in readers {
            let _ = r.await;
        }
    })
    .await;
    let (out, err) = (out.lock().unwrap(), err.lock().unwrap());
    Ok(Output {
        exit_code,
        timed_out,
        stdout: out.text(),
        stdout_truncated: out.truncated,
        stderr: err.text(),
        stderr_truncated: err.truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::time::Instant;

    fn root_cfg() -> Config {
        let m: HashMap<String, String> = HashMap::new();
        Config::from_lookup(|k| m.get(k).cloned()).unwrap()
    }

    async fn sh(command: &str, timeout: Duration) -> Output {
        procs::become_subreaper();
        procs::start_reaper().unwrap();
        let mut spec = programs::agent_command(&root_cfg(), command);
        // Not every test host has /root.
        spec.directory = Some(std::env::temp_dir());
        run(&spec, timeout).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn exit_code_and_streams() {
        let o = sh("echo out; echo 錯誤 >&2; exit 3", DEFAULT_TIMEOUT).await;
        assert_eq!(o.exit_code, Some(3));
        assert!(!o.timed_out);
        assert_eq!(o.stdout, "out\n");
        assert_eq!(o.stderr, "錯誤\n");
        assert!(!o.stdout_truncated && !o.stderr_truncated);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn desktop_environment_and_directory() {
        let o = sh(
            "echo $DISPLAY; pwd; test -t 0 || echo no-tty",
            DEFAULT_TIMEOUT,
        )
        .await;
        let tmp = std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(o.stdout, format!(":1\n{}\nno-tty\n", tmp.display()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn output_is_capped() {
        let o = sh(
            "head -c 200000 /dev/zero | tr '\\0' a; head -c 70000 /dev/zero | tr '\\0' b >&2",
            DEFAULT_TIMEOUT,
        )
        .await;
        assert_eq!(o.exit_code, Some(0));
        assert_eq!(o.stdout.len(), MAX_OUTPUT);
        assert!(o.stdout_truncated);
        assert_eq!(o.stderr.len(), MAX_OUTPUT);
        assert!(o.stderr_truncated);
    }

    #[test]
    fn cap_keeps_whole_characters() {
        let mut c = Capture::default();
        c.push(&vec![b'a'; MAX_OUTPUT - 1]);
        c.push("中".as_bytes());
        assert!(c.truncated);
        assert_eq!(c.text().len(), MAX_OUTPUT - 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn timeout_kills_the_group() {
        let marker = "sleep 4317";
        let start = Instant::now();
        let o = sh(
            &format!("echo started; {marker} & sleep 100"),
            Duration::from_millis(500),
        )
        .await;
        assert!(start.elapsed() < Duration::from_secs(4));
        assert!(o.timed_out);
        assert_eq!(o.exit_code, Some(128 + Signal::SIGKILL as i32));
        assert_eq!(o.stdout, "started\n");
        tokio::time::sleep(Duration::from_millis(200)).await;
        let left = std::process::Command::new("pgrep")
            .args(["-f", marker])
            .output();
        if let Ok(left) = left {
            assert!(left.stdout.is_empty(), "background process survived");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn background_job_does_not_hold_the_result() {
        let start = Instant::now();
        let o = sh("sleep 5 & echo done", DEFAULT_TIMEOUT).await;
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(o.exit_code, Some(0));
        assert_eq!(o.stdout, "done\n");
    }

    #[test]
    fn environ_lookup() {
        let block = b"A=1\0DBUS_SESSION_BUS_ADDRESS=unix:abstract=/tmp/x\0DBUS=2\0";
        assert_eq!(
            env_var(block, "DBUS_SESSION_BUS_ADDRESS").as_deref(),
            Some("unix:abstract=/tmp/x")
        );
        assert_eq!(env_var(block, "DBUS").as_deref(), Some("2"));
        assert_eq!(env_var(block, "B"), None);
    }
}
