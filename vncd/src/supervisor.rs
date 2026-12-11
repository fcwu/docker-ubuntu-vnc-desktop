//! Keeps the configured programs running.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nix::sys::signal::Signal;
use nix::unistd::Pid;
use tokio::sync::{mpsc, oneshot};
use tracing::{error, info, warn};

use crate::config::SECRET_VARS;
use crate::procs::{self, Identity};
use crate::programs::ProgramSpec;

const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(10);
/// A program that ran this long is considered stable; its backoff resets.
const STABLE_AFTER: Duration = Duration::from_secs(10);
/// A program counts as healthy after running this long (supervisord's
/// default `startsecs`).
const HEALTHY_AFTER: Duration = Duration::from_secs(1);
const STOP_GRACE: Duration = Duration::from_secs(5);
const READY_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Running { pid: i32, since: Instant },
    Backoff,
}

enum Ctrl {
    /// Acknowledged once the process has been spawned (or failed to spawn).
    Start(oneshot::Sender<()>),
    /// Acknowledged once the process group is gone.
    Stop(oneshot::Sender<()>),
}

struct Slot {
    name: String,
    spec: Mutex<ProgramSpec>,
    status: Mutex<Status>,
    wanted: Mutex<bool>,
    ctrl: mpsc::Sender<Ctrl>,
}

impl Slot {
    fn set(&self, s: Status) {
        *self.status.lock().unwrap() = s;
    }
}

pub struct Supervisor {
    slots: Vec<Arc<Slot>>,
}

impl Supervisor {
    pub fn new(specs: Vec<ProgramSpec>) -> Arc<Self> {
        let slots = specs
            .into_iter()
            .map(|spec| {
                let (tx, rx) = mpsc::channel(8);
                let slot = Arc::new(Slot {
                    name: spec.name.clone(),
                    spec: Mutex::new(spec),
                    status: Mutex::new(Status::Stopped),
                    wanted: Mutex::new(false),
                    ctrl: tx,
                });
                tokio::spawn(run_slot(slot.clone(), rx));
                slot
            })
            .collect();
        Arc::new(Self { slots })
    }

    fn by_priority(&self, filter: impl Fn(&Slot) -> bool) -> BTreeMap<i32, Vec<Arc<Slot>>> {
        let mut m: BTreeMap<i32, Vec<Arc<Slot>>> = BTreeMap::new();
        for s in self.slots.iter().filter(|s| filter(s)) {
            let prio = s.spec.lock().unwrap().priority;
            m.entry(prio).or_default().push(s.clone());
        }
        m
    }

    async fn start(&self, filter: impl Fn(&Slot) -> bool) {
        for (_, group) in self.by_priority(filter) {
            for s in &group {
                *s.wanted.lock().unwrap() = true;
                let (tx, rx) = oneshot::channel();
                if s.ctrl.send(Ctrl::Start(tx)).await.is_ok() {
                    let _ = rx.await;
                }
            }
            for s in &group {
                let ready = s.spec.lock().unwrap().ready_path.clone();
                if let Some(path) = ready {
                    let deadline = Instant::now() + READY_TIMEOUT;
                    while !path.exists() && Instant::now() < deadline {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    if !path.exists() {
                        warn!(
                            "{}: {} did not appear within {READY_TIMEOUT:?}",
                            s.name,
                            path.display()
                        );
                    }
                }
            }
        }
    }

    async fn stop(&self, filter: impl Fn(&Slot) -> bool) {
        for (_, group) in self.by_priority(filter).into_iter().rev() {
            let mut acks = Vec::new();
            for s in &group {
                *s.wanted.lock().unwrap() = false;
                let (tx, rx) = oneshot::channel();
                if s.ctrl.send(Ctrl::Stop(tx)).await.is_ok() {
                    acks.push(rx);
                }
            }
            for a in acks {
                let _ = a.await;
            }
        }
    }

    /// Start every program with `autostart`, lowest priority first.
    pub async fn start_all(&self) {
        self.start(|s| s.spec.lock().unwrap().autostart).await;
    }

    pub async fn stop_all(&self) {
        self.stop(|_| true).await;
    }

    /// Stop the X group, swap in new definitions (e.g. a new Xvnc size) and
    /// start it again.
    pub async fn restart_x_group(&self, specs: Vec<ProgramSpec>) {
        let in_group = |s: &Slot| s.spec.lock().unwrap().x_group;
        self.stop(in_group).await;
        for new in specs {
            if let Some(s) = self.slots.iter().find(|s| s.name == new.name) {
                *s.spec.lock().unwrap() = new;
            }
        }
        self.start(in_group).await;
    }

    /// True when every program that should run has been running for at
    /// least a second.
    pub fn healthy(&self) -> bool {
        self.slots.iter().all(|s| {
            if !*s.wanted.lock().unwrap() {
                return true;
            }
            matches!(*s.status.lock().unwrap(), Status::Running { since, .. } if since.elapsed() >= HEALTHY_AFTER)
        })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn statuses(&self) -> Vec<(String, Status)> {
        self.slots
            .iter()
            .map(|s| (s.name.clone(), *s.status.lock().unwrap()))
            .collect()
    }
}

pub fn build_command(spec: &ProgramSpec) -> anyhow::Result<(Command, Option<Identity>)> {
    let (prog, args) = spec
        .argv
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("empty command"))?;
    let mut cmd = Command::new(prog);
    cmd.args(args).stdin(Stdio::null());
    for k in SECRET_VARS {
        cmd.env_remove(k);
    }
    cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
    if let Some(d) = spec.directory.as_ref().filter(|d| d.is_dir()) {
        cmd.current_dir(d);
    }
    let ident = spec.user.as_deref().map(Identity::lookup).transpose()?;
    Ok((cmd, ident))
}

enum Next {
    Continue,
    Exit,
}

/// Sleep for the backoff while still answering control messages.
async fn backoff(
    slot: &Slot,
    rx: &mut mpsc::Receiver<Ctrl>,
    delay: &mut Duration,
    want: &mut bool,
) -> Next {
    slot.set(Status::Backoff);
    let sleep = tokio::time::sleep(*delay);
    tokio::pin!(sleep);
    *delay = (*delay * 2).min(BACKOFF_MAX);
    loop {
        tokio::select! {
            _ = &mut sleep => return Next::Continue,
            msg = rx.recv() => match msg {
                None => return Next::Exit,
                Some(Ctrl::Start(ack)) => { let _ = ack.send(()); }
                Some(Ctrl::Stop(ack)) => {
                    *want = false;
                    slot.set(Status::Stopped);
                    let _ = ack.send(());
                    return Next::Continue;
                }
            }
        }
    }
}

async fn run_slot(slot: Arc<Slot>, mut rx: mpsc::Receiver<Ctrl>) {
    let mut want = false;
    let mut delay = BACKOFF_MIN;
    let mut start_ack: Option<oneshot::Sender<()>> = None;
    loop {
        if !want {
            slot.set(Status::Stopped);
            match rx.recv().await {
                None => return,
                Some(Ctrl::Start(ack)) => {
                    want = true;
                    delay = BACKOFF_MIN;
                    start_ack = Some(ack);
                }
                Some(Ctrl::Stop(ack)) => {
                    let _ = ack.send(());
                }
            }
            continue;
        }

        let spec = slot.spec.lock().unwrap().clone();
        for p in &spec.cleanup {
            let _ = std::fs::remove_file(p);
        }
        let spawned = build_command(&spec)
            .and_then(|(mut cmd, ident)| Ok(procs::spawn(&mut cmd, ident.as_ref())?));
        let mut sp = match spawned {
            Ok(sp) => sp,
            Err(e) => {
                error!("{}: cannot start {:?}: {e:#}", spec.name, spec.argv);
                if let Some(a) = start_ack.take() {
                    let _ = a.send(());
                }
                if let Next::Exit = backoff(&slot, &mut rx, &mut delay, &mut want).await {
                    return;
                }
                continue;
            }
        };
        let pid: Pid = sp.pid;
        let started = Instant::now();
        info!("{}: started pid {pid}", spec.name);
        slot.set(Status::Running {
            pid: pid.as_raw(),
            since: started,
        });
        if let Some(a) = start_ack.take() {
            let _ = a.send(());
        }

        let exited = loop {
            tokio::select! {
                code = &mut sp.exit => {
                    let code = code.unwrap_or(-1);
                    warn!("{}: pid {pid} exited with status {code} after {:?}", spec.name, started.elapsed());
                    // Take leftovers of the session down with the leader.
                    procs::signal_group(pid, Signal::SIGKILL);
                    break true;
                }
                msg = rx.recv() => match msg {
                    Some(Ctrl::Start(ack)) => { let _ = ack.send(()); }
                    Some(Ctrl::Stop(ack)) => {
                        procs::stop_group(pid, Signal::SIGTERM, &mut sp.exit, STOP_GRACE).await;
                        info!("{}: stopped", spec.name);
                        want = false;
                        slot.set(Status::Stopped);
                        let _ = ack.send(());
                        break false;
                    }
                    None => {
                        procs::stop_group(pid, Signal::SIGTERM, &mut sp.exit, STOP_GRACE).await;
                        return;
                    }
                }
            }
        };
        if exited {
            if started.elapsed() >= STABLE_AFTER {
                delay = BACKOFF_MIN;
            }
            if let Next::Exit = backoff(&slot, &mut rx, &mut delay, &mut want).await {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn spec(name: &str, script: &str, priority: i32) -> ProgramSpec {
        ProgramSpec {
            name: name.into(),
            argv: vec!["sh".into(), "-c".into(), script.into()],
            user: None,
            env: vec![("SECRET_CHECK".into(), "1".into())],
            directory: None,
            priority,
            x_group: true,
            autostart: true,
            ready_path: None,
            cleanup: Vec::new(),
        }
    }

    fn pid_of(sup: &Supervisor, name: &str) -> Option<i32> {
        sup.statuses()
            .into_iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, s)| match s {
                Status::Running { pid, .. } => Some(pid),
                _ => None,
            })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn restarts_killed_program_and_stops() {
        procs::start_reaper().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let ready: PathBuf = dir.path().join("ready");
        let mut first = spec(
            "first",
            &format!("touch {}; exec sleep 100", ready.display()),
            10,
        );
        first.ready_path = Some(ready.clone());
        let second = spec(
            "second",
            &format!("test -e {} && exec sleep 100", ready.display()),
            20,
        );
        let sup = Supervisor::new(vec![first, second]);
        sup.start_all().await;
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(sup.healthy(), "{:?}", sup.statuses());

        let old = pid_of(&sup, "second").unwrap();
        nix::sys::signal::kill(Pid::from_raw(old), Signal::SIGKILL).unwrap();
        let mut new = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            new = pid_of(&sup, "second").filter(|p| *p != old);
            if new.is_some() {
                break;
            }
        }
        assert!(
            new.is_some(),
            "program was not restarted: {:?}",
            sup.statuses()
        );

        sup.stop_all().await;
        assert!(sup.statuses().iter().all(|(_, s)| *s == Status::Stopped));
        assert!(sup.healthy(), "stopped programs are not wanted");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn restart_group_swaps_spec() {
        procs::start_reaper().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let sup = Supervisor::new(vec![spec(
            "x",
            &format!("echo one > {}; exec sleep 100", out.display()),
            10,
        )]);
        sup.start_all().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        sup.restart_x_group(vec![spec(
            "x",
            &format!("echo two > {}; exec sleep 100", out.display()),
            10,
        )])
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "two");
        sup.stop_all().await;
    }

    #[test]
    fn secrets_are_removed() {
        let (cmd, _) = build_command(&spec("x", "true", 1)).unwrap();
        let removed: Vec<_> = cmd
            .get_envs()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| k.to_owned())
            .collect();
        for s in SECRET_VARS {
            assert!(removed.iter().any(|k| k == *s), "{s} not removed");
        }
    }
}
