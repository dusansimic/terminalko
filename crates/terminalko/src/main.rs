//! Terminalko — a terminal emulator organised around workspaces.

mod accent;
mod application;
mod cwd;
mod matcher;
mod page;
mod palette;
mod preferences;
mod shell_quote;
mod shortcuts;
mod terminal;
mod window;
mod workspace_dialog;
mod workspace_row;

use gtk::prelude::*;
use gtk::{gio, glib};

/// Application ID. Overridden by meson; defaults to a `.Devel` ID so an
/// uninstalled `cargo run` does not activate the installed application.
pub const APP_ID: &str = env!("TK_APP_ID");
pub const VERSION: &str = env!("TK_VERSION");

/// Resource base path. Constant regardless of the application ID, so that
/// template paths do not change between development and release builds.
pub const RESOURCE_PATH: &str = "/me/dusansimic/terminalko";

/// Termprop carrying the title the shell asked for. VTE 0.78 replaced the
/// window-title signal with termprops; the names are C macros in
/// `vteglobals.h` (`VTE_TERMPROP_XTERM_TITLE`) that the bindings do not export.
pub const TERMPROP_XTERM_TITLE: &str = "xterm.title";

/// Termprop carrying the working directory the shell reports with OSC 7
/// (`VTE_TERMPROP_CURRENT_DIRECTORY_URI`). A shell only sends it if it is set up
/// to, which is why nothing depends on it being there.
pub const TERMPROP_CURRENT_DIRECTORY_URI: &str = "vte.cwd";

fn main() -> glib::ExitCode {
    #[cfg(debug_assertions)]
    use_uninstalled_schemas();

    glib::set_application_name("Terminalko");
    glib::set_prgname(Some("terminalko"));

    gio::resources_register_include!("terminalko.gresource")
        .expect("embedded resources should register");

    application::TkApplication::new().run()
}

/// An uninstalled build has no compiled schema on the system search path, and
/// GLib aborts on a missing schema. The config crate's build script compiles
/// one; point GLib at it before anything touches GSettings.
#[cfg(debug_assertions)]
fn use_uninstalled_schemas() {
    use std::ffi::OsString;

    let mut dirs = OsString::from(terminalko_config::DEV_SCHEMA_DIR);
    if let Some(existing) = std::env::var_os("GSETTINGS_SCHEMA_DIR") {
        dirs.push(":");
        dirs.push(existing);
    }

    // SAFETY: called as the first statement of `main`, before GLib is
    // initialised and before any thread exists that could read the environment.
    unsafe { std::env::set_var("GSETTINGS_SCHEMA_DIR", dirs) };
}
