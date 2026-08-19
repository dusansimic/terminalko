//! Typed access to Terminalko's GSettings.
//!
//! Terminalko has no configuration file: preferences and the session tree live
//! in GSettings (dconf), and the GUI is the only writer. This crate is the one
//! place that knows key names, so the GUI, the agent and the CLI cannot drift
//! apart.

use gio::prelude::*;

pub mod session;

pub use session::{
    ContainerRuntime, Escalation, Folder, Layout, RestartPolicy, Session, SessionKind, Store,
    TidyReport,
};

/// Directory holding the schemas compiled by this crate's build script.
///
/// Installed builds read schemas from the system search path; an uninstalled
/// build has none, and GLib treats a missing schema as fatal, so the binary
/// points `GSETTINGS_SCHEMA_DIR` here first.
pub const DEV_SCHEMA_DIR: &str = concat!(env!("OUT_DIR"), "/schemas");

/// Schema ID. Deliberately independent of the application ID: a development
/// build (`me.dusansimic.terminalko.Devel`) shares preferences with the
/// installed one rather than starting from defaults every time.
pub const SCHEMA_ID: &str = "me.dusansimic.terminalko";

const DESKTOP_INTERFACE_SCHEMA_ID: &str = "org.gnome.desktop.interface";
const FALLBACK_MONOSPACE_FONT: &str = "Monospace 11";

/// Shape of the cursor. Mirrors the `cursor-shape` enum in the schema; kept
/// independent of VTE's own enum so this crate stays free of GTK dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Block,
    IBeam,
    Underline,
}

/// Cursor blinking. `System` follows the desktop-wide GTK setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorBlink {
    #[default]
    System,
    On,
    Off,
}

/// Colour scheme preference. `Auto` follows the desktop light/dark setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Auto,
    Day,
    Night,
}

/// Window geometry as last saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    pub width: i32,
    pub height: i32,
    pub maximised: bool,
}

#[derive(Debug, Clone)]
pub struct Settings(gio::Settings);

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl Settings {
    /// # Panics
    ///
    /// GLib aborts the process when a schema is missing, so this panics with a
    /// usable message first. Installed builds get the schema from meson;
    /// uninstalled builds get it from `OUT_DIR` (see the binary's `main`).
    #[must_use]
    pub fn new() -> Self {
        assert!(
            schema_exists(SCHEMA_ID),
            "GSettings schema {SCHEMA_ID} not found. Install the app, or run \
             a debug build so that build.rs supplies a compiled schema."
        );
        Self(gio::Settings::new(SCHEMA_ID))
    }

    /// The underlying object, for `connect_changed` and for keys this wrapper
    /// does not model yet.
    #[must_use]
    pub fn inner(&self) -> &gio::Settings {
        &self.0
    }

    /// Font to render with, already resolved: the desktop monospace font when
    /// `use-system-font` is set or when `font` is empty.
    #[must_use]
    pub fn font(&self) -> String {
        if self.0.boolean("use-system-font") {
            return system_monospace_font();
        }
        let font = self.0.string("font");
        if font.is_empty() {
            system_monospace_font()
        } else {
            font.to_string()
        }
    }

    #[must_use]
    pub fn font_scale(&self) -> f64 {
        self.0.double("font-scale")
    }

    pub fn set_font_scale(&self, scale: f64) {
        let clamped = scale.clamp(0.5, 4.0);
        if let Err(error) = self.0.set_double("font-scale", clamped) {
            glib::g_warning!("terminalko", "could not save font-scale: {error}");
        }
    }

    /// Scrollback in lines; `-1` means unlimited, which VTE understands
    /// directly.
    #[must_use]
    pub fn scrollback_lines(&self) -> i64 {
        i64::from(self.0.int("scrollback-lines"))
    }

    #[must_use]
    pub fn audible_bell(&self) -> bool {
        self.0.boolean("audible-bell")
    }

    #[must_use]
    pub fn visual_bell(&self) -> bool {
        self.0.boolean("visual-bell")
    }

    #[must_use]
    pub fn cursor_shape(&self) -> CursorShape {
        match self.0.string("cursor-shape").as_str() {
            "ibeam" => CursorShape::IBeam,
            "underline" => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }

    #[must_use]
    pub fn cursor_blink(&self) -> CursorBlink {
        match self.0.string("cursor-blink").as_str() {
            "on" => CursorBlink::On,
            "off" => CursorBlink::Off,
            _ => CursorBlink::System,
        }
    }

    /// Identifier of the colour palette. Resolution of unknown ids belongs to
    /// the palette table, not here.
    #[must_use]
    pub fn palette(&self) -> String {
        self.0.string("palette").to_string()
    }

    /// Background transparency, 0.0 meaning opaque.
    #[must_use]
    pub fn transparency(&self) -> f64 {
        self.0.double("transparency")
    }

    #[must_use]
    pub fn theme(&self) -> Theme {
        match self.0.string("theme").as_str() {
            "day" => Theme::Day,
            "night" => Theme::Night,
            _ => Theme::Auto,
        }
    }

    /// Whether to confirm pastes that could run more than one command.
    /// How long the agent keeps running with no windows and no sessions.
    #[must_use]
    pub fn agent_idle_timeout(&self) -> u32 {
        self.0.uint("agent-idle-timeout")
    }

    #[must_use]
    pub fn paste_guard(&self) -> bool {
        self.0.boolean("paste-guard")
    }

    #[must_use]
    pub fn window_state(&self) -> WindowState {
        WindowState {
            width: self.0.int("window-width"),
            height: self.0.int("window-height"),
            maximised: self.0.boolean("window-maximised"),
        }
    }

    pub fn set_window_state(&self, state: WindowState) {
        let writes = [
            self.0.set_int("window-width", state.width),
            self.0.set_int("window-height", state.height),
            self.0.set_boolean("window-maximised", state.maximised),
        ];
        for error in writes.into_iter().filter_map(Result::err) {
            glib::g_warning!("terminalko", "could not save window state: {error}");
        }
    }
}

/// The desktop's monospace font, or a sane fallback when
/// gsettings-desktop-schemas is not installed.
#[must_use]
pub fn system_monospace_font() -> String {
    if schema_exists(DESKTOP_INTERFACE_SCHEMA_ID) {
        let font = gio::Settings::new(DESKTOP_INTERFACE_SCHEMA_ID).string("monospace-font-name");
        if !font.is_empty() {
            return font.to_string();
        }
    }
    FALLBACK_MONOSPACE_FONT.to_owned()
}

/// Whether a schema is installed. Always check before constructing
/// [`gio::Settings`]: GLib treats a missing schema as a programmer error and
/// aborts.
#[must_use]
pub fn schema_exists(id: &str) -> bool {
    gio::SettingsSchemaSource::default().is_some_and(|source| source.lookup(id, true).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_schema_is_reported_not_aborted() {
        assert!(!schema_exists("me.dusansimic.terminalko.DoesNotExist"));
    }
}
