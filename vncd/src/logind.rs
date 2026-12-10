//! `vncd logind <user>`: a stand-in for systemd-logind on the system bus.
//!
//! GNOME Shell on Wayland crashes at start when nothing owns
//! `org.freedesktop.login1`. The container has no systemd, so this answers
//! the calls the shell and its helpers make: one active session of the
//! desktop user, no power or sleep actions, and inhibitor locks that are
//! file descriptors nobody acts on.

use std::os::fd::OwnedFd;
use std::sync::Mutex;

use anyhow::{Context, Result};
use nix::unistd::User;
use tracing::info;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{self, OwnedObjectPath};
use zbus::{fdo, interface};

use crate::programs::LOGIND_READY;

pub const SESSION_ID: &str = "c1";
pub const SEAT_ID: &str = "seat0";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/c1";
const SEAT_PATH: &str = "/org/freedesktop/login1/seat/seat0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
}

impl Account {
    fn user_path(&self) -> OwnedObjectPath {
        path(&format!("/org/freedesktop/login1/user/_{}", self.uid))
    }
}

fn path(p: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(p).expect("valid object path")
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.login1")]
pub enum LoginError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NoSuchUser(String),
    NoSuchSession(String),
}

pub struct Manager {
    account: Account,
    /// Write ends of inhibitor pipes. Holding them keeps every lock valid
    /// for as long as the caller keeps its read end.
    inhibitors: Mutex<Vec<OwnedFd>>,
}

impl Manager {
    pub fn new(account: Account) -> Self {
        Self {
            account,
            inhibitors: Mutex::default(),
        }
    }

    fn session_for(&self, uid: Option<u32>) -> Result<OwnedObjectPath, LoginError> {
        match uid {
            Some(u) if u != self.account.uid => {
                Err(LoginError::NoSuchSession(format!("no session for uid {u}")))
            }
            _ => Ok(path(SESSION_PATH)),
        }
    }
}

#[interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    /// The read end of a pipe. Nothing ever waits for it to close.
    fn inhibit(
        &self,
        what: &str,
        who: &str,
        why: &str,
        mode: &str,
    ) -> fdo::Result<zvariant::OwnedFd> {
        info!("inhibitor {mode} {what} for {who}: {why}");
        let (r, w) = nix::unistd::pipe().map_err(|e| fdo::Error::Failed(e.to_string()))?;
        self.inhibitors.lock().unwrap().push(w);
        Ok(r.into())
    }

    fn get_session(&self, id: &str) -> Result<OwnedObjectPath, LoginError> {
        if id == SESSION_ID || id.is_empty() || id == "auto" {
            Ok(path(SESSION_PATH))
        } else {
            Err(LoginError::NoSuchSession(format!("no session {id:?}")))
        }
    }

    /// Every process in the container belongs to the one session.
    #[zbus(name = "GetSessionByPID")]
    fn get_session_by_pid(&self, _pid: u32) -> Result<OwnedObjectPath, LoginError> {
        self.session_for(None)
    }

    fn get_user(&self, uid: u32) -> Result<OwnedObjectPath, LoginError> {
        if uid == self.account.uid {
            Ok(self.account.user_path())
        } else {
            Err(LoginError::NoSuchUser(format!("no user with uid {uid}")))
        }
    }

    #[zbus(name = "GetUserByPID")]
    fn get_user_by_pid(&self, _pid: u32) -> Result<OwnedObjectPath, LoginError> {
        Ok(self.account.user_path())
    }

    fn list_sessions(&self) -> Vec<(String, u32, String, String, OwnedObjectPath)> {
        vec![(
            SESSION_ID.into(),
            self.account.uid,
            self.account.name.clone(),
            SEAT_ID.into(),
            path(SESSION_PATH),
        )]
    }

    fn list_users(&self) -> Vec<(u32, String, OwnedObjectPath)> {
        vec![(
            self.account.uid,
            self.account.name.clone(),
            self.account.user_path(),
        )]
    }

    fn can_power_off(&self) -> &str {
        "na"
    }
    fn can_reboot(&self) -> &str {
        "na"
    }
    fn can_suspend(&self) -> &str {
        "na"
    }
    fn can_hibernate(&self) -> &str {
        "na"
    }
    fn can_hybrid_sleep(&self) -> &str {
        "na"
    }
    fn can_suspend_then_hibernate(&self) -> &str {
        "na"
    }
    fn can_reboot_to_boot_loader_menu(&self) -> &str {
        "na"
    }
    fn can_reboot_to_firmware_setup(&self) -> &str {
        "na"
    }

    #[zbus(signal)]
    async fn prepare_for_sleep(emitter: &SignalEmitter<'_>, start: bool) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn prepare_for_shutdown(emitter: &SignalEmitter<'_>, start: bool) -> zbus::Result<()>;

    #[zbus(property)]
    fn preparing_for_sleep(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn preparing_for_shutdown(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn idle_hint(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn docked(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn lid_closed(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn on_external_power(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn block_inhibited(&self) -> &str {
        ""
    }
    #[zbus(property)]
    fn delay_inhibited(&self) -> &str {
        ""
    }
}

/// The desktop user's only session: active, local, never locked.
pub struct Session {
    account: Account,
}

#[interface(name = "org.freedesktop.login1.Session")]
impl Session {
    fn activate(&self) {}
    fn lock(&self) {}
    fn unlock(&self) {}
    fn set_locked_hint(&self, _locked: bool) {}
    fn set_idle_hint(&self, _idle: bool) {}

    #[zbus(property)]
    fn id(&self) -> &str {
        SESSION_ID
    }
    #[zbus(property)]
    fn name(&self) -> &str {
        &self.account.name
    }
    #[zbus(property)]
    fn user(&self) -> (u32, OwnedObjectPath) {
        (self.account.uid, self.account.user_path())
    }
    #[zbus(property)]
    fn seat(&self) -> (String, OwnedObjectPath) {
        (SEAT_ID.into(), path(SEAT_PATH))
    }
    #[zbus(property, name = "Type")]
    fn kind(&self) -> &str {
        "wayland"
    }
    #[zbus(property)]
    fn class(&self) -> &str {
        "user"
    }
    #[zbus(property)]
    fn active(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn remote(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn state(&self) -> &str {
        "active"
    }
    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn idle_hint(&self) -> bool {
        false
    }
}

pub struct UserObject {
    account: Account,
}

#[interface(name = "org.freedesktop.login1.User")]
impl UserObject {
    #[zbus(property, name = "UID")]
    fn uid(&self) -> u32 {
        self.account.uid
    }
    #[zbus(property, name = "GID")]
    fn gid(&self) -> u32 {
        self.account.gid
    }
    #[zbus(property)]
    fn name(&self) -> &str {
        &self.account.name
    }
    #[zbus(property)]
    fn state(&self) -> &str {
        "active"
    }
    #[zbus(property)]
    fn display(&self) -> (String, OwnedObjectPath) {
        (SESSION_ID.into(), path(SESSION_PATH))
    }
    #[zbus(property)]
    fn sessions(&self) -> Vec<(String, OwnedObjectPath)> {
        vec![(SESSION_ID.into(), path(SESSION_PATH))]
    }
    #[zbus(property)]
    fn idle_hint(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn linger(&self) -> bool {
        false
    }
}

pub fn lookup(user: &str) -> Result<Account> {
    let u = User::from_name(user)?.with_context(|| format!("no user {user:?}"))?;
    Ok(Account {
        name: user.into(),
        uid: u.uid.as_raw(),
        gid: u.gid.as_raw(),
    })
}

/// Serve the objects on `conn` under their logind paths.
pub async fn serve_at(conn: &zbus::Connection, account: &Account) -> Result<()> {
    let objects = conn.object_server();
    objects
        .at(MANAGER_PATH, Manager::new(account.clone()))
        .await?;
    objects
        .at(
            SESSION_PATH,
            Session {
                account: account.clone(),
            },
        )
        .await?;
    objects
        .at(
            account.user_path(),
            UserObject {
                account: account.clone(),
            },
        )
        .await?;
    Ok(())
}

/// Entry of `vncd logind <user>`. Runs until killed.
pub fn main(user: &str) -> Result<()> {
    let account = lookup(user)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let conn = zbus::connection::Builder::system()?.build().await?;
        serve_at(&conn, &account).await?;
        conn.request_name("org.freedesktop.login1")
            .await
            .context("cannot own org.freedesktop.login1")?;
        std::fs::write(LOGIND_READY, b"")?;
        info!("logind stand-in for {} (uid {})", account.name, account.uid);
        std::future::pending::<()>().await;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Account {
        Account {
            name: "doro".into(),
            uid: 1000,
            gid: 1000,
        }
    }

    #[test]
    fn answers_for_the_desktop_user() {
        let m = Manager::new(account());
        assert_eq!(m.get_session("c1").unwrap().as_str(), SESSION_PATH);
        assert_eq!(m.get_session("auto").unwrap().as_str(), SESSION_PATH);
        assert!(matches!(
            m.get_session("c7"),
            Err(LoginError::NoSuchSession(_))
        ));
        assert_eq!(m.get_session_by_pid(4242).unwrap().as_str(), SESSION_PATH);
        assert_eq!(
            m.get_user(1000).unwrap().as_str(),
            "/org/freedesktop/login1/user/_1000"
        );
        assert!(matches!(m.get_user(0), Err(LoginError::NoSuchUser(_))));
        let s = m.list_sessions();
        assert_eq!(s.len(), 1);
        assert_eq!(
            (s[0].0.as_str(), s[0].1, s[0].2.as_str()),
            ("c1", 1000, "doro")
        );
    }

    #[test]
    fn no_power_actions() {
        let m = Manager::new(account());
        for a in [
            m.can_power_off(),
            m.can_reboot(),
            m.can_suspend(),
            m.can_hibernate(),
            m.can_hybrid_sleep(),
            m.can_suspend_then_hibernate(),
            m.can_reboot_to_boot_loader_menu(),
        ] {
            assert_eq!(a, "na");
        }
    }

    #[test]
    fn inhibitor_is_an_open_pipe() {
        let m = Manager::new(account());
        let fd = m.inhibit("sleep", "GNOME Shell", "test", "delay").unwrap();
        let flags = nix::fcntl::fcntl(&fd, nix::fcntl::FcntlArg::F_GETFD);
        assert!(flags.is_ok(), "the descriptor is valid");
        assert_eq!(
            m.inhibitors.lock().unwrap().len(),
            1,
            "the write end stays open"
        );
    }
}
