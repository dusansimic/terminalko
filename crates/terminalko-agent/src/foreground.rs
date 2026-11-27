//! What a session is actually running.
//!
//! The child a session starts is usually a shell, and the interesting thing is
//! what the shell is running *now* — `vim`, `cargo`, `ssh`. The kernel already
//! tracks that: the pty's **foreground process group** is exactly the job the
//! terminal is talking to. Asking `tcgetpgrp` is one syscall and needs no
//! process-tree walk, and it is right in cases a walk gets wrong, such as a
//! backgrounded job with a newer child.
//!
//! Everything the answer needs beyond that comes from `/proc`. Parsing is
//! separated from reading so it can be tested against recorded files.

use std::os::fd::BorrowedFd;
use std::path::PathBuf;

/// What is running in the foreground of a session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Foreground {
    /// Process group leading the terminal's foreground job.
    pub pid: i32,
    /// Short name, as `/proc/<pid>/comm` reports it.
    pub name: String,
    /// The command line, joined with spaces, when it is readable.
    pub command: String,
    /// Whether it runs as root.
    pub is_root: bool,
}

impl Foreground {
    /// The name to show, preferring something readable over nothing.
    #[must_use]
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            String::new()
        } else {
            self.name.clone()
        }
    }
}

/// Looks up what a pty's foreground job is.
///
/// Returns `None` when the terminal has no foreground group — the session has
/// ended, or the descriptor is no longer a terminal.
#[must_use]
pub fn of_pty(master: BorrowedFd<'_>) -> Option<Foreground> {
    let pgid = rustix::termios::tcgetpgrp(master)
        .ok()?
        .as_raw_nonzero()
        .get();
    Some(read(pgid))
}

/// Everything `/proc` knows about a process, as far as this needs it.
#[must_use]
pub fn read(pid: i32) -> Foreground {
    let dir = PathBuf::from(format!("/proc/{pid}"));

    let name = std::fs::read_to_string(dir.join("comm"))
        .map(|text| text.trim().to_owned())
        .unwrap_or_default();

    let command = std::fs::read(dir.join("cmdline"))
        .map(|bytes| parse_cmdline(&bytes))
        .unwrap_or_default();

    let is_root = std::fs::read_to_string(dir.join("status"))
        .map(|text| parse_is_root(&text))
        .unwrap_or(false);

    Foreground {
        pid,
        name,
        command,
        is_root,
    }
}

/// `/proc/<pid>/cmdline` is NUL-separated and NUL-terminated.
#[must_use]
pub fn parse_cmdline(bytes: &[u8]) -> String {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect::<Vec<String>>()
        .join(" ")
}

/// The real user id is the first number on the `Uid:` line of
/// `/proc/<pid>/status`.
#[must_use]
pub fn parse_is_root(status: &str) -> bool {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|uid| uid.parse::<u32>().ok())
        .is_some_and(|uid| uid == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_reads_as_one_string() {
        let bytes = b"cargo\0build\0--release\0";
        assert_eq!(parse_cmdline(bytes), "cargo build --release");
    }

    #[test]
    fn an_empty_command_line_is_empty() {
        assert_eq!(parse_cmdline(b""), "");
        assert_eq!(parse_cmdline(b"\0\0"), "");
    }

    #[test]
    fn a_command_line_with_odd_bytes_survives() {
        let bytes = b"weird\xff\0arg\0";
        assert!(parse_cmdline(bytes).contains("arg"));
    }

    #[test]
    fn root_is_read_from_the_uid_line() {
        let status = "Name:\tbash\nState:\tS (sleeping)\nUid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\n";
        assert!(parse_is_root(status));
    }

    #[test]
    fn an_ordinary_user_is_not_root() {
        let status = "Name:\tbash\nUid:\t1000\t1000\t1000\t1000\n";
        assert!(!parse_is_root(status));
    }

    #[test]
    fn a_status_without_a_uid_line_is_not_root() {
        assert!(!parse_is_root("Name:\tbash\n"));
        assert!(!parse_is_root(""));
    }

    #[test]
    fn this_process_can_be_read() {
        let own = read(std::process::id().try_into().expect("a small pid"));

        assert_eq!(own.pid, std::process::id() as i32);
        assert!(!own.name.is_empty(), "every process has a comm");
        assert!(!own.command.is_empty(), "a test binary has a command line");
        // Not "the tests are not root": a packaged build runs %check inside a
        // chroot, and both mock and a plain container may run it as root. What
        // the reader owes is agreement with the real user, whichever it is.
        let euid_is_root = rustix::process::geteuid().is_root();
        assert_eq!(own.is_root, euid_is_root);
        assert_eq!(own.title(), own.name);
    }

    #[test]
    fn a_process_that_does_not_exist_reads_as_nothing() {
        // pid 0 is never a real process, so every file is missing.
        let missing = read(0);

        assert!(missing.name.is_empty());
        assert!(missing.command.is_empty());
        assert!(!missing.is_root);
        assert!(missing.title().is_empty());
    }
}
