//! Who controls the desktop: the person, the agents, or both.
//!
//! The `person` mode is the pause from the person's side: agent input is
//! refused while it holds. Pausing remembers the mode it left, so resuming
//! goes back to it.

use std::sync::Mutex;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The person drives; agent input is refused.
    Person,
    /// The agent drives; the person watches, and their input takes over.
    Agent,
    /// Both may act.
    Shared,
}

impl Mode {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "person" => Ok(Mode::Person),
            "agent" => Ok(Mode::Agent),
            "shared" => Ok(Mode::Shared),
            other => bail!("CONTROL must be person, agent or shared, not {other:?}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Person => "person",
            Mode::Agent => "agent",
            Mode::Shared => "shared",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Inner {
    mode: Mode,
    /// Where a resume goes from `person`.
    resume: Mode,
}

/// The control mode and the mode a resume goes back to.
pub struct Control {
    inner: Mutex<Inner>,
}

impl Control {
    pub fn new(mode: Mode) -> Self {
        let resume = if mode == Mode::Person {
            Mode::Shared
        } else {
            mode
        };
        Self {
            inner: Mutex::new(Inner { mode, resume }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mode(&self) -> Mode {
        self.lock().mode
    }

    /// Agent input is refused.
    pub fn paused(&self) -> bool {
        self.mode() == Mode::Person
    }

    /// Set the mode; true when it changed. Switching to `person` is the
    /// pause: it remembers the mode it left.
    pub fn set(&self, mode: Mode) -> bool {
        if mode == Mode::Person {
            return self.pause();
        }
        let mut i = self.lock();
        let changed = i.mode != mode;
        i.mode = mode;
        i.resume = mode;
        changed
    }

    /// Switch to `person`, remembering the mode left; true when it changed.
    pub fn pause(&self) -> bool {
        let mut i = self.lock();
        if i.mode == Mode::Person {
            return false;
        }
        i.resume = i.mode;
        i.mode = Mode::Person;
        true
    }

    /// Leave `person` for the remembered mode; true when it changed.
    pub fn resume(&self) -> bool {
        let mut i = self.lock();
        if i.mode != Mode::Person {
            return false;
        }
        i.mode = i.resume;
        true
    }

    /// The person used the desktop: in `agent` mode they take over, and a
    /// resume gives control back to the agent. True when it changed.
    pub fn person_input(&self) -> bool {
        if self.mode() == Mode::Agent {
            self.pause()
        } else {
            false
        }
    }
}

/// What the control mode means for recording (#362). The recorder
/// implements it: in `agent` mode it records agent input whatever `RECORD`
/// says, in `shared` mode it follows `RECORD`.
pub trait Recording: Send + Sync {
    /// Called after every change of mode.
    fn control_changed(&self, mode: Mode);
    /// Agent input is being recorded, for the bar's recording dot.
    fn recording(&self) -> bool;
}

/// No recorder: nothing to force, never recording.
pub struct NoRecording;

impl Recording for NoRecording {
    fn control_changed(&self, _mode: Mode) {}

    fn recording(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_modes() {
        assert_eq!(Mode::parse("person").unwrap(), Mode::Person);
        assert_eq!(Mode::parse(" Agent ").unwrap(), Mode::Agent);
        assert_eq!(Mode::parse("SHARED").unwrap(), Mode::Shared);
        let e = Mode::parse("robot").unwrap_err().to_string();
        assert!(e.contains("CONTROL"), "{e}");
        assert_eq!(Mode::Agent.as_str(), "agent");
        assert_eq!(serde_json::to_string(&Mode::Person).unwrap(), r#""person""#);
    }

    #[test]
    fn set_reports_changes() {
        let c = Control::new(Mode::Shared);
        assert_eq!(c.mode(), Mode::Shared);
        assert!(!c.paused());
        assert!(!c.set(Mode::Shared));
        assert!(c.set(Mode::Agent));
        assert!(c.set(Mode::Person));
        assert!(c.paused());
    }

    #[test]
    fn pause_resumes_to_the_mode_it_left() {
        let c = Control::new(Mode::Agent);
        assert!(c.pause());
        assert_eq!(c.mode(), Mode::Person);
        assert!(!c.pause(), "already paused");
        assert!(c.resume());
        assert_eq!(c.mode(), Mode::Agent);
        assert!(!c.resume(), "not paused");

        c.set(Mode::Shared);
        c.pause();
        c.resume();
        assert_eq!(c.mode(), Mode::Shared);
    }

    #[test]
    fn start_in_person_resumes_to_shared() {
        let c = Control::new(Mode::Person);
        assert!(c.paused());
        assert!(c.resume());
        assert_eq!(c.mode(), Mode::Shared);
    }

    #[test]
    fn set_person_is_the_pause() {
        let c = Control::new(Mode::Agent);
        assert!(c.set(Mode::Person));
        assert!(!c.set(Mode::Person));
        c.resume();
        assert_eq!(c.mode(), Mode::Agent, "the take over from the page");
    }

    #[test]
    fn person_input_takes_over_only_from_agent() {
        let c = Control::new(Mode::Agent);
        assert!(c.person_input());
        assert_eq!(c.mode(), Mode::Person);
        assert!(!c.person_input());
        assert!(c.resume());
        assert_eq!(c.mode(), Mode::Agent, "resume gives it back to the agent");

        let c = Control::new(Mode::Shared);
        assert!(!c.person_input());
        assert_eq!(c.mode(), Mode::Shared);
    }

    #[test]
    fn no_recording() {
        let r = NoRecording;
        r.control_changed(Mode::Agent);
        assert!(!r.recording());
    }
}
