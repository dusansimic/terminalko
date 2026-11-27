//! Generates a large session tree, so the sidebar can be measured at a size
//! nobody reaches by hand.
//!
//! Run it against a throwaway configuration, never the real one: it starts by
//! erasing every folder and session. The keyfile backend is what makes that
//! safe *and* observable — dconf proxies writes to a session service with its
//! own environment, so overriding `XDG_CONFIG_HOME` alone would isolate reads
//! while writes landed in the real user database.
//!
//! ```sh
//! export XDG_CONFIG_HOME="$(mktemp -d)"
//! export GSETTINGS_BACKEND=keyfile
//! export GSETTINGS_SCHEMA_DIR="$PWD/$(find target/debug/build -type d \
//!   -name schemas -path '*terminalko-config-*' | head -1)"
//! cargo run -p terminalko-config --example gen-tree -- --folders 20 --sessions 500
//! ```

use std::process::ExitCode;

use terminalko_config::Store;

const USAGE: &str = "\
usage: gen-tree [--folders N] [--sessions M] [--colours] [--busy K]

  --folders N    folders to create (default 20; 0 puts every session unfiled)
  --sessions M   sessions to spread across them, round-robin (default 500)
  --colours      give every third session an accent, and every folder one
  --busy K       give the first K sessions a command whose foreground program
                 keeps changing, so starting them makes the agent report a new
                 program on every poll

Erases the existing tree first, so it refuses to run unless GSETTINGS_BACKEND
is keyfile or memory.";

/// Named accents, as the sidebar resolves them: never hex.
const ACCENTS: [&str; 5] = ["blue", "green", "yellow", "orange", "purple"];

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();

    if arguments.iter().any(|argument| argument == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    let mut folders = 20_usize;
    let mut sessions = 500_usize;
    let mut colours = false;
    let mut busy = 0_usize;

    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "--folders" => match rest.next().and_then(|value| value.parse().ok()) {
                Some(value) => folders = value,
                None => return fail("--folders wants a number"),
            },
            "--sessions" => match rest.next().and_then(|value| value.parse().ok()) {
                Some(value) => sessions = value,
                None => return fail("--sessions wants a number"),
            },
            "--busy" => match rest.next().and_then(|value| value.parse().ok()) {
                Some(value) => busy = value,
                None => return fail("--busy wants a number"),
            },
            "--colours" => colours = true,
            other => return fail(&format!("unknown argument {other}\n\n{USAGE}")),
        }
    }

    // The guard: erasing the tree is unrecoverable, and a mistake here costs
    // someone their real sessions rather than a temporary directory.
    match std::env::var("GSETTINGS_BACKEND").as_deref() {
        Ok("keyfile" | "memory") => {}
        _ => {
            return fail(
                "refusing to run: set GSETTINGS_BACKEND=keyfile (or memory) and a throwaway \
                 XDG_CONFIG_HOME first — this erases every folder and session",
            );
        }
    }

    let config = std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| "<unset>".to_owned());
    println!("writing to {config}");

    let store = Store::new();
    store.clear();

    let folder_ids: Vec<String> = (0..folders)
        .map(|index| {
            let folder = store.create_folder(&format!("Folder {}", index + 1));
            if colours {
                folder.set_colour(Some(ACCENTS[index % ACCENTS.len()]));
            }
            folder.id().to_owned()
        })
        .collect();

    for index in 0..sessions {
        let folder = folder_ids.get(index % folder_ids.len().max(1));
        let session = store.create_session(folder.map(String::as_str), &format!("s{index:04}"));

        // A colour on some sessions and not others exercises both sides of the
        // session-then-folder fallback the sidebar reads for every row.
        if colours && index % 3 == 0 {
            session.set_colour(Some(ACCENTS[index % ACCENTS.len()]));
        }

        // Two programs of the same length take turns in the foreground, so a
        // poll two seconds apart usually lands on a different one and the agent
        // reports a change. An interactive shell is what makes that visible at
        // all: without job control the children never leave the shell's own
        // process group, so `tcgetpgrp` keeps naming the shell.
        if index < busy {
            session.set_command(&[
                "bash",
                "--norc",
                "--noprofile",
                "-i",
                "-c",
                "while :; do sleep 0.4; timeout 0.4 sleep 9; done",
            ]);
        }
    }

    store.flush();

    let layout = store.layout();
    println!(
        "{} folders, {} sessions ({} unfiled)",
        layout.folders.len(),
        layout.sessions().len(),
        layout.scratch.len()
    );

    ExitCode::SUCCESS
}

fn fail(message: &str) -> ExitCode {
    eprintln!("gen-tree: {message}");
    ExitCode::FAILURE
}
