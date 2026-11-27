//! A session's life: output buffered while detached, a window taking over the
//! pty, and — the point of the whole design — the child surviving that window
//! going away.

// A panicking assertion is how a test reports failure, so the crate-wide ban on
// unwrap and expect does not apply here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::fd::{AsFd, OwnedFd};
use std::thread::sleep;
use std::time::{Duration, Instant};

use terminalko_agent::session::{Session, Spec};
use terminalko_proto::State;

const PATIENCE: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_millis(20);

fn spec(command: &[&str]) -> Spec {
    Spec {
        id: "test".to_owned(),
        command: command.iter().map(|part| (*part).to_owned()).collect(),
        persistent: true,
        ..Spec::default()
    }
}

/// Pumps until the session has buffered something, or gives up.
fn wait_for_output(session: &mut Session) -> bool {
    wait_for(session, |session| session.buffered() > 0)
}

/// Pumps until the buffered output contains `needle`, or gives up.
fn wait_for_text(session: &mut Session, needle: &str) -> bool {
    wait_for(session, |session| {
        String::from_utf8_lossy(&session.buffered_contents()).contains(needle)
    })
}

fn wait_for(session: &mut Session, ready: impl Fn(&Session) -> bool) -> bool {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        session.pump().expect("pumping a live pty");
        if ready(session) {
            return true;
        }
        sleep(TICK);
    }
    false
}

/// Reads from a descriptor, retrying while the child has not written yet.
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

fn reap(session: &mut Session) -> Option<i32> {
    use rustix::process::{Pid, WaitOptions, waitpid};

    let deadline = Instant::now() + PATIENCE;
    let pid = Pid::from_raw(session.pid()).expect("a real pid");

    while Instant::now() < deadline {
        match waitpid(Some(pid), WaitOptions::NOHANG) {
            Ok(Some(status)) => {
                let code = status.1.exit_status().map_or(-1, i32::from);
                session.mark_exited(code);
                return Some(code);
            }
            Ok(None) => sleep(TICK),
            Err(_) => break,
        }
    }

    None
}

#[test]
fn output_produced_while_detached_is_replayed_on_attach() {
    let mut session = Session::start(
        &spec(&["/bin/sh", "-c", "printf 'hello detached\\n'; sleep 30"]),
        80,
        24,
    )
    .expect("the session starts");

    assert!(
        wait_for_output(&mut session),
        "the child should have written"
    );
    assert!(!session.is_attached());

    let (_descriptor, replay) = session.attach(80, 24).expect("a window attaches");

    assert!(
        String::from_utf8_lossy(&replay).contains("hello detached"),
        "replay was {:?}",
        String::from_utf8_lossy(&replay)
    );
    assert!(session.is_attached());
    assert_eq!(
        session.buffered(),
        0,
        "replayed output is handed over, not kept"
    );

    // While a window holds the pty the agent must not read it, or the two would
    // divide the output between them.
    assert_eq!(session.pump().expect("pump is a no-op"), 0);

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

#[test]
fn the_attached_descriptor_drives_the_child() {
    let mut session = Session::start(&spec(&["/bin/cat"]), 80, 24).expect("the session starts");

    let (descriptor, _replay) = session.attach(80, 24).expect("a window attaches");

    rustix::io::write(&descriptor, b"ping\n").expect("write through the pty");
    let echoed = read_with_patience(&descriptor);

    assert!(
        String::from_utf8_lossy(&echoed).contains("ping"),
        "got {:?}",
        String::from_utf8_lossy(&echoed)
    );

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

/// The claim the whole agent exists for.
#[test]
fn the_child_survives_the_window_letting_go() {
    let mut session = Session::start(
        &spec(&[
            "/bin/sh",
            "-c",
            "printf 'before\\n'; sleep 0.2; printf 'after\\n'; sleep 30",
        ]),
        80,
        24,
    )
    .expect("the session starts");

    let (descriptor, _replay) = session.attach(80, 24).expect("a window attaches");

    // The window goes away: it drops its duplicate of the master. The agent's
    // own copy is what keeps the child from being hung up on.
    drop(descriptor);
    session.detach();

    assert!(!session.is_attached());

    // "after" is written a moment *after* the window let go, so seeing it proves
    // the child kept running rather than merely having run.
    assert!(
        wait_for_text(&mut session, "after"),
        "the child should still be writing after the window closed"
    );

    let (_descriptor, replay) = session.attach(80, 24).expect("a second window attaches");
    let text = String::from_utf8_lossy(&replay);

    assert!(text.contains("after"), "replay was {text:?}");
    assert!(
        matches!(session.state(), State::Running { .. }),
        "the session should still be running, not {:?}",
        session.state()
    );

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

#[test]
fn an_exit_code_is_recorded() {
    let mut session =
        Session::start(&spec(&["/bin/sh", "-c", "exit 3"]), 80, 24).expect("the session starts");

    assert_eq!(reap(&mut session), Some(3));
    assert_eq!(session.state(), &State::Exited { code: 3 });
    assert!(!session.is_attached());
}

#[test]
fn a_session_can_be_resized_and_reports_the_new_size() {
    let mut session = Session::start(&spec(&["/bin/cat"]), 80, 24).expect("the session starts");

    session.resize(132, 43).expect("resize is accepted");
    assert_eq!(
        terminalko_agent::pty::size(session.master().as_fd()).expect("size reads back"),
        (132, 43)
    );

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

#[test]
fn a_command_that_does_not_exist_fails_to_start() {
    let outcome = Session::start(&spec(&["/definitely/not/a/program"]), 80, 24);

    assert!(outcome.is_err(), "starting a missing program should fail");
}

#[test]
fn a_session_is_told_what_terminal_it_is_in() {
    let mut session = Session::start(
        &spec(&[
            "/bin/sh",
            "-c",
            "printf 'TERM=%s COLORTERM=%s\\n' \"$TERM\" \"$COLORTERM\"; sleep 5",
        ]),
        80,
        24,
    )
    .expect("the session starts");

    assert!(wait_for_text(&mut session, "TERM=xterm-256color"));
    assert!(
        String::from_utf8_lossy(&session.buffered_contents()).contains("COLORTERM=truecolor"),
        "true colour should be advertised"
    );

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

#[test]
fn a_sessions_own_environment_wins() {
    let mut session = Session::start(
        &Spec {
            id: "test".to_owned(),
            command: vec![
                "/bin/sh".to_owned(),
                "-c".to_owned(),
                "printf 'TERM=%s\\n' \"$TERM\"; sleep 5".to_owned(),
            ],
            env: vec![("TERM".to_owned(), "dumb".to_owned())],
            ..Spec::default()
        },
        80,
        24,
    )
    .expect("the session starts");

    assert!(wait_for_text(&mut session, "TERM=dumb"));

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

#[test]
fn a_session_does_not_inherit_the_agents_development_variables() {
    // SAFETY: single-threaded test process at this point; the variable is only
    // read by the spawn below.
    unsafe { std::env::set_var("GSETTINGS_SCHEMA_DIR", "/nonexistent-for-this-test") };

    let mut session = Session::start(
        &spec(&[
            "/bin/sh",
            "-c",
            "printf 'SCHEMA=[%s]\\n' \"$GSETTINGS_SCHEMA_DIR\"; sleep 5",
        ]),
        80,
        24,
    )
    .expect("the session starts");

    assert!(wait_for_text(&mut session, "SCHEMA=[]"));

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

#[test]
fn a_session_reports_what_it_is_running() {
    let mut session = Session::start(&spec(&["/bin/sh", "-c", "exec sleep 987"]), 80, 24)
        .expect("the session starts");

    // Give the shell a moment to exec.
    let deadline = Instant::now() + PATIENCE;
    let mut job = None;
    while Instant::now() < deadline && job.is_none() {
        job = session.foreground().filter(|job| job.name == "sleep");
        if job.is_none() {
            sleep(TICK);
        }
    }

    let job = job.unwrap_or_else(|| {
        panic!(
            "the foreground job should be sleep; tcgetpgrp said {:?}, /proc said {:?}",
            rustix::termios::tcgetpgrp(session.master()).map(|pid| pid.as_raw_nonzero().get()),
            session.foreground()
        )
    });

    assert_eq!(job.name, "sleep");
    assert!(job.command.contains("987"), "got {:?}", job.command);
    // The session runs as whoever runs the tests, and a packaged build runs
    // %check in a chroot that may well be root — so this checks the reader
    // agrees with reality rather than that reality is unprivileged.
    assert_eq!(job.is_root, rustix::process::geteuid().is_root());

    session
        .signal(rustix::process::Signal::TERM)
        .expect("signalled");
    reap(&mut session);
}

/// Does a resize reach a terminal nested inside another one?
///
/// This is the `run0` question: `run0` allocates a pty of its own and forwards
/// between it and ours, so a session using it has two pseudo-terminals in a row.
/// `systemd-run --user --pty` uses the same forwarding and needs no polkit
/// prompt, so it answers the question mechanically.
///
/// Skipped when systemd-run is not available or the user manager cannot be
/// reached — the point is to record the answer where it can be checked, not to
/// require systemd for the test suite.
#[test]
fn a_resize_reaches_a_terminal_nested_in_another() {
    if !terminalko_agent::launch::program_exists("systemd-run") {
        eprintln!("skipped: systemd-run is not installed");
        return;
    }

    let mut session = Session::start(
        &spec(&[
            "systemd-run",
            "--user",
            "--pty",
            "--quiet",
            "--wait",
            "--",
            "/bin/sh",
            "-c",
            "while true; do stty size; sleep 0.5; done",
        ]),
        80,
        24,
    )
    .expect("the session starts");

    if !wait_for_text(&mut session, "24 80") {
        let buffered = String::from_utf8_lossy(&session.buffered_contents()).into_owned();
        session.signal(rustix::process::Signal::TERM).ok();
        reap(&mut session);

        eprintln!("skipped: systemd-run did not report a size; it said {buffered:?}");
        return;
    }

    session.resize(120, 40).expect("the outer pty resizes");

    let forwarded = wait_for_text(&mut session, "40 120");

    session.signal(rustix::process::Signal::TERM).ok();
    reap(&mut session);

    assert!(
        forwarded,
        "a resize should reach the inner terminal; systemd's pty forwarding is \
         what run0 relies on"
    );
}
