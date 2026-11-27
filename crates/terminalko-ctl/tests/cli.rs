//! `terminalkoctl` against a real agent.
//!
//! Everything here runs without a display, so it belongs in CI: the command
//! line, the agent and the configuration meet, and nothing else does.

// A panicking assertion is how a test reports failure.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(50);

struct Harness {
    agent: Child,
    home: PathBuf,
    runtime: PathBuf,
}

impl Harness {
    /// Sets the environment this whole test process will use, then starts an
    /// agent in it.
    ///
    /// The keyfile backend is deliberate: the command line and the agent are
    /// separate processes and must see the same configuration, which the memory
    /// backend cannot give them.
    fn start() -> Self {
        let home = std::env::temp_dir().join(format!("terminalkoctl-test-{}", std::process::id()));
        let runtime = home.join("runtime");
        std::fs::create_dir_all(&runtime).expect("a runtime directory");

        // SAFETY: set before any GSettings use, and this test is the only thing
        // running in the process.
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", &home);
            std::env::set_var("GSETTINGS_BACKEND", "keyfile");
            std::env::set_var("GSETTINGS_SCHEMA_DIR", terminalko_config::DEV_SCHEMA_DIR);
            std::env::set_var("TK_RUNTIME_DIR", &runtime);
        }

        let agent = Command::new(agent_program())
            .args(["--idle-timeout", "60"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the agent starts");

        let socket = runtime.join("agent.sock");
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline && !socket.exists() {
            sleep(TICK);
        }
        assert!(socket.exists(), "the agent never started listening");

        Self {
            agent,
            home,
            runtime,
        }
    }

    fn control(&self, arguments: &[&str]) -> (bool, String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_terminalkoctl"))
            .args(arguments)
            .output()
            .expect("terminalkoctl runs");

        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    }

    /// Waits for `list` to show a session in the given state.
    fn wait_for_state(&self, name: &str, state: &str) -> bool {
        let deadline = Instant::now() + PATIENCE;

        while Instant::now() < deadline {
            let (_, stdout, _) = self.control(&["list"]);
            // The name is the last column, so matching the end of the line
            // distinguishes "api" from "api docs".
            if stdout
                .lines()
                .any(|line| line.starts_with(state) && line.trim_end().ends_with(name))
            {
                return true;
            }
            sleep(TICK);
        }

        false
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.agent.kill();
        let _ = self.agent.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// The agent binary. `CARGO_BIN_EXE_*` only covers this crate's own binaries, so
/// it is found by walking up from the test executable to the directory that
/// holds the workspace binaries. That is `target/<profile>` whether the test
/// executable sits in `deps/` or in a per-package build directory.
fn agent_program() -> PathBuf {
    let test = std::env::current_exe().expect("the test executable has a path");

    test.ancestors()
        .map(|dir| dir.join("terminalko-agent"))
        .find(|program| program.is_file())
        .unwrap_or_else(|| {
            panic!(
                "terminalko-agent is not in any parent directory of {}; run `cargo build --workspace` first",
                test.display()
            )
        })
}

fn socket_exists(runtime: &Path) -> bool {
    runtime.join("agent.sock").exists()
}

/// One test, because the environment it needs is process-wide.
#[test]
fn the_command_line_can_see_and_steer_sessions() {
    let harness = Harness::start();
    assert!(socket_exists(&harness.runtime));

    let store = terminalko_config::Store::new();
    store.clear();

    let folder = store.create_folder("Work");
    let session = store.create_session(Some(folder.id()), "api");
    session.set_command(&["/bin/sleep", "60"]);
    let other = store.create_session(None, "api docs");
    other.set_command(&["/bin/sleep", "60"]);

    // -- list ---------------------------------------------------------------

    let (ok, stdout, _) = harness.control(&["list"]);
    assert!(ok, "list should succeed");
    assert!(
        stdout.contains("api"),
        "the session should be listed: {stdout}"
    );
    assert!(
        stdout.lines().any(|line| line.contains("Work")),
        "its folder should be shown: {stdout}"
    );
    assert!(
        stdout.lines().any(|line| line.starts_with("stopped")),
        "a session nobody started is stopped: {stdout}"
    );

    // -- a prefix that could mean two things ----------------------------------

    let (ok, _, stderr) = harness.control(&["start", "ap"]);
    assert!(
        !ok,
        "an ambiguous prefix must not start something at random"
    );
    assert!(
        stderr.contains("be more specific"),
        "the ambiguity should be explained: {stderr}"
    );

    // -- start, by a name that is exact even though it prefixes another -------

    let (ok, _, stderr) = harness.control(&["start", "api"]);
    assert!(ok, "an exact name wins over being a prefix: {stderr}");
    assert!(
        harness.wait_for_state("api", "running"),
        "the session should come up"
    );

    // -- signal ---------------------------------------------------------------

    let (ok, _, stderr) = harness.control(&["signal", "api", "0"]);
    assert!(ok, "signal 0 asks nothing of the process: {stderr}");

    // -- stop -----------------------------------------------------------------

    let (ok, _, stderr) = harness.control(&["stop", "api"]);
    assert!(ok, "stopping should succeed: {stderr}");
    assert!(
        !harness.wait_for_state("api", "running"),
        "the session should not still be running"
    );

    // -- unknown names --------------------------------------------------------

    let (ok, _, stderr) = harness.control(&["start", "database"]);
    assert!(!ok);
    assert!(stderr.contains("no session matches"), "{stderr}");

    // -- what it is running ---------------------------------------------------

    let watcher = store.create_session(None, "watcher");
    watcher.set_command(&["/bin/sh", "-c", "exec sleep 987"]);

    let (ok, _, stderr) = harness.control(&["start", "watcher"]);
    assert!(ok, "the watcher should start: {stderr}");

    // The agent looks the foreground job up from the pty, so this is `sleep`
    // rather than the shell that was asked for.
    let deadline = Instant::now() + PATIENCE;
    let mut saw_program = false;
    while Instant::now() < deadline && !saw_program {
        let (_, stdout, _) = harness.control(&["list"]);
        saw_program = stdout
            .lines()
            .any(|line| line.trim_end().ends_with("watcher") && line.contains("sleep"));
        if !saw_program {
            sleep(TICK);
        }
    }
    assert!(saw_program, "list should say what the session is running");

    let (ok, _, _) = harness.control(&["stop", "watcher"]);
    assert!(ok);

    // -- a session that cannot possibly start ---------------------------------

    let broken = store.create_session(None, "broken ssh");
    broken.set_kind(terminalko_config::SessionKind::Ssh);

    let (ok, _, stderr) = harness.control(&["start", "broken ssh"]);
    assert!(
        !ok,
        "a session with nowhere to connect must not report success"
    );
    assert!(
        stderr.contains("needs a host"),
        "the reason should reach the user: {stderr}"
    );

    // -- a session whose program is missing ------------------------------------

    let container = store.create_session(None, "no runtime");
    container.set_kind(terminalko_config::SessionKind::Container);
    container.set_container_runtime(terminalko_config::ContainerRuntime::Docker);
    container.set_container_name("whatever");

    let (ok, _, stderr) = harness.control(&["start", "no runtime"]);
    if !ok {
        // On a machine without docker this is the expected message; with docker
        // installed the session may start or fail for its own reasons, and either
        // is fine here.
        assert!(
            stderr.contains("not installed")
                || stderr.contains("exited")
                || stderr.contains("Cannot connect")
                || !stderr.is_empty(),
            "there should be a reason: {stderr}"
        );
    }

    // -- usage ----------------------------------------------------------------

    let (ok, stdout, _) = harness.control(&["--help"]);
    assert!(ok);
    assert!(stdout.contains("usage: terminalkoctl"));

    let (ok, _, stderr) = harness.control(&["frobnicate"]);
    assert!(!ok, "an unknown command should fail");
    assert!(stderr.contains("unknown command"), "{stderr}");

    store.clear();
}
