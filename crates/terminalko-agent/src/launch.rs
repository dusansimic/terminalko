//! How each kind of session is started.
//!
//! Everything downstream — pty ownership, the replay ring, restart policy,
//! attaching — is the same whatever a session connects to. The kind decides only
//! two things: what gets executed, and which environment it needs. Keeping that
//! decision here, as a pure function of the configuration, makes it testable
//! without podman, a container, an ssh server or a password prompt.

use terminalko_config::{ContainerRuntime, Escalation};

use crate::shell_quote::quote;

/// Terminals inside containers need to be told what they are, because the
/// runtime does not carry the agent's environment across.
pub const TERM: &str = "xterm-256color";

/// What a session connects to, with the details each kind needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    Local {
        login_shell: bool,
    },
    Ssh {
        host: String,
        port: u32,
        user: String,
        extra: Vec<String>,
    },
    Container {
        runtime: ContainerRuntime,
        name: String,
        /// Whether starting the session should bring the container up.
        autostart: bool,
    },
    Root {
        method: Escalation,
        user: String,
    },
}

impl Default for Launch {
    fn default() -> Self {
        Self::Local { login_shell: false }
    }
}

impl Launch {
    /// The program that must exist for this session to start.
    #[must_use]
    pub fn program(&self) -> Option<&str> {
        match self {
            Self::Local { .. } => None,
            Self::Ssh { .. } => Some("ssh"),
            Self::Container { runtime, .. } => Some(runtime.program()),
            Self::Root { method, .. } => Some(method.program()),
        }
    }
}

/// Everything needed to work out an argument list.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub launch: Launch,
    /// What the user asked to run, empty meaning an interactive shell.
    pub command: Vec<String>,
    pub cwd: Option<String>,
    /// The shell to fall back to.
    pub shell: String,
}

/// Builds the argument list to execute.
///
/// # Errors
///
/// If the configuration cannot describe a session — an ssh session with no host,
/// or a container session with no container.
pub fn argv(plan: &Plan) -> Result<Vec<String>, String> {
    match &plan.launch {
        Launch::Local { login_shell } => Ok(local(plan, *login_shell)),
        Launch::Ssh {
            host,
            port,
            user,
            extra,
        } => ssh(plan, host, *port, user, extra),
        Launch::Container { runtime, name, .. } => container(plan, *runtime, name),
        Launch::Root { method, user } => Ok(root(plan, *method, user)),
    }
}

fn local(plan: &Plan, login_shell: bool) -> Vec<String> {
    if !plan.command.is_empty() {
        return plan.command.clone();
    }

    let mut argv = vec![plan.shell.clone()];
    if login_shell {
        argv.push("-l".to_owned());
    }
    argv
}

fn ssh(
    plan: &Plan,
    host: &str,
    port: u32,
    user: &str,
    extra: &[String],
) -> Result<Vec<String>, String> {
    if host.is_empty() {
        return Err("an ssh session needs a host".to_owned());
    }

    // -t forces a remote terminal, without which remote programs behave as if
    // they were in a pipe.
    let mut argv = vec!["ssh".to_owned(), "-t".to_owned()];

    if port != 22 {
        argv.push("-p".to_owned());
        argv.push(port.to_string());
    }

    argv.extend(extra.iter().cloned());

    argv.push(if user.is_empty() {
        host.to_owned()
    } else {
        format!("{user}@{host}")
    });

    // A local working directory means nothing on the far side, so it becomes a
    // remote `cd`. Quoting matters: this string is interpreted by the remote
    // shell.
    match (&plan.cwd, plan.command.is_empty()) {
        (Some(cwd), true) => argv.push(format!(
            "cd {} && exec \"${{SHELL:-/bin/sh}}\" -l",
            quote(cwd)
        )),
        (Some(cwd), false) => argv.push(format!(
            "cd {} && exec {}",
            quote(cwd),
            plan.command
                .iter()
                .map(|part| quote(part))
                .collect::<Vec<String>>()
                .join(" ")
        )),
        (None, false) => argv.extend(plan.command.iter().cloned()),
        (None, true) => {}
    }

    Ok(argv)
}

fn container(plan: &Plan, runtime: ContainerRuntime, name: &str) -> Result<Vec<String>, String> {
    if name.is_empty() {
        return Err("a container session needs a container".to_owned());
    }

    let inner = if plan.command.is_empty() {
        vec![plan.shell.clone()]
    } else {
        plan.command.clone()
    };

    let mut argv = vec![runtime.program().to_owned()];

    match runtime {
        ContainerRuntime::Podman | ContainerRuntime::Docker => {
            argv.push("exec".to_owned());
            // Interactive with a terminal: the pty is ours, the runtime needs to
            // be told to use it.
            argv.push("--interactive".to_owned());
            argv.push("--tty".to_owned());

            if let Some(cwd) = &plan.cwd {
                argv.push("--workdir".to_owned());
                argv.push(cwd.clone());
            }

            argv.push("--env".to_owned());
            argv.push(format!("TERM={TERM}"));
            argv.push("--env".to_owned());
            argv.push("COLORTERM=truecolor".to_owned());

            argv.push(name.to_owned());
            argv.extend(inner);
        }
        ContainerRuntime::Toolbox => {
            argv.push("run".to_owned());
            argv.push("--container".to_owned());
            argv.push(name.to_owned());
            argv.extend(inner);
        }
        ContainerRuntime::Distrobox => {
            argv.push("enter".to_owned());
            argv.push(name.to_owned());
            argv.push("--".to_owned());
            argv.extend(inner);
        }
    }

    Ok(argv)
}

fn root(plan: &Plan, method: Escalation, user: &str) -> Vec<String> {
    let target = if user.is_empty() { "root" } else { user };
    let mut argv = vec![method.program().to_owned()];

    match method {
        Escalation::Sudo => {
            if target != "root" {
                argv.push("--user".to_owned());
                argv.push(target.to_owned());
            }

            if plan.command.is_empty() {
                // A login shell, so the target user's own environment applies.
                argv.push("--login".to_owned());
            } else {
                argv.push("--".to_owned());
                argv.extend(plan.command.iter().cloned());
            }
        }
        Escalation::Run0 => {
            if target != "root" {
                argv.push(format!("--user={target}"));
            }
            argv.extend(plan.command.iter().cloned());
        }
        Escalation::Pkexec => {
            if target != "root" {
                argv.push("--user".to_owned());
                argv.push(target.to_owned());
            }

            if plan.command.is_empty() {
                argv.push(plan.shell.clone());
            } else {
                argv.extend(plan.command.iter().cloned());
            }
        }
    }

    argv
}

/// Whether a working directory means anything to the process the agent starts.
///
/// For ssh it is a remote path, and for a container a path inside it: both are
/// handled in the argument list, and neither exists locally.
#[must_use]
pub fn uses_local_working_directory(launch: &Launch) -> bool {
    matches!(launch, Launch::Local { .. } | Launch::Root { .. })
}

/// The container a session enters, when it is a container session.
#[must_use]
pub fn container_of(launch: &Launch) -> Option<(ContainerRuntime, &str, bool)> {
    match launch {
        Launch::Container {
            runtime,
            name,
            autostart,
        } => Some((*runtime, name.as_str(), *autostart)),
        _ => None,
    }
}

/// The command that brings a stopped container up, if the runtime has one.
#[must_use]
pub fn start_container_command(launch: &Launch) -> Option<Vec<String>> {
    match launch {
        Launch::Container {
            runtime,
            name,
            autostart: true,
        } if !name.is_empty() => match runtime {
            ContainerRuntime::Podman | ContainerRuntime::Docker => Some(vec![
                runtime.program().to_owned(),
                "start".to_owned(),
                name.clone(),
            ]),
            // toolbox and distrobox start their container as part of entering it.
            ContainerRuntime::Toolbox | ContainerRuntime::Distrobox => None,
        },
        _ => None,
    }
}

/// Whether the program a session needs can be found.
#[must_use]
pub fn program_exists(program: &str) -> bool {
    if program.contains('/') {
        return std::path::Path::new(program).is_file();
    }

    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };

    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(launch: Launch) -> Plan {
        Plan {
            launch,
            command: Vec::new(),
            cwd: None,
            shell: "/bin/bash".to_owned(),
        }
    }

    #[test]
    fn a_local_session_runs_the_shell() {
        let argv = argv(&plan(Launch::Local { login_shell: false })).expect("a plan");
        assert_eq!(argv, ["/bin/bash"]);
    }

    #[test]
    fn a_login_shell_is_asked_for() {
        let argv = argv(&plan(Launch::Local { login_shell: true })).expect("a plan");
        assert_eq!(argv, ["/bin/bash", "-l"]);
    }

    #[test]
    fn a_command_replaces_the_shell() {
        let mut plan = plan(Launch::Local { login_shell: true });
        plan.command = vec!["htop".to_owned()];

        assert_eq!(argv(&plan).expect("a plan"), ["htop"]);
    }

    #[test]
    fn an_ssh_session_forces_a_remote_terminal() {
        let argv = argv(&plan(Launch::Ssh {
            host: "example.com".to_owned(),
            port: 22,
            user: String::new(),
            extra: Vec::new(),
        }))
        .expect("a plan");

        assert_eq!(argv, ["ssh", "-t", "example.com"]);
    }

    #[test]
    fn an_ssh_session_carries_user_port_and_extra_arguments() {
        let argv = argv(&plan(Launch::Ssh {
            host: "example.com".to_owned(),
            port: 2222,
            user: "dusan".to_owned(),
            extra: vec!["-A".to_owned()],
        }))
        .expect("a plan");

        assert_eq!(argv, ["ssh", "-t", "-p", "2222", "-A", "dusan@example.com"]);
    }

    #[test]
    fn an_ssh_working_directory_becomes_a_remote_command() {
        let mut plan = plan(Launch::Ssh {
            host: "example.com".to_owned(),
            port: 22,
            user: String::new(),
            extra: Vec::new(),
        });
        plan.cwd = Some("/srv/my project".to_owned());

        let argv = argv(&plan).expect("a plan");
        let remote = argv.last().expect("a remote command");

        assert!(
            remote.contains("cd '/srv/my project'"),
            "the path must survive the remote shell: {remote}"
        );
        assert!(
            remote.contains("exec"),
            "the shell must replace ssh's command"
        );
    }

    #[test]
    fn an_ssh_session_without_a_host_is_refused() {
        let outcome = argv(&plan(Launch::Ssh {
            host: String::new(),
            port: 22,
            user: String::new(),
            extra: Vec::new(),
        }));

        assert!(outcome.is_err(), "there is nowhere to connect to");
    }

    #[test]
    fn podman_is_told_it_has_a_terminal_and_which_one() {
        let argv = argv(&plan(Launch::Container {
            runtime: ContainerRuntime::Podman,
            name: "api".to_owned(),
            autostart: false,
        }))
        .expect("a plan");

        assert_eq!(argv[0], "podman");
        assert!(argv.contains(&"exec".to_owned()));
        assert!(argv.contains(&"--tty".to_owned()));
        assert!(
            argv.contains(&format!("TERM={TERM}")),
            "a container does not inherit the agent's environment: {argv:?}"
        );
        assert_eq!(argv.last().expect("a shell"), "/bin/bash");
    }

    #[test]
    fn docker_looks_like_podman_but_is_its_own_program() {
        let argv = argv(&plan(Launch::Container {
            runtime: ContainerRuntime::Docker,
            name: "api".to_owned(),
            autostart: false,
        }))
        .expect("a plan");

        assert_eq!(argv[0], "docker");
        assert!(argv.contains(&"--interactive".to_owned()));
    }

    #[test]
    fn a_container_working_directory_is_passed_to_the_runtime() {
        let mut plan = plan(Launch::Container {
            runtime: ContainerRuntime::Podman,
            name: "api".to_owned(),
            autostart: false,
        });
        plan.cwd = Some("/work".to_owned());

        let argv = argv(&plan).expect("a plan");
        let index = argv
            .iter()
            .position(|part| part == "--workdir")
            .expect("a workdir argument");
        assert_eq!(argv[index + 1], "/work");
    }

    #[test]
    fn toolbox_and_distrobox_have_their_own_shapes() {
        let toolbox = argv(&plan(Launch::Container {
            runtime: ContainerRuntime::Toolbox,
            name: "fedora".to_owned(),
            autostart: false,
        }))
        .expect("a plan");
        assert_eq!(
            toolbox,
            ["toolbox", "run", "--container", "fedora", "/bin/bash"]
        );

        let distrobox = argv(&plan(Launch::Container {
            runtime: ContainerRuntime::Distrobox,
            name: "ubuntu".to_owned(),
            autostart: false,
        }))
        .expect("a plan");
        assert_eq!(
            distrobox,
            ["distrobox", "enter", "ubuntu", "--", "/bin/bash"]
        );
    }

    #[test]
    fn a_container_session_without_a_container_is_refused() {
        let outcome = argv(&plan(Launch::Container {
            runtime: ContainerRuntime::Podman,
            name: String::new(),
            autostart: false,
        }));

        assert!(outcome.is_err());
    }

    #[test]
    fn sudo_asks_for_a_login_shell() {
        let argv = argv(&plan(Launch::Root {
            method: Escalation::Sudo,
            user: "root".to_owned(),
        }))
        .expect("a plan");

        assert_eq!(argv, ["sudo", "--login"]);
    }

    #[test]
    fn becoming_another_user_names_them() {
        let argv = argv(&plan(Launch::Root {
            method: Escalation::Sudo,
            user: "postgres".to_owned(),
        }))
        .expect("a plan");

        assert_eq!(argv, ["sudo", "--user", "postgres", "--login"]);
    }

    #[test]
    fn a_privileged_command_is_separated_from_sudos_own_options() {
        let mut plan = plan(Launch::Root {
            method: Escalation::Sudo,
            user: "root".to_owned(),
        });
        plan.command = vec!["dnf".to_owned(), "-y".to_owned(), "upgrade".to_owned()];

        let argv = argv(&plan).expect("a plan");

        assert_eq!(argv, ["sudo", "--", "dnf", "-y", "upgrade"]);
    }

    #[test]
    fn run0_and_pkexec_have_their_own_shapes() {
        let run0 = argv(&plan(Launch::Root {
            method: Escalation::Run0,
            user: "root".to_owned(),
        }))
        .expect("a plan");
        assert_eq!(run0, ["run0"]);

        let pkexec = argv(&plan(Launch::Root {
            method: Escalation::Pkexec,
            user: "root".to_owned(),
        }))
        .expect("a plan");
        assert_eq!(pkexec, ["pkexec", "/bin/bash"]);
    }

    #[test]
    fn each_kind_knows_which_program_it_needs() {
        assert_eq!(Launch::Local { login_shell: false }.program(), None);
        assert_eq!(
            Launch::Ssh {
                host: "h".to_owned(),
                port: 22,
                user: String::new(),
                extra: Vec::new()
            }
            .program(),
            Some("ssh")
        );
        assert_eq!(
            Launch::Container {
                runtime: ContainerRuntime::Distrobox,
                name: "c".to_owned(),
                autostart: false
            }
            .program(),
            Some("distrobox")
        );
        assert_eq!(
            Launch::Root {
                method: Escalation::Run0,
                user: "root".to_owned()
            }
            .program(),
            Some("run0")
        );
    }

    #[test]
    fn only_local_and_root_sessions_have_a_local_working_directory() {
        assert!(uses_local_working_directory(&Launch::Local {
            login_shell: false
        }));
        assert!(uses_local_working_directory(&Launch::Root {
            method: Escalation::Sudo,
            user: "root".to_owned()
        }));
        assert!(
            !uses_local_working_directory(&Launch::Ssh {
                host: "h".to_owned(),
                port: 22,
                user: String::new(),
                extra: Vec::new()
            }),
            "a remote path does not exist here"
        );
        assert!(!uses_local_working_directory(&Launch::Container {
            runtime: ContainerRuntime::Podman,
            name: "c".to_owned(),
            autostart: false
        }));
    }

    #[test]
    fn a_container_session_says_which_container_it_enters() {
        let launch = Launch::Container {
            runtime: ContainerRuntime::Toolbox,
            name: "f44".to_owned(),
            autostart: true,
        };

        assert_eq!(
            container_of(&launch),
            Some((ContainerRuntime::Toolbox, "f44", true))
        );
        assert!(container_of(&Launch::Local { login_shell: false }).is_none());
    }

    #[test]
    fn a_container_is_only_started_when_asked() {
        assert!(
            start_container_command(&Launch::Container {
                runtime: ContainerRuntime::Podman,
                name: "api".to_owned(),
                autostart: false,
            })
            .is_none(),
            "a session that did not ask must not start containers"
        );
    }

    #[test]
    fn only_the_plain_runtimes_need_their_container_started() {
        assert_eq!(
            start_container_command(&Launch::Container {
                runtime: ContainerRuntime::Podman,
                name: "api".to_owned(),
                autostart: true
            }),
            Some(vec![
                "podman".to_owned(),
                "start".to_owned(),
                "api".to_owned()
            ])
        );
        assert!(
            start_container_command(&Launch::Container {
                runtime: ContainerRuntime::Toolbox,
                name: "fedora".to_owned(),
                autostart: true
            })
            .is_none(),
            "toolbox starts its container by entering it"
        );
        assert!(start_container_command(&Launch::Local { login_shell: false }).is_none());
    }

    #[test]
    fn a_program_is_looked_for_on_the_path() {
        assert!(program_exists("sh"), "sh should be somewhere on PATH");
        assert!(
            program_exists("/bin/sh"),
            "an absolute path is checked directly"
        );
        assert!(!program_exists("definitely-not-a-program-anywhere"));
        assert!(!program_exists("/definitely/not/here"));
    }
}
