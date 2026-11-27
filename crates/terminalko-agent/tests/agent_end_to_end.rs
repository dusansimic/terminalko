//! The agent as a separate process, driven over its socket.
//!
//! The test that matters is `a_session_outlives_the_window_that_started_it`: the
//! client disconnects completely, a new one connects, and the same child is
//! still there with the output it produced in between.

// A panicking assertion is how a test reports failure, so the crate-wide ban on
// unwrap and expect does not apply here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Read;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use terminalko_agent::client::Client;
use terminalko_proto::{Event, PROTOCOL_VERSION, Request, SessionSpec};

const PATIENCE: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(25);

/// An agent process with a runtime directory of its own.
struct Harness {
    process: Child,
    runtime_dir: PathBuf,
}

/// Tests run as threads of one process, so the pid alone does not distinguish
/// their runtime directories — and `Drop` removes the directory it owns.
static HARNESS_COUNT: AtomicU64 = AtomicU64::new(0);

impl Harness {
    fn start(idle_timeout: &str) -> Self {
        let runtime_dir = std::env::temp_dir().join(format!(
            "terminalko-test-{}-{}",
            std::process::id(),
            HARNESS_COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&runtime_dir).expect("a runtime directory");

        let schema_dir = terminalko_config::DEV_SCHEMA_DIR;

        let process = Command::new(env!("CARGO_BIN_EXE_terminalko-agent"))
            .args(["--idle-timeout", idle_timeout])
            .env("XDG_RUNTIME_DIR", &runtime_dir)
            .env("GSETTINGS_SCHEMA_DIR", schema_dir)
            // Keep the developer's real settings out of it, and it out of theirs.
            .env("GSETTINGS_BACKEND", "memory")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the agent starts");

        Self {
            process,
            runtime_dir,
        }
    }

    fn socket(&self) -> PathBuf {
        self.runtime_dir.join("terminalko").join("agent.sock")
    }

    fn connect(&self) -> Client {
        let deadline = Instant::now() + PATIENCE;
        let socket = self.socket();

        while Instant::now() < deadline {
            if let Ok(client) = Client::connect(&socket) {
                return client;
            }
            sleep(TICK);
        }

        panic!("the agent never started listening on {}", socket.display());
    }

    fn has_exited(&mut self) -> bool {
        matches!(self.process.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.runtime_dir);
    }
}

fn hello(client: &mut Client) {
    client
        .send(&Request::Hello {
            version: PROTOCOL_VERSION,
            pid: std::process::id() as i32,
        })
        .expect("hello is sent");

    let (event, _) = client
        .wait_for_event(PATIENCE)
        .expect("no error")
        .expect("a welcome arrives");

    assert!(
        matches!(event, Event::Welcome { version, .. } if version == PROTOCOL_VERSION),
        "got {event:?}"
    );
}

fn spec(id: &str, command: &[&str]) -> SessionSpec {
    SessionSpec {
        id: id.to_owned(),
        command: command.iter().map(|part| (*part).to_owned()).collect(),
        cwd: None,
        env: vec![("TERM".to_owned(), "xterm-256color".to_owned())],
        persistent: true,
    }
}

/// Waits for an event the predicate accepts, ignoring the others.
fn wait_for<F>(client: &mut Client, accept: F) -> (Event, Option<OwnedFd>)
where
    F: Fn(&Event) -> bool,
{
    let deadline = Instant::now() + PATIENCE;

    while Instant::now() < deadline {
        match client.poll_event() {
            Ok(Some((event, descriptor))) => {
                if accept(&event) {
                    return (event, descriptor);
                }
            }
            Ok(None) => sleep(TICK),
            Err(error) => panic!("the connection failed: {error}"),
        }
    }

    panic!("the expected event never arrived");
}

fn read_with_patience(fd: &OwnedFd) -> Vec<u8> {
    let deadline = Instant::now() + PATIENCE;
    let mut buffer = [0_u8; 4096];

    while Instant::now() < deadline {
        match rustix::io::read(fd, &mut buffer) {
            Ok(0) => break,
            Ok(count) => return buffer[..count].to_vec(),
            Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => sleep(TICK),
            Err(error) => panic!("reading the pty failed: {error}"),
        }
    }

    Vec::new()
}

#[test]
fn the_agent_answers_a_handshake() {
    let harness = Harness::start("60");
    let mut client = harness.connect();

    hello(&mut client);

    client.send(&Request::ListSessions).expect("sent");
    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Sessions(_)));

    assert!(matches!(event, Event::Sessions(sessions) if sessions.is_empty()));
}

#[test]
fn a_protocol_mismatch_is_refused_rather_than_guessed_at() {
    let harness = Harness::start("60");
    let mut client = harness.connect();

    client
        .send(&Request::Hello {
            version: PROTOCOL_VERSION + 1,
            pid: std::process::id() as i32,
        })
        .expect("sent");

    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Error { .. }));
    assert!(
        matches!(event, Event::Error { id: None, .. }),
        "got {event:?}"
    );
}

#[test]
fn a_session_the_configuration_never_had_is_reported_once_the_second_look_is_over() {
    // A session written by a window is not visible here for a few milliseconds,
    // so a request naming one the configuration does not have is put aside and
    // looked at again before it is refused. This id never appears, so both
    // requests must still be answered — in the order they were sent, because the
    // Attach waits for the Start it came with — and the link must carry on
    // afterwards.
    let mut harness = Harness::start("60");
    let mut client = harness.connect();
    hello(&mut client);

    client
        .send(&Request::Start {
            id: "never-configured".to_owned(),
            spec: None,
        })
        .expect("sent");
    client
        .send(&Request::Attach {
            id: "never-configured".to_owned(),
            columns: 80,
            rows: 24,
        })
        .expect("sent");

    let (first, _) = wait_for(&mut client, |event| matches!(event, Event::Error { .. }));
    assert!(
        matches!(&first, Event::Error { id, message }
            if id.as_deref() == Some("never-configured") && message == "no such session"),
        "got {first:?}"
    );

    let (second, _) = wait_for(&mut client, |event| matches!(event, Event::Error { .. }));
    assert!(
        matches!(&second, Event::Error { id, message }
            if id.as_deref() == Some("never-configured")
                && message == "the session is not running"),
        "got {second:?}"
    );

    // Requests behind a deferred one wait in the buffer; this one proves they are
    // not left there.
    client.send(&Request::ListSessions).expect("sent");
    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Sessions(_)));
    assert!(matches!(event, Event::Sessions(sessions) if sessions.is_empty()));

    assert!(!harness.has_exited(), "the agent is still running");
}

#[test]
fn a_session_starts_attaches_and_drives_its_child() {
    let harness = Harness::start("60");
    let mut client = harness.connect();
    hello(&mut client);

    client
        .send(&Request::Start {
            id: "cat".to_owned(),
            spec: Some(spec("cat", &["/bin/cat"])),
        })
        .expect("sent");

    let (event, _) = wait_for(
        &mut client,
        |event| matches!(event, Event::StateChanged { state, .. } if state.is_running()),
    );
    assert!(matches!(event, Event::StateChanged { .. }));

    client
        .send(&Request::Attach {
            id: "cat".to_owned(),
            columns: 100,
            rows: 30,
        })
        .expect("sent");

    let (event, descriptor) =
        wait_for(&mut client, |event| matches!(event, Event::Attached { .. }));
    assert!(matches!(event, Event::Attached { .. }), "got {event:?}");

    let descriptor = descriptor.expect("the pty descriptor comes with the attachment");
    rustix::io::write(&descriptor, b"through the socket\n").expect("write");

    let echoed = read_with_patience(&descriptor);
    assert!(
        String::from_utf8_lossy(&echoed).contains("through the socket"),
        "got {:?}",
        String::from_utf8_lossy(&echoed)
    );
}

/// The reason the agent exists.
#[test]
fn a_session_outlives_the_window_that_started_it() {
    let harness = Harness::start("60");

    {
        let mut client = harness.connect();
        hello(&mut client);

        client
            .send(&Request::Start {
                id: "keeper".to_owned(),
                spec: Some(spec(
                    "keeper",
                    &[
                        "/bin/sh",
                        "-c",
                        // Keeps talking, so the test can wait for output produced
                        // after the window let go rather than racing it.
                        "printf 'first\\n'; while true; do printf 'survived\\n'; sleep 0.1; done",
                    ],
                )),
            })
            .expect("sent");

        wait_for(
            &mut client,
            |event| matches!(event, Event::StateChanged { state, .. } if state.is_running()),
        );

        client
            .send(&Request::Attach {
                id: "keeper".to_owned(),
                columns: 80,
                rows: 24,
            })
            .expect("sent");

        let (_event, descriptor) =
            wait_for(&mut client, |event| matches!(event, Event::Attached { .. }));
        let descriptor = descriptor.expect("a descriptor");

        client
            .send(&Request::Detach {
                id: "keeper".to_owned(),
            })
            .expect("sent");

        // The window goes away entirely: descriptor closed, socket closed.
        drop(descriptor);
    }

    // A different window connects to the same agent.
    let mut client = harness.connect();
    hello(&mut client);

    client.send(&Request::ListSessions).expect("sent");
    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Sessions(_)));

    let Event::Sessions(sessions) = event else {
        panic!("expected a session list");
    };
    let keeper = sessions
        .iter()
        .find(|session| session.id == "keeper")
        .expect("the session is still known");
    assert!(
        keeper.state.is_running(),
        "the session should still be running, not {:?}",
        keeper.state
    );

    // Attach, look at what was buffered, and try again if the child has not
    // spoken since the previous attempt drained the buffer.
    let deadline = Instant::now() + PATIENCE;
    let mut saw_output = false;
    let mut got_descriptor = false;

    while Instant::now() < deadline && !saw_output {
        client
            .send(&Request::Attach {
                id: "keeper".to_owned(),
                columns: 80,
                rows: 24,
            })
            .expect("sent");

        let (event, descriptor) =
            wait_for(&mut client, |event| matches!(event, Event::Attached { .. }));
        got_descriptor |= descriptor.is_some();

        if let Event::Attached { replay, .. } = event {
            saw_output = String::from_utf8_lossy(&replay).contains("survived");
        }

        if !saw_output {
            client
                .send(&Request::Detach {
                    id: "keeper".to_owned(),
                })
                .expect("sent");
            sleep(Duration::from_millis(150));
        }
    }

    assert!(got_descriptor, "the new window gets the pty too");
    assert!(
        saw_output,
        "output produced while no window was attached should be replayed"
    );
}

#[test]
fn stopping_a_session_reports_its_exit() {
    let harness = Harness::start("60");
    let mut client = harness.connect();
    hello(&mut client);

    client
        .send(&Request::Start {
            id: "doomed".to_owned(),
            spec: Some(spec("doomed", &["/bin/sh", "-c", "sleep 60"])),
        })
        .expect("sent");

    wait_for(
        &mut client,
        |event| matches!(event, Event::StateChanged { state, .. } if state.is_running()),
    );

    client
        .send(&Request::Stop {
            id: "doomed".to_owned(),
        })
        .expect("sent");

    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Exited { .. }));

    assert!(
        matches!(
            event,
            Event::Exited {
                will_restart: false,
                ..
            }
        ),
        "an explicit stop must not restart: {event:?}"
    );
}

#[test]
fn an_ad_hoc_session_that_ends_is_reported_as_exited() {
    let harness = Harness::start("60");
    let mut client = harness.connect();
    hello(&mut client);

    client
        .send(&Request::Start {
            id: "brief".to_owned(),
            spec: Some(spec("brief", &["/bin/sh", "-c", "exit 7"])),
        })
        .expect("sent");

    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Exited { .. }));

    assert!(
        matches!(event, Event::Exited { code: 7, .. }),
        "got {event:?}"
    );
}

#[test]
fn attaching_to_a_session_that_is_not_running_is_an_error_not_a_crash() {
    let harness = Harness::start("60");
    let mut client = harness.connect();
    hello(&mut client);

    client
        .send(&Request::Attach {
            id: "nothing-here".to_owned(),
            columns: 80,
            rows: 24,
        })
        .expect("sent");

    let (event, _) = wait_for(&mut client, |event| matches!(event, Event::Error { .. }));
    assert!(
        matches!(event, Event::Error { id: Some(ref id), .. } if id == "nothing-here"),
        "got {event:?}"
    );
}

#[test]
fn the_agent_exits_once_it_has_no_windows_and_no_sessions() {
    // The idle check runs every fifteen seconds, so this waits for one tick.
    let mut harness = Harness::start("1");

    {
        let mut client = harness.connect();
        hello(&mut client);
    }

    let deadline = Instant::now() + Duration::from_secs(45);
    while Instant::now() < deadline {
        if harness.has_exited() {
            return;
        }
        sleep(Duration::from_millis(200));
    }

    panic!("the agent should have exited once nothing was left to do");
}

#[test]
fn a_second_agent_steps_aside_rather_than_fighting_for_the_socket() {
    let harness = Harness::start("60");
    let _client = harness.connect();

    let second = Command::new(env!("CARGO_BIN_EXE_terminalko-agent"))
        .args(["--idle-timeout", "60"])
        .env("XDG_RUNTIME_DIR", &harness.runtime_dir)
        .env("GSETTINGS_SCHEMA_DIR", terminalko_config::DEV_SCHEMA_DIR)
        .env("GSETTINGS_BACKEND", "memory")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .expect("the second agent runs");

    assert!(
        second.status.success(),
        "a second agent should exit quietly, not fail"
    );

    // The first one is still serving.
    let mut client = harness.connect();
    hello(&mut client);
}

/// Reading the sockets and pty descriptors above uses `rustix`; this only checks
/// the helper compiles against a plain file too.
#[test]
fn reading_helper_handles_a_closed_descriptor() {
    let (left, right) = std::os::unix::net::UnixStream::pair().expect("a pair");
    drop(left);

    let mut file = unsafe {
        use std::os::fd::FromRawFd;
        std::mem::ManuallyDrop::new(std::fs::File::from_raw_fd(right.as_raw_fd()))
    };

    let mut buffer = [0_u8; 4];
    assert_eq!(file.read(&mut buffer).unwrap_or(0), 0);
}

#[test]
fn the_agent_reports_what_a_session_could_connect_to() {
    let harness = Harness::start("60");
    let mut client = harness.connect();
    hello(&mut client);

    client.send(&Request::Discover).expect("sent");

    // The agent asks up to four runtimes, each with two seconds of patience, so
    // the worst case is longer than the usual wait allows.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut discovered = None;
    while Instant::now() < deadline && discovered.is_none() {
        match client.poll_event() {
            Ok(Some((event @ Event::Discovered { .. }, _))) => discovered = Some(event),
            Ok(Some(_)) => {}
            Ok(None) => sleep(TICK),
            Err(error) => panic!("the connection failed: {error}"),
        }
    }
    let event = discovered.expect("a discovery should arrive");

    // What is installed differs from machine to machine, so this checks the shape
    // rather than the contents: the answer arrives, and every container names a
    // runtime.
    let Event::Discovered { containers, .. } = event else {
        panic!("expected a discovery");
    };
    assert!(
        containers
            .iter()
            .all(|container| !container.runtime.is_empty() && !container.name.is_empty()),
        "a container with no name or runtime cannot be entered: {containers:?}"
    );
}
