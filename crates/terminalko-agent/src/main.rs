//! The session agent.
//!
//! Started on demand by a window, and outlives it: sessions keep running with
//! no window attached. It exits by itself once it has no windows and no
//! sessions. See `docs/spec/session-agent.md`.

use std::fs::{File, OpenOptions};
use std::io;
use std::process::ExitCode;
use std::time::Duration;

use rustix::fs::{FlockOperation, flock};
use terminalko_agent::{paths, server::Server};
use terminalko_config::{Settings, Store};

fn main() -> ExitCode {
    glib::set_prgname(Some("terminalko-agent"));

    let idle_timeout = match parse_arguments() {
        Ok(timeout) => timeout,
        Err(message) => {
            eprintln!("terminalko-agent: {message}");
            eprintln!("usage: terminalko-agent [--idle-timeout SECONDS]");
            return ExitCode::from(2);
        }
    };

    if let Err(error) = paths::ensure_runtime_dir() {
        eprintln!("terminalko-agent: cannot create the runtime directory: {error}");
        return ExitCode::FAILURE;
    }

    // One agent per user. Whoever holds the lock owns the socket; a second one
    // started by a racing window simply steps aside.
    let _lock = match acquire_lock() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            glib::g_message!("terminalko-agent", "another agent is already running");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("terminalko-agent: cannot take the lock: {error}");
            return ExitCode::FAILURE;
        }
    };

    // Holding the lock means no other agent is listening, so a socket left over
    // from a crash is stale and can go.
    remove_stale_socket();

    let idle_timeout = idle_timeout
        .unwrap_or_else(|| Duration::from_secs(u64::from(Settings::new().agent_idle_timeout())));

    let server = Server::new(Store::new(), idle_timeout);

    if let Err(error) = server.listen(&paths::socket_path()) {
        eprintln!("terminalko-agent: cannot listen: {error}");
        return ExitCode::FAILURE;
    }

    glib::g_message!(
        "terminalko-agent",
        "listening on {}",
        paths::socket_path().display()
    );

    server.run();
    server.cleanup();

    ExitCode::SUCCESS
}

/// Only one option, so no argument-parsing dependency.
fn parse_arguments() -> Result<Option<Duration>, String> {
    let mut arguments = std::env::args().skip(1);
    let mut idle_timeout = None;

    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--idle-timeout" => {
                let value = arguments
                    .next()
                    .ok_or_else(|| "--idle-timeout needs a number of seconds".to_owned())?;
                let seconds = value
                    .parse::<u64>()
                    .map_err(|_| format!("{value} is not a number of seconds"))?;
                idle_timeout = Some(Duration::from_secs(seconds));
            }
            other => return Err(format!("unknown option {other}")),
        }
    }

    Ok(idle_timeout)
}

/// Takes the exclusive lock, or reports that someone else holds it.
fn acquire_lock() -> io::Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(paths::lock_path())?;

    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(file)),
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn remove_stale_socket() {
    let path = paths::socket_path();
    match std::fs::remove_file(&path) {
        Ok(()) => glib::g_message!(
            "terminalko-agent",
            "removed a stale socket at {}",
            path.display()
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => glib::g_warning!(
            "terminalko-agent",
            "could not remove {}: {error}",
            path.display()
        ),
    }
}
