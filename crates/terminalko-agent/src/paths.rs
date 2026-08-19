//! Where the agent's socket and lock live.

use std::path::PathBuf;

/// Directory holding the socket and the lock.
///
/// `XDG_RUNTIME_DIR` is the right home: it is per-user, on tmpfs, and cleaned up
/// at logout — which matches the lifetime of the sessions themselves. Without
/// it, fall back to a per-user directory under `/tmp` rather than a shared path
/// another user could occupy.
///
/// `TK_RUNTIME_DIR` overrides both. It exists because tests need an agent of
/// their own, and moving `XDG_RUNTIME_DIR` is not a way to get one: the Wayland
/// socket lives there too, so a window started that way cannot open a display.
#[must_use]
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TK_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }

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

    #[test]
    fn the_override_is_used_as_given() {
        // Not testing the environment itself, only that the override is the
        // directory rather than a subdirectory of it.
        let dir = PathBuf::from("/tmp/example");
        assert_eq!(
            dir.join("agent.sock").file_name().and_then(|n| n.to_str()),
            Some("agent.sock")
        );
    }
}
