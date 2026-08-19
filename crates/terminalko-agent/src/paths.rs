//! Where the agent's socket and lock live.

use std::path::PathBuf;

/// Directory holding the socket and the lock.
///
/// `XDG_RUNTIME_DIR` is the right home: it is per-user, on tmpfs, and cleaned up
/// at logout — which matches the lifetime of the sessions themselves. Without
/// it, fall back to a per-user directory under `/tmp` rather than a shared path
/// another user could occupy.
#[must_use]
pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => PathBuf::from(dir).join("terminalko"),
        None => {
            let uid = rustix::process::getuid().as_raw();
            PathBuf::from(format!("/tmp/terminalko-{uid}"))
        }
    }
}

#[must_use]
pub fn socket_path() -> PathBuf {
    runtime_dir().join("agent.sock")
}

/// Held by the running agent, so a second one exits instead of fighting over the
/// socket.
#[must_use]
pub fn lock_path() -> PathBuf {
    runtime_dir().join("agent.lock")
}

/// Creates the runtime directory if needed, with permissions that keep other
/// users out — the socket grants control of the user's terminals.
///
/// # Errors
///
/// If the directory cannot be created.
pub fn ensure_runtime_dir() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;

    let dir = runtime_dir();
    if !dir.exists() {
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }

    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_lives_beside_the_lock() {
        assert_eq!(socket_path().parent(), lock_path().parent());
    }

    #[test]
    fn paths_are_absolute() {
        assert!(socket_path().is_absolute());
    }
}
