//! A running session: a child process on a pty the agent owns.
//!
//! The agent holds the master descriptor for the whole life of the session and
//! hands *duplicates* to windows. That is the single decision that makes
//! sessions outlive windows: while the agent's copy is open, closing a window
//! cannot send the child `SIGHUP`.
//!
//! While no window is attached the agent reads the pty into a [`Ring`] so the
//! output is not lost and the child is not blocked by a full pty buffer. While a
//! window is attached the agent does not read at all — the window has the same
//! descriptor and reads it directly, so output never passes through here.

use std::ffi::OsString;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

use terminalko_proto::State;

use crate::pty;
use crate::ring::Ring;

/// What terminal Terminalko claims to be. VTE implements xterm's sequences with
/// 256 colours, and `xterm-256color` is the entry every system has.
const TERM: &str = "xterm-256color";

/// Variables that belong to the agent and must not reach a session. The
/// GSettings ones are how an uninstalled build finds its schema; leaking them
/// would point every shell at a development build's files.
const NOT_INHERITED: &[&str] = &[
    "GSETTINGS_SCHEMA_DIR",
    "GSETTINGS_BACKEND",
    "TK_AGENT_PATH",
    "TK_RUNTIME_DIR",
];

/// What to run.
#[derive(Debug, Clone)]
pub struct Spec {
    pub id: String,
    /// Empty means the user's shell.
    pub command: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub persistent: bool,
}

impl Spec {
    /// The argument list to execute, resolving an empty command to the shell.
    #[must_use]
    pub fn argv(&self) -> Vec<String> {
        if self.command.is_empty() {
            vec![default_shell()]
        } else {
            self.command.clone()
        }
    }
}

/// A session the agent is looking after.
#[derive(Debug)]
pub struct Session {
    id: String,
    /// The agent's own copy of the pty master. Never closed while the session
    /// lives.
    master: OwnedFd,
    pid: i32,
    state: State,
    ring: Ring,
    attached: bool,
    persistent: bool,
    cwd: Option<String>,
}

impl Session {
    /// Starts a child on a fresh pty.
    ///
    /// # Errors
    ///
    /// If a pty cannot be allocated or the program cannot be executed.
    pub fn start(spec: &Spec, columns: u16, rows: u16) -> io::Result<Self> {
        let pair = pty::Pair::open()?;
        pty::set_size(pair.master(), columns, rows)?;

        let argv = spec.argv();
        let (program, arguments) = argv
            .split_first()
            .ok_or_else(|| io::Error::other("a session needs something to run"))?;

        let mut command = Command::new(program);
        command.args(arguments);

        if let Some(cwd) = &spec.cwd {
            command.current_dir(expand_home(cwd));
        }

        for key in NOT_INHERITED {
            command.env_remove(key);
        }

        // The agent spawns the child, so describing the terminal is its job. A
        // session's own environment is applied afterwards and therefore wins.
        command.env("TERM", TERM);
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "terminalko");
        command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));

        for (key, value) in &spec.env {
            command.env(key, value);
        }

        // The child gets the peer end on all three standard descriptors. Its own
        // session and controlling terminal make it independent of the agent, so
        // job control and signals behave as in any terminal.
        let peer = pair.peer;
        command.stdin(peer.try_clone()?);
        command.stdout(peer.try_clone()?);
        command.stderr(peer.try_clone()?);

        let peer_for_child = peer.try_clone()?;
        unsafe {
            command.pre_exec(move || {
                // A session of its own, then the pty becomes its controlling
                // terminal: that is what makes job control and Ctrl+C work.
                rustix::process::setsid()?;

                // rustix does not wrap TIOCSCTTY.
                if libc::ioctl(peer_for_child.as_raw_fd(), libc::TIOCSCTTY, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }

                Ok(())
            });
        }

        let child = command.spawn()?;
        let pid = i32::try_from(child.id()).unwrap_or(-1);

        // `child` is dropped without waiting: reaping is the caller's business,
        // because who does it differs between the agent's main loop and tests.
        std::mem::forget(child);
        drop(peer);

        Ok(Self {
            id: spec.id.clone(),
            master: pair.master,
            pid,
            state: State::Running {
                pid,
                attached: false,
            },
            ring: Ring::default(),
            attached: false,
            persistent: spec.persistent,
            cwd: spec.cwd.clone(),
        })
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn pid(&self) -> i32 {
        self.pid
    }

    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    #[must_use]
    pub fn is_attached(&self) -> bool {
        self.attached
    }

    #[must_use]
    pub fn is_persistent(&self) -> bool {
        self.persistent
    }

    #[must_use]
    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    #[must_use]
    pub fn master(&self) -> BorrowedFd<'_> {
        self.master.as_fd()
    }

    /// Buffered output waiting to be replayed.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.ring.len()
    }

    /// Buffered output without consuming it. [`Self::attach`] is what hands it
    /// over; this is for reporting on a session that nothing is attached to.
    #[must_use]
    pub fn buffered_contents(&self) -> Vec<u8> {
        self.ring.contents()
    }

    #[must_use]
    pub fn dropped_output(&self) -> bool {
        self.ring.is_truncated()
    }

    /// Reads whatever the child has written into the replay buffer.
    ///
    /// Only meaningful while detached; a window that is attached reads the same
    /// descriptor, and both reading would divide the output between them.
    ///
    /// # Errors
    ///
    /// Any read error other than "nothing available yet".
    pub fn pump(&mut self) -> io::Result<usize> {
        if self.attached {
            return Ok(0);
        }

        let mut buffer = [0_u8; 8192];
        let mut total = 0;

        loop {
            match rustix::io::read(&self.master, &mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    self.ring.extend(&buffer[..count]);
                    total += count;
                    if count < buffer.len() {
                        break;
                    }
                }
                Err(rustix::io::Errno::AGAIN) => break,
                Err(rustix::io::Errno::INTR) => continue,
                // The child closed the pty. Its exit arrives separately, through
                // whoever reaps it.
                Err(rustix::io::Errno::IO) => break,
                Err(error) => return Err(error.into()),
            }
        }

        Ok(total)
    }

    /// Hands a window the pty.
    ///
    /// Returns a duplicate of the master and the buffered output. The caller
    /// must feed the replay to the terminal *before* installing the descriptor,
    /// so that history and live output stay in order. Anything the child wrote
    /// and the agent has not read yet is still in the kernel's pty buffer and
    /// arrives after the replay, which is why nothing is lost in the handover.
    ///
    /// # Errors
    ///
    /// If the descriptor cannot be duplicated or the size cannot be set.
    pub fn attach(&mut self, columns: u16, rows: u16) -> io::Result<(OwnedFd, Vec<u8>)> {
        let duplicate = self.master.try_clone()?;
        pty::set_size(self.master(), columns, rows)?;

        let replay = self.ring.take();
        self.attached = true;
        if let State::Running { pid, .. } = self.state {
            self.state = State::Running {
                pid,
                attached: true,
            };
        }

        Ok((duplicate, replay))
    }

    /// Takes the pty back once a window has let go of it.
    pub fn detach(&mut self) {
        self.attached = false;
        if let State::Running { pid, .. } = self.state {
            self.state = State::Running {
                pid,
                attached: false,
            };
        }
    }

    /// Records that the child ended. The agent's main loop and the tests both
    /// reap children themselves, so the state transition lives here and the
    /// reaping does not.
    pub fn mark_exited(&mut self, code: i32) {
        self.state = State::Exited { code };
        self.attached = false;
    }

    pub fn mark_failed(&mut self, error: &str) {
        self.state = State::Failed {
            error: error.to_owned(),
        };
    }

    /// Sends a signal to the child's process group, which is what a terminal
    /// does: the whole job stops, not just its leader.
    ///
    /// # Errors
    ///
    /// If the process group is gone.
    pub fn signal(&self, signal: rustix::process::Signal) -> io::Result<()> {
        let pid = rustix::process::Pid::from_raw(self.pid)
            .ok_or_else(|| io::Error::other("the session has no process"))?;

        rustix::process::kill_process_group(pid, signal)?;
        Ok(())
    }

    /// Resizes the terminal.
    ///
    /// # Errors
    ///
    /// If the descriptor is no longer a terminal.
    pub fn resize(&self, columns: u16, rows: u16) -> io::Result<()> {
        pty::set_size(self.master(), columns, rows)
    }
}

/// The user's shell, falling back to one that is guaranteed to exist.
fn default_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned())
}

/// Expands a leading `~`, which is how session working directories are written
/// by hand.
fn expand_home(path: &str) -> OsString {
    let Some(rest) = path.strip_prefix('~') else {
        return OsString::from(path);
    };

    let Some(home) = std::env::var_os("HOME") else {
        return OsString::from(path);
    };

    let mut expanded = home;
    expanded.push(rest);
    expanded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_command_becomes_the_shell() {
        let spec = Spec {
            id: "a".to_owned(),
            command: Vec::new(),
            cwd: None,
            env: Vec::new(),
            persistent: false,
        };

        assert_eq!(spec.argv(), vec![default_shell()]);
    }

    #[test]
    fn a_command_is_used_as_given() {
        let spec = Spec {
            id: "a".to_owned(),
            command: vec!["htop".to_owned(), "-d".to_owned(), "5".to_owned()],
            cwd: None,
            env: Vec::new(),
            persistent: false,
        };

        assert_eq!(spec.argv(), ["htop", "-d", "5"]);
    }

    #[test]
    fn a_leading_tilde_expands() {
        let home = std::env::var_os("HOME").unwrap_or_default();
        let mut expected = home.clone();
        expected.push("/Projects");

        assert_eq!(expand_home("~/Projects"), expected);
        assert_eq!(expand_home("/tmp/x"), OsString::from("/tmp/x"));
    }
}
