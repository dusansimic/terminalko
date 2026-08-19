//! `terminalkoctl` — looking at and steering Terminalko's sessions from a shell.
//!
//! Runtime operations only. Creating, renaming and deleting sessions belong to
//! the window, which is the only writer of the configuration; this reads it.

mod resolve;

use std::process::ExitCode;
use std::time::{Duration, Instant};

use resolve::Candidate;
use terminalko_agent::client::Client;
use terminalko_agent::paths;
use terminalko_proto::{Event, PROTOCOL_VERSION, Request, SessionInfo, State};

const PATIENCE: Duration = Duration::from_secs(5);

const USAGE: &str = "\
usage: terminalkoctl <command> [arguments]

commands:
  list                    every session, what it is doing, and what it runs
  start <session>         start a session
  stop <session>          stop a session, whatever its restart policy says
  signal <session> <n>    send signal n to a session's process group

A session may be named by its id, its name, or an unambiguous start of its name.
Creating and deleting sessions is the window's business, not this program's.";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    let outcome = match arguments.first().map(String::as_str) {
        Some("list") => list(),
        Some("start") => start(&arguments),
        Some("stop") => with_session(&arguments, |client, id| {
            client.send(&Request::Stop { id: id.to_owned() })?;
            println!("stopping {id}");
            Ok(())
        }),
        Some("signal") => signal(&arguments),
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some(other) => Err(format!("unknown command {other:?}\n\n{USAGE}")),
        None => {
            println!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("terminalkoctl: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Shows every configured session, and anything the agent is running that is not
/// configured any more.
fn list() -> Result<(), String> {
    let store = terminalko_config::Store::new();
    let layout = store.layout();

    let running = match connect() {
        Ok(mut client) => ask_for_sessions(&mut client)?,
        Err(error) => {
            // Without an agent nothing is running, which is worth saying rather
            // than failing: the configuration is still readable.
            eprintln!("terminalkoctl: no session agent ({error})");
            Vec::new()
        }
    };

    println!("{:<10}  {:<16}  {:<24}  NAME", "STATE", "RUNNING", "FOLDER");

    for (folder, sessions) in &layout.folders {
        for session in sessions {
            print_session(
                &describe(&running, session.id()),
                &program(&running, session.id()),
                &folder.name(),
                &session.name(),
            );
        }
    }

    for session in &layout.scratch {
        print_session(
            &describe(&running, session.id()),
            &program(&running, session.id()),
            "—",
            &session.name(),
        );
    }

    let known: Vec<String> = layout
        .sessions()
        .iter()
        .map(|session| session.id().to_owned())
        .collect();

    for session in &running {
        if !known.contains(&session.id) {
            // A session the agent still has but the configuration no longer
            // mentions: worth showing, or it would be invisible and unstoppable.
            print_session(
                &state_word(&session.state),
                session.program.as_deref().unwrap_or("—"),
                "—",
                &session.id,
            );
        }
    }

    Ok(())
}

fn print_session(state: &str, program: &str, folder: &str, name: &str) {
    println!("{state:<10}  {program:<16}  {folder:<24}  {name}");
}

/// What a session is running, or a dash when it is not running or unreadable.
fn program(running: &[SessionInfo], id: &str) -> String {
    running
        .iter()
        .find(|session| session.id == id)
        .and_then(|session| session.program.clone())
        .unwrap_or_else(|| "—".to_owned())
}

fn describe(running: &[SessionInfo], id: &str) -> String {
    running.iter().find(|session| session.id == id).map_or_else(
        || "stopped".to_owned(),
        |session| state_word(&session.state),
    )
}

fn state_word(state: &State) -> String {
    match state {
        State::Stopped => "stopped".to_owned(),
        State::Starting => "starting".to_owned(),
        State::Running { attached: true, .. } => "attached".to_owned(),
        State::Running { .. } => "running".to_owned(),
        State::Exited { code } => format!("exit {code}"),
        State::Failed { .. } => "failed".to_owned(),
    }
}

/// Runs an operation on the session a query names.
fn with_session(
    arguments: &[String],
    operation: impl Fn(&mut Client, &str) -> Result<(), std::io::Error>,
) -> Result<(), String> {
    let query = arguments
        .get(1)
        .ok_or_else(|| format!("this command needs a session\n\n{USAGE}"))?;

    let id = find(query)?;
    let mut client = connect().map_err(|error| error.to_string())?;
    handshake(&mut client)?;

    operation(&mut client, &id).map_err(|error| error.to_string())
}

/// Starts a session and waits long enough to say what happened.
///
/// Without this the command would exit before the agent's answer, and a session
/// that cannot start — an ssh session with no host, a runtime that is not
/// installed — would look like a success.
fn start(arguments: &[String]) -> Result<(), String> {
    let query = arguments
        .get(1)
        .ok_or_else(|| format!("start needs a session\n\n{USAGE}"))?;

    let id = find(query)?;
    let mut client = connect().map_err(|error| error.to_string())?;
    handshake(&mut client)?;

    client
        .send(&Request::Start {
            id: id.clone(),
            spec: None,
        })
        .map_err(|error| error.to_string())?;

    let deadline = Instant::now() + PATIENCE;

    while Instant::now() < deadline {
        match client.wait_for_event(Duration::from_millis(250)) {
            Ok(Some((Event::Error { id: which, message }, _)))
                if which.as_deref() == Some(id.as_str()) || which.is_none() =>
            {
                return Err(message);
            }
            Ok(Some((Event::StateChanged { id: which, state }, _)))
                if which == id && state.is_running() =>
            {
                println!("started {query}");
                return Ok(());
            }
            Ok(Some((
                Event::Exited {
                    id: which, code, ..
                },
                _,
            ))) if which == id => {
                return Err(format!("it exited immediately with {code}"));
            }
            Ok(Some((
                Event::ContainerStopped {
                    id: which,
                    name,
                    runtime,
                },
                _,
            ))) if which == id => {
                // A window offers a button for this; a shell gets the command.
                return Err(format!(
                    "container {name} is not running: start it with `{runtime} start {name}`, or turn on \"start container if stopped\" for this session"
                ));
            }
            // Anything else is about another session.
            Ok(_) => {}
            Err(error) => return Err(error.to_string()),
        }
    }

    Err("the agent did not say whether it started".to_owned())
}

fn signal(arguments: &[String]) -> Result<(), String> {
    let number: i32 = arguments
        .get(2)
        .ok_or_else(|| format!("signal needs a number\n\n{USAGE}"))?
        .parse()
        .map_err(|_| "the signal must be a number".to_owned())?;

    with_session(arguments, |client, id| {
        client.send(&Request::Signal {
            id: id.to_owned(),
            signal: number,
        })?;
        println!("sent signal {number} to {id}");
        Ok(())
    })
}

/// Finds a session by id, name or unambiguous prefix.
fn find(query: &str) -> Result<String, String> {
    let store = terminalko_config::Store::new();

    let candidates: Vec<Candidate> = store
        .layout()
        .sessions()
        .iter()
        .map(|session| Candidate {
            id: session.id().to_owned(),
            name: session.name(),
        })
        .collect();

    resolve::resolve(&candidates, query).map_err(|error| error.to_string())
}

fn connect() -> Result<Client, std::io::Error> {
    Client::connect(&paths::socket_path())
}

fn handshake(client: &mut Client) -> Result<(), String> {
    client
        .send(&Request::Hello {
            version: PROTOCOL_VERSION,
            pid: std::process::id().try_into().unwrap_or(0),
        })
        .map_err(|error| error.to_string())?;

    match client.wait_for_event(PATIENCE) {
        Ok(Some((Event::Welcome { .. }, _))) => Ok(()),
        Ok(Some((Event::Error { message, .. }, _))) => Err(message),
        Ok(Some((event, _))) => Err(format!("the agent said {event:?} instead of hello")),
        Ok(None) => Err("the agent did not answer".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

fn ask_for_sessions(client: &mut Client) -> Result<Vec<SessionInfo>, String> {
    handshake(client)?;
    client
        .send(&Request::ListSessions)
        .map_err(|error| error.to_string())?;

    loop {
        match client.wait_for_event(PATIENCE) {
            Ok(Some((Event::Sessions(sessions), _))) => return Ok(sessions),
            // Anything else is an event that happened to be in flight.
            Ok(Some(_)) => {}
            Ok(None) => return Err("the agent did not list its sessions".to_owned()),
            Err(error) => return Err(error.to_string()),
        }
    }
}
