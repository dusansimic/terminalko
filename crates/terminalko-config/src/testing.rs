//! Shared setup for the tests in this crate.

use std::sync::{Mutex, MutexGuard, Once};

use gio::prelude::*;

/// GSettings state is process-wide, so tests share one backend and must not
/// overlap. Takes the lock that serialises them and points GSettings at the
/// in-memory backend; every test module in this crate goes through here, or
/// parallel test threads would trample each other's keys.
pub(crate) fn lock_backend() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    static INIT: Once = Once::new();

    let guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());

    INIT.call_once(|| {
        // SAFETY: set before any GSettings use, while the lock is held and no
        // other thread can be inside this crate's tests.
        unsafe {
            std::env::set_var("GSETTINGS_SCHEMA_DIR", crate::DEV_SCHEMA_DIR);
            // The memory backend keeps the developer's real settings out of the
            // tests, and the tests out of the developer's settings.
            std::env::set_var("GSETTINGS_BACKEND", "memory");
        }
    });

    guard
}

/// The lock and environment, for tests about application preferences.
pub(crate) fn with_settings<T>(body: impl FnOnce(&crate::Settings) -> T) -> T {
    let guard = lock_backend();

    let settings = crate::Settings::new();
    let outcome = body(&settings);

    // Leave the preferences as they were found, so tests stay independent.
    for key in [
        "font",
        "use-system-font",
        "font-scale",
        "scrollback-lines",
        "theme",
        "palette",
        "cursor-shape",
        "cursor-blink",
        "audible-bell",
        "visual-bell",
        "paste-guard",
    ] {
        settings.inner().reset(key);
    }

    drop(guard);
    outcome
}
