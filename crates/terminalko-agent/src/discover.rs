//! Finding what a session could connect to: ssh hosts and containers.
//!
//! The agent asks the tools themselves rather than talking to their sockets, so
//! rootless podman, remote docker contexts and everything else those tools
//! already handle keep working. Parsing is separated from running so it can be
//! tested without any of them installed.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use terminalko_config::ContainerRuntime;

/// How long any one runtime gets to answer.
///
/// The agent asks these tools from its main loop, so a daemon that has wedged —
/// docker with no daemon running, a runtime waiting on a network mount — must not
/// take the agent's responsiveness with it. On a healthy machine each answers in
/// well under a tenth of this.
const PATIENCE: Duration = Duration::from_secs(2);

/// A container a session could enter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub runtime: ContainerRuntime,
    pub name: String,
    pub image: String,
    pub running: bool,
}

/// Hosts named in the user's ssh configuration.
///
/// Patterns are skipped: `Host *` is a set of defaults, not somewhere to
/// connect. `Include` is not followed, so hosts in included files are absent —
/// they can still be typed by hand.
#[must_use]
pub fn ssh_hosts() -> Vec<String> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };

    let path = PathBuf::from(home).join(".ssh/config");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };

    parse_ssh_config(&text)
}

/// Reads `Host` lines, keeping only names that identify one host.
#[must_use]
pub fn parse_ssh_config(text: &str) -> Vec<String> {
    let mut hosts = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else {
            continue;
        };
        if !keyword.eq_ignore_ascii_case("host") {
            continue;
        }

        for name in words {
            let is_pattern = name.contains('*') || name.contains('?') || name.starts_with('!');
            if !is_pattern && !hosts.contains(&name.to_owned()) {
                hosts.push(name.to_owned());
            }
        }
    }

    hosts
}

/// Every container the installed runtimes know about.
#[must_use]
pub fn containers() -> Vec<Container> {
    let mut found = Vec::new();

    for runtime in [
        ContainerRuntime::Podman,
        ContainerRuntime::Docker,
        ContainerRuntime::Toolbox,
        ContainerRuntime::Distrobox,
    ] {
        found.extend(containers_for(runtime));
    }

    found
}

/// Containers known to one runtime. An absent or failing runtime yields none:
/// not having podman installed is not an error.
#[must_use]
pub fn containers_for(runtime: ContainerRuntime) -> Vec<Container> {
    if !crate::launch::program_exists(runtime.program()) {
        return Vec::new();
    }

    let arguments: &[&str] = match runtime {
        ContainerRuntime::Podman => &["ps", "--all", "--format", "json"],
        ContainerRuntime::Docker => &["ps", "--all", "--format", "{{json .}}"],
        ContainerRuntime::Toolbox => &["list", "--containers"],
        ContainerRuntime::Distrobox => &["list", "--no-color"],
    };

    let Some(text) = run_briefly(runtime.program(), arguments) else {
        return Vec::new();
    };

    match runtime {
        ContainerRuntime::Podman => parse_podman(&text),
        ContainerRuntime::Docker => parse_docker(&text),
        ContainerRuntime::Toolbox => parse_toolbox(&text),
        ContainerRuntime::Distrobox => parse_distrobox(&text),
    }
}

/// Runs a command, giving up on it after [`PATIENCE`].
///
/// Output is drained **while** waiting, not after the child exits. Waiting first
/// looks simpler and is wrong: a pipe holds only a page or two, so a command with
/// more to say than that blocks writing and never exits — `podman ps --format
/// json` produces around 13 KiB on a machine with a few containers and does
/// exactly this.
///
/// Returns `None` if the command could not be started, failed, or had to be
/// killed — none of which is worth reporting: a runtime that is not working is
/// simply one with no containers to offer.
fn run_briefly(program: &str, arguments: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let stdout = child.stdout.take()?;

    // Non-blocking, so draining never waits: the deadline has to stay honest.
    let flags = rustix::fs::fcntl_getfl(&stdout).ok()?;
    rustix::fs::fcntl_setfl(&stdout, flags | rustix::fs::OFlags::NONBLOCK).ok()?;

    let deadline = Instant::now() + PATIENCE;
    let mut collected = Vec::new();
    let mut buffer = [0_u8; 8192];
    let mut drained = false;
    let mut status = None;

    loop {
        while !drained {
            match rustix::io::read(&stdout, &mut buffer) {
                Ok(0) => drained = true,
                Ok(count) => collected.extend_from_slice(&buffer[..count]),
                Err(rustix::io::Errno::AGAIN) => break,
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => drained = true,
            }
        }

        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }

        // Both conditions matter: a child that has exited may still have output
        // sitting in the pipe.
        if status.is_some() && drained {
            break;
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    if !status?.success() {
        return None;
    }

    Some(String::from_utf8_lossy(&collected).into_owned())
}

/// `podman ps --format json` gives one array; a container may have several names.
#[must_use]
pub fn parse_podman(text: &str) -> Vec<Container> {
    let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(text) else {
        return Vec::new();
    };

    entries
        .iter()
        .filter_map(|entry| {
            let name = entry
                .get("Names")
                .and_then(|names| names.get(0))
                .and_then(serde_json::Value::as_str)?;

            Some(Container {
                runtime: ContainerRuntime::Podman,
                name: name.to_owned(),
                image: entry
                    .get("Image")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                running: entry
                    .get("State")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|state| state.eq_ignore_ascii_case("running")),
            })
        })
        .collect()
}

/// `docker ps --format '{{json .}}'` gives one object per line.
#[must_use]
pub fn parse_docker(text: &str) -> Vec<Container> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let entry = serde_json::from_str::<serde_json::Value>(line).ok()?;

            // Docker joins several names with commas; the first is enough.
            let names = entry.get("Names").and_then(serde_json::Value::as_str)?;
            let name = names.split(',').next()?.trim();
            if name.is_empty() {
                return None;
            }

            let state = entry
                .get("State")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let status = entry
                .get("Status")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();

            Some(Container {
                runtime: ContainerRuntime::Docker,
                name: name.to_owned(),
                image: entry
                    .get("Image")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                running: state.eq_ignore_ascii_case("running") || status.starts_with("Up"),
            })
        })
        .collect()
}

/// `toolbox list --containers` prints a table. Columns are separated by runs of
/// spaces, and names cannot contain spaces, so this is safe to split.
#[must_use]
pub fn parse_toolbox(text: &str) -> Vec<Container> {
    parse_table(text, ContainerRuntime::Toolbox, |columns| {
        Some(Container {
            runtime: ContainerRuntime::Toolbox,
            name: columns.get(1)?.to_string(),
            image: columns.last().unwrap_or(&"").to_string(),
            running: columns
                .iter()
                .any(|column| column.eq_ignore_ascii_case("running")),
        })
    })
}

/// `distrobox list` separates columns with `|`.
#[must_use]
pub fn parse_distrobox(text: &str) -> Vec<Container> {
    text.lines()
        .filter(|line| line.contains('|'))
        .filter_map(|line| {
            let columns: Vec<&str> = line.split('|').map(str::trim).collect();
            let name = columns.get(1)?;

            if name.is_empty() || name.eq_ignore_ascii_case("name") {
                return None;
            }

            let status = columns.get(2).unwrap_or(&"");

            Some(Container {
                runtime: ContainerRuntime::Distrobox,
                name: (*name).to_owned(),
                image: columns.get(3).unwrap_or(&"").to_string(),
                running: status.starts_with("Up") || status.eq_ignore_ascii_case("running"),
            })
        })
        .collect()
}

/// Shared shape for the space-separated tables.
fn parse_table(
    text: &str,
    _runtime: ContainerRuntime,
    build: impl Fn(&[&str]) -> Option<Container>,
) -> Vec<Container> {
    text.lines()
        .skip(1) // the header
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let columns: Vec<&str> = line
                .split("  ")
                .map(str::trim)
                .filter(|column| !column.is_empty())
                .collect();
            if columns.len() < 2 {
                return None;
            }
            build(&columns)
        })
        .collect()
}

/// Whether a named container should be treated as running, given what a runtime
/// reported.
///
/// Two deliberate fallbacks: a runtime that reported nothing at all cannot be
/// asked, and a name it does not know may still exist (a runtime it is not the
/// runtime for, say). Both count as running, so the session is attempted and the
/// runtime's own error is what the user sees — offering to start something that
/// may not exist would be worse.
#[must_use]
pub fn treat_as_running(containers: &[Container], name: &str) -> bool {
    if containers.is_empty() {
        return true;
    }

    containers
        .iter()
        .find(|container| container.name == name)
        .is_none_or(|container| container.running)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_hosts_are_read_and_patterns_left_out() {
        let config = "\
# a comment
Host *
  ForwardAgent no

Host git.example
  HostName git.example.com

host lowercase.example
Host one.example two.example
Host !not.example
Host wild*.example
";

        let hosts = parse_ssh_config(config);

        assert_eq!(
            hosts,
            [
                "git.example",
                "lowercase.example",
                "one.example",
                "two.example"
            ],
            "patterns and negations are not places to connect"
        );
    }

    #[test]
    fn an_empty_ssh_config_yields_nothing() {
        assert!(parse_ssh_config("").is_empty());
        assert!(parse_ssh_config("# only comments\n\n").is_empty());
    }

    #[test]
    fn a_host_is_only_listed_once() {
        let hosts = parse_ssh_config("Host a.example\nHost a.example\n");
        assert_eq!(hosts, ["a.example"]);
    }

    #[test]
    fn podman_output_is_understood() {
        let json = r#"[
            {"Id":"1","Names":["api","api-alias"],"Image":"alpine:3","State":"running"},
            {"Id":"2","Names":["db"],"Image":"postgres:17","State":"exited"}
        ]"#;

        let containers = parse_podman(json);

        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "api", "the first name is enough");
        assert_eq!(containers[0].image, "alpine:3");
        assert!(containers[0].running);
        assert_eq!(containers[1].name, "db");
        assert!(!containers[1].running);
        assert!(
            containers
                .iter()
                .all(|c| c.runtime == ContainerRuntime::Podman)
        );
    }

    #[test]
    fn podman_nonsense_is_ignored_rather_than_fatal() {
        assert!(parse_podman("not json at all").is_empty());
        assert!(parse_podman("[]").is_empty());
        assert!(
            parse_podman(r#"[{"Id":"1"}]"#).is_empty(),
            "an entry with no name cannot be entered"
        );
    }

    #[test]
    fn docker_output_is_understood_line_by_line() {
        let lines = concat!(
            r#"{"ID":"1","Names":"api,api2","Image":"alpine","State":"running","Status":"Up 2 minutes"}"#,
            "\n",
            r#"{"ID":"2","Names":"db","Image":"postgres","State":"exited","Status":"Exited (0) 1 hour ago"}"#,
            "\n"
        );

        let containers = parse_docker(lines);

        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "api");
        assert!(containers[0].running);
        assert_eq!(containers[1].name, "db");
        assert!(!containers[1].running);
    }

    #[test]
    fn docker_reports_running_by_status_when_state_is_missing() {
        let line = r#"{"Names":"api","Image":"alpine","Status":"Up 3 days"}"#;
        assert!(parse_docker(line)[0].running);
    }

    #[test]
    fn toolbox_output_is_understood() {
        let table = "\
CONTAINER ID  CONTAINER NAME       CREATED       STATUS       IMAGE NAME
abc123def456  fedora-toolbox-44    2 days ago    running      registry.fedoraproject.org/fedora-toolbox:44
def456abc123  fedora-toolbox-43    3 weeks ago   exited       registry.fedoraproject.org/fedora-toolbox:43
";

        let containers = parse_toolbox(table);

        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "fedora-toolbox-44");
        assert!(containers[0].running);
        assert!(!containers[1].running);
        assert!(containers[0].image.contains("fedora-toolbox:44"));
    }

    #[test]
    fn distrobox_output_is_understood() {
        let table = "\
ID           | NAME                 | STATUS             | IMAGE
abc123       | ubuntu-24            | Up 2 hours         | docker.io/library/ubuntu:24.04
def456       | arch                 | Exited (0)         | docker.io/library/archlinux:latest
";

        let containers = parse_distrobox(table);

        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "ubuntu-24");
        assert!(containers[0].running);
        assert_eq!(containers[1].name, "arch");
        assert!(!containers[1].running);
    }

    #[test]
    fn tables_with_nothing_in_them_yield_nothing() {
        assert!(parse_toolbox("CONTAINER ID  CONTAINER NAME\n").is_empty());
        assert!(parse_distrobox("ID | NAME | STATUS | IMAGE\n").is_empty());
        assert!(parse_distrobox("").is_empty());
    }

    /// The bug this guards against: waiting for a command to exit before reading
    /// it deadlocks as soon as it writes more than a pipe holds.
    #[test]
    fn a_command_that_says_more_than_a_pipe_holds_is_read_in_full() {
        // Around 200 KiB, far past any pipe buffer.
        let text = run_briefly(
            "sh",
            &["-c", "i=0; while [ $i -lt 5000 ]; do echo 0123456789012345678901234567890123456789; i=$((i+1)); done"],
        )
        .expect("a chatty command still finishes");

        assert_eq!(text.lines().count(), 5000, "every line should arrive");
        assert!(text.len() > 200_000, "got {} bytes", text.len());
    }

    #[test]
    fn a_command_that_never_finishes_is_given_up_on() {
        let start = Instant::now();
        let outcome = run_briefly("sleep", &["30"]);

        assert!(outcome.is_none(), "a hung runtime offers nothing");
        assert!(
            start.elapsed() < PATIENCE * 3,
            "it must not wait for the command: took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_command_that_fails_yields_nothing() {
        assert!(run_briefly("false", &[]).is_none());
    }

    #[test]
    fn a_commands_output_comes_back() {
        let text = run_briefly("printf", &["hello"]).expect("printf works");
        assert_eq!(text, "hello");
    }

    #[test]
    fn a_stopped_container_is_recognised() {
        let containers = vec![
            Container {
                runtime: ContainerRuntime::Podman,
                name: "up".to_owned(),
                image: String::new(),
                running: true,
            },
            Container {
                runtime: ContainerRuntime::Podman,
                name: "down".to_owned(),
                image: String::new(),
                running: false,
            },
        ];

        assert!(treat_as_running(&containers, "up"));
        assert!(!treat_as_running(&containers, "down"));
    }

    #[test]
    fn an_unknown_container_is_left_to_the_runtime() {
        let containers = vec![Container {
            runtime: ContainerRuntime::Podman,
            name: "up".to_owned(),
            image: String::new(),
            running: true,
        }];

        assert!(
            treat_as_running(&containers, "never-heard-of-it"),
            "a name the runtime does not know is not the same as a stopped one"
        );
        assert!(
            treat_as_running(&[], "anything"),
            "a runtime that said nothing cannot be asked"
        );
    }

    #[test]
    fn a_runtime_that_is_not_installed_yields_nothing() {
        // Nothing here is called this, so the lookup fails before any command
        // runs.
        assert!(!crate::launch::program_exists("definitely-not-a-runtime"));
    }
}
