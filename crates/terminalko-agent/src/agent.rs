//! What the agent knows: the sessions it is looking after, and the policies for
//! starting and restarting them.
//!
//! Deliberately free of sockets and of the main loop, so the decisions can be
//! tested without either.

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use terminalko_config::{RestartPolicy, SessionKind, Store};
use terminalko_proto::{SessionInfo, SessionSpec, State};

use crate::launch::Launch;
use crate::session::{Session, Spec};

/// Terminal size used for a session nothing has attached to yet. The first
/// window to attach replaces it.
pub const DEFAULT_COLUMNS: u16 = 80;
pub const DEFAULT_ROWS: u16 = 24;

/// Restart backoff: doubles per attempt from the first value, capped at the last.
const BACKOFF: &[Duration] = &[
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(60),
];

/// A session's restart bookkeeping.
#[derive(Debug, Default)]
struct Attempts {
    consecutive: usize,
}

impl Attempts {
    fn delay(&self) -> Duration {
        let index = self.consecutive.saturating_sub(1).min(BACKOFF.len() - 1);
        BACKOFF[index]
    }
}

/// What the agent decided to do about a session that ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterExit {
    /// Leave it stopped.
    Rest,
    /// Start it again after this delay.
    RestartIn(Duration),
}

#[derive(Debug, Default)]
pub struct Agent {
    sessions: HashMap<String, Session>,
    attempts: HashMap<String, Attempts>,
}

impl Agent {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    #[must_use]
    pub fn session_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.sessions.get_mut(id)
    }

    #[must_use]
    pub fn ids(&self) -> Vec<String> {
        self.sessions.keys().cloned().collect()
    }

    /// Sessions the agent is looking after, plus every session that is merely
    /// configured, so a window can show the whole tree from one reply.
    #[must_use]
    pub fn describe(&self, store: &Store) -> Vec<SessionInfo> {
        let mut described: Vec<SessionInfo> = self
            .sessions
            .values()
            .map(|session| SessionInfo {
                id: session.id().to_owned(),
                state: session.state().clone(),
                cwd: session.cwd().map(ToOwned::to_owned),
                // Looked up on demand: listing is rare, and a cache would only be
                // another thing to keep honest.
                program: session
                    .foreground()
                    .map(|job| job.title())
                    .filter(|title| !title.is_empty()),
            })
            .collect();

        for session in store.layout().sessions() {
            if !self.sessions.contains_key(session.id()) {
                described.push(SessionInfo {
                    id: session.id().to_owned(),
                    state: State::Stopped,
                    cwd: session.cwd(),
                    program: None,
                });
            }
        }

        described.sort_by(|left, right| left.id.cmp(&right.id));
        described
    }

    /// Whether any session is running, which is what keeps the agent alive.
    #[must_use]
    pub fn has_running_sessions(&self) -> bool {
        self.sessions
            .values()
            .any(|session| session.state().is_running())
    }

    /// Reads whatever detached sessions have produced.
    ///
    /// Returns the ids that produced something, for logging.
    pub fn pump_detached(&mut self) -> Vec<String> {
        let mut active = Vec::new();

        for (id, session) in &mut self.sessions {
            match session.pump() {
                Ok(0) => {}
                Ok(_) => active.push(id.clone()),
                Err(error) => {
                    glib::g_debug!("terminalko-agent", "reading {id} failed: {error}");
                }
            }
        }

        active
    }

    /// Starts a session, replacing one that has already exited.
    ///
    /// # Errors
    ///
    /// If the session is already running, or the child cannot be started.
    pub fn start(&mut self, spec: &Spec) -> io::Result<&Session> {
        if let Some(existing) = self.sessions.get(&spec.id) {
            if existing.state().is_running() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "the session is already running",
                ));
            }
        }

        // A container session may be asked to bring its container up first.
        Session::start_container(spec)?;

        let session = Session::start(spec, DEFAULT_COLUMNS, DEFAULT_ROWS)?;
        self.sessions.insert(spec.id.clone(), session);

        self.sessions
            .get(&spec.id)
            .ok_or_else(|| io::Error::other("the session vanished as it was inserted"))
    }

    /// Records an exit and decides what happens next.
    pub fn note_exit(&mut self, id: &str, code: i32, policy: RestartPolicy) -> AfterExit {
        if let Some(session) = self.sessions.get_mut(id) {
            session.mark_exited(code);
        }

        let restart = match policy {
            RestartPolicy::Never => false,
            RestartPolicy::Always => true,
            RestartPolicy::OnFailure => code != 0,
        };

        if !restart {
            self.attempts.remove(id);
            return AfterExit::Rest;
        }

        let attempts = self.attempts.entry(id.to_owned()).or_default();
        attempts.consecutive += 1;

        AfterExit::RestartIn(attempts.delay())
    }

    /// Forgets a session's restart history, so a session that has been running
    /// happily does not inherit an old backoff.
    pub fn note_settled(&mut self, id: &str) {
        self.attempts.remove(id);
    }

    /// Drops a session the agent no longer looks after.
    pub fn forget(&mut self, id: &str) -> Option<Session> {
        self.attempts.remove(id);
        self.sessions.remove(id)
    }

    /// Sessions configured to start by themselves.
    #[must_use]
    pub fn autostart_specs(store: &Store) -> Vec<Spec> {
        store
            .layout()
            .sessions()
            .iter()
            .filter(|session| session.may_autostart())
            .map(spec_from_config)
            .collect()
    }

    /// Builds a spec from stored configuration.
    #[must_use]
    pub fn spec_for(store: &Store, id: &str) -> Option<Spec> {
        store
            .layout()
            .sessions()
            .iter()
            .find(|session| session.id() == id)
            .map(spec_from_config)
    }

    /// The restart policy configured for a session, or never for one the agent
    /// was handed directly.
    #[must_use]
    pub fn policy_for(store: &Store, id: &str) -> RestartPolicy {
        store
            .layout()
            .sessions()
            .iter()
            .find(|session| session.id() == id)
            .map_or(RestartPolicy::Never, terminalko_config::Session::restart)
    }
}

fn spec_from_config(session: &terminalko_config::Session) -> Spec {
    Spec {
        id: session.id().to_owned(),
        command: session.command(),
        cwd: session.cwd(),
        env: session.env().into_iter().collect(),
        persistent: session.persistent(),
        launch: launch_from_config(session),
    }
}

/// Reads what a session connects to out of its configuration.
fn launch_from_config(session: &terminalko_config::Session) -> Launch {
    match session.kind() {
        SessionKind::Local => Launch::Local {
            login_shell: session.login_shell(),
        },
        SessionKind::Ssh => Launch::Ssh {
            host: session.ssh_host(),
            port: session.ssh_port(),
            user: session.ssh_user(),
            extra: session.ssh_extra_args(),
        },
        SessionKind::Container => Launch::Container {
            runtime: session.container_runtime(),
            name: session.container_name(),
            autostart: session.container_autostart(),
        },
        SessionKind::Root => Launch::Root {
            method: session.escalation(),
            user: session.escalation_user(),
        },
    }
}

/// A spec sent over the socket describes a local session. Anything else is
/// configured, and the agent reads that configuration itself rather than trusting
/// a window to describe how to become root.
impl From<SessionSpec> for Spec {
    fn from(spec: SessionSpec) -> Self {
        Self {
            id: spec.id,
            command: spec.command,
            cwd: spec.cwd,
            env: spec.env,
            persistent: spec.persistent,
            launch: Launch::Local { login_shell: false },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(id: &str, command: &[&str]) -> Spec {
        Spec {
            id: id.to_owned(),
            command: command.iter().map(|part| (*part).to_owned()).collect(),
            ..Spec::default()
        }
    }

    #[test]
    fn a_session_that_should_never_restart_rests() {
        let mut agent = Agent::new();
        assert_eq!(
            agent.note_exit("a", 1, RestartPolicy::Never),
            AfterExit::Rest
        );
    }

    #[test]
    fn on_failure_restarts_only_after_a_failure() {
        let mut agent = Agent::new();

        assert_eq!(
            agent.note_exit("a", 0, RestartPolicy::OnFailure),
            AfterExit::Rest
        );
        assert!(matches!(
            agent.note_exit("a", 2, RestartPolicy::OnFailure),
            AfterExit::RestartIn(_)
        ));
    }

    #[test]
    fn always_restarts_even_after_success() {
        let mut agent = Agent::new();
        assert!(matches!(
            agent.note_exit("a", 0, RestartPolicy::Always),
            AfterExit::RestartIn(_)
        ));
    }

    #[test]
    fn repeated_failures_back_off_and_then_stop_growing() {
        let mut agent = Agent::new();
        let mut delays = Vec::new();

        for _ in 0..12 {
            if let AfterExit::RestartIn(delay) = agent.note_exit("a", 1, RestartPolicy::Always) {
                delays.push(delay);
            }
        }

        assert_eq!(
            delays.first(),
            Some(&BACKOFF[0]),
            "the first retry is quick"
        );
        assert!(
            delays.windows(2).all(|pair| pair[0] <= pair[1]),
            "backoff must never shrink: {delays:?}"
        );
        assert_eq!(
            delays.last(),
            Some(&BACKOFF[BACKOFF.len() - 1]),
            "backoff is capped so a broken session cannot spin"
        );
    }

    #[test]
    fn a_settled_session_starts_its_backoff_afresh() {
        let mut agent = Agent::new();

        for _ in 0..5 {
            let _ = agent.note_exit("a", 1, RestartPolicy::Always);
        }
        agent.note_settled("a");

        assert_eq!(
            agent.note_exit("a", 1, RestartPolicy::Always),
            AfterExit::RestartIn(BACKOFF[0])
        );
    }

    #[test]
    fn a_running_session_cannot_be_started_twice() {
        let mut agent = Agent::new();
        agent
            .start(&spec("a", &["/bin/cat"]))
            .expect("the first start works");

        let second = agent.start(&spec("a", &["/bin/cat"]));

        assert_eq!(
            second.err().map(|error| error.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );

        if let Some(session) = agent.session("a") {
            let _ = session.signal(rustix::process::Signal::TERM);
        }
    }

    #[test]
    fn an_exited_session_can_be_started_again() {
        let mut agent = Agent::new();
        agent
            .start(&spec("a", &["/bin/sh", "-c", "exit 0"]))
            .expect("starts");
        let _ = agent.note_exit("a", 0, RestartPolicy::Never);

        assert!(
            agent.start(&spec("a", &["/bin/cat"])).is_ok(),
            "a session that has ended may start again"
        );

        if let Some(session) = agent.session("a") {
            let _ = session.signal(rustix::process::Signal::TERM);
        }
    }

    #[test]
    fn running_sessions_keep_the_agent_alive() {
        let mut agent = Agent::new();
        assert!(!agent.has_running_sessions());

        agent.start(&spec("a", &["/bin/cat"])).expect("starts");
        assert!(agent.has_running_sessions());

        let _ = agent.note_exit("a", 0, RestartPolicy::Never);
        assert!(!agent.has_running_sessions());

        if let Some(session) = agent.forget("a") {
            let _ = session.signal(rustix::process::Signal::TERM);
        }
    }
}
