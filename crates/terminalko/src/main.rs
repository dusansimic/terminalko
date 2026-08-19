//! Terminalko — a terminal emulator organised around sessions.

mod application;
mod matcher;
mod palette;
mod shell;
mod terminal;
mod window;

use gtk::prelude::*;
use gtk::{gio, glib};

/// Application ID. Overridden by meson; defaults to a `.Devel` ID so an
/// uninstalled `cargo run` does not activate the installed application.
pub const APP_ID: &str = env!("TK_APP_ID");
pub const VERSION: &str = env!("TK_VERSION");

/// Resource base path. Constant regardless of the application ID, so that
/// template paths do not change between development and release builds.
pub const RESOURCE_PATH: &str = "/me/dusansimic/terminalko";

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
/// GLib aborts on a missing schema. `build.rs` compiles one into `OUT_DIR`;
/// point GLib at it before anything touches GSettings.
#[cfg(debug_assertions)]
fn use_uninstalled_schemas() {
    use std::ffi::OsString;

    let mut dirs = OsString::from(concat!(env!("OUT_DIR"), "/schemas"));
    if let Some(existing) = std::env::var_os("GSETTINGS_SCHEMA_DIR") {
        dirs.push(":");
        dirs.push(existing);
    }

    // SAFETY: called as the first statement of `main`, before GLib is
    // initialised and before any thread exists that could read the environment.
    unsafe { std::env::set_var("GSETTINGS_SCHEMA_DIR", dirs) };
}
