//! Typed access to Terminalko's GSettings.
//!
//! Terminalko has no configuration file: preferences and the session tree live
//! in GSettings (dconf), and the GUI is the only writer. This crate is the one
//! place that knows key names, so the GUI, the agent and the CLI cannot drift
//! apart.

use gio::prelude::*;

pub mod naming;
pub mod session;

pub use naming::default_session_name;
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

    /// The configured font, without resolving to the system one.
    #[must_use]
    pub fn font_setting(&self) -> String {
        self.0.string("font").to_string()
    }

    pub fn set_font(&self, font: &str) {
        self.write("font", self.0.set_string("font", font));
    }

    #[must_use]
    pub fn use_system_font(&self) -> bool {
        self.0.boolean("use-system-font")
    }

    pub fn set_use_system_font(&self, use_system: bool) {
        self.write(
            "use-system-font",
            self.0.set_boolean("use-system-font", use_system),
        );
    }

    #[must_use]
    pub fn font_scale(&self) -> f64 {
        self.0.double("font-scale")
    }

    pub fn set_font_scale(&self, scale: f64) {
        self.write(
            "font-scale",
            self.0.set_double("font-scale", scale.clamp(0.5, 4.0)),
        );
    }

    /// A write is only expected to fail when the backend is read-only, which is
    /// worth a warning and nothing more.
    fn write(&self, key: &str, result: Result<(), glib::BoolError>) {
        if let Err(error) = result {
            glib::g_warning!("terminalko", "could not save {key}: {error}");
        }
    }

    /// Scrollback in lines; `-1` means unlimited, which VTE understands
    /// directly.
    #[must_use]
    pub fn scrollback_lines(&self) -> i64 {
        i64::from(self.0.int("scrollback-lines"))
    }

    pub fn set_scrollback_lines(&self, lines: i32) {
        self.write(
            "scrollback-lines",
            self.0.set_int("scrollback-lines", lines.max(-1)),
        );
    }

    #[must_use]
    pub fn audible_bell(&self) -> bool {
        self.0.boolean("audible-bell")
    }

    pub fn set_audible_bell(&self, audible: bool) {
        self.write("audible-bell", self.0.set_boolean("audible-bell", audible));
    }

    #[must_use]
    pub fn visual_bell(&self) -> bool {
        self.0.boolean("visual-bell")
    }

    pub fn set_visual_bell(&self, visual: bool) {
        self.write("visual-bell", self.0.set_boolean("visual-bell", visual));
    }

    #[must_use]
    pub fn cursor_shape(&self) -> CursorShape {
        match self.0.string("cursor-shape").as_str() {
            "ibeam" => CursorShape::IBeam,
            "underline" => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }

    pub fn set_cursor_shape(&self, shape: CursorShape) {
        let nick = match shape {
            CursorShape::Block => "block",
            CursorShape::IBeam => "ibeam",
            CursorShape::Underline => "underline",
        };
        self.write("cursor-shape", self.0.set_string("cursor-shape", nick));
    }

    #[must_use]
    pub fn cursor_blink(&self) -> CursorBlink {
        match self.0.string("cursor-blink").as_str() {
            "on" => CursorBlink::On,
            "off" => CursorBlink::Off,
            _ => CursorBlink::System,
        }
    }

    pub fn set_cursor_blink(&self, blink: CursorBlink) {
        let nick = match blink {
            CursorBlink::System => "system",
            CursorBlink::On => "on",
            CursorBlink::Off => "off",
        };
        self.write("cursor-blink", self.0.set_string("cursor-blink", nick));
    }

    /// Identifier of the colour palette. Resolution of unknown ids belongs to
    /// the palette table, not here.
    #[must_use]
    pub fn palette(&self) -> String {
        self.0.string("palette").to_string()
    }

    pub fn set_palette(&self, palette: &str) {
        self.write("palette", self.0.set_string("palette", palette));
    }

    /// Background transparency, 0.0 meaning opaque.
    #[must_use]
    pub fn transparency(&self) -> f64 {
        self.0.double("transparency")
    }

    pub fn set_transparency(&self, transparency: f64) {
        self.write(
            "transparency",
            self.0
                .set_double("transparency", transparency.clamp(0.0, 0.95)),
        );
    }

    pub fn set_theme(&self, theme: Theme) {
        let nick = match theme {
            Theme::Auto => "auto",
            Theme::Day => "day",
            Theme::Night => "night",
        };
        self.write("theme", self.0.set_string("theme", nick));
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
    pub fn set_paste_guard(&self, guard: bool) {
        self.write("paste-guard", self.0.set_boolean("paste-guard", guard));
    }

    /// How long the agent keeps running with no windows and no sessions.
    #[must_use]
    pub fn agent_idle_timeout(&self) -> u32 {
        self.0.uint("agent-idle-timeout")
    }

    pub fn set_agent_idle_timeout(&self, seconds: u32) {
        self.write(
            "agent-idle-timeout",
            self.0.set_uint("agent-idle-timeout", seconds),
        );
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
        self.write("window-width", self.0.set_int("window-width", state.width));
        self.write(
            "window-height",
            self.0.set_int("window-height", state.height),
        );
        self.write(
            "window-maximised",
            self.0.set_boolean("window-maximised", state.maximised),
        );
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
    fn preferences_survive_a_round_trip() {
        // Shares the session model's environment setup and lock.
        session::tests::with_settings(|settings| {
            settings.set_use_system_font(false);
            settings.set_font("Fira Code 12");
            settings.set_font_scale(9.0);
            settings.set_scrollback_lines(-5);
            settings.set_transparency(2.0);
            settings.set_theme(Theme::Night);
            settings.set_palette("nord");
            settings.set_cursor_shape(CursorShape::IBeam);
            settings.set_cursor_blink(CursorBlink::Off);
            settings.set_audible_bell(false);
            settings.set_visual_bell(true);
            settings.set_paste_guard(false);
            settings.set_agent_idle_timeout(60);

            assert_eq!(settings.font(), "Fira Code 12");
            assert!(
                (settings.font_scale() - 4.0).abs() < f64::EPSILON,
                "clamped"
            );
            assert_eq!(settings.scrollback_lines(), -1, "unlimited is the floor");
            assert!(
                (settings.transparency() - 0.95).abs() < f64::EPSILON,
                "clamped"
            );
            assert_eq!(settings.theme(), Theme::Night);
            assert_eq!(settings.palette(), "nord");
            assert_eq!(settings.cursor_shape(), CursorShape::IBeam);
            assert_eq!(settings.cursor_blink(), CursorBlink::Off);
            assert!(!settings.audible_bell());
            assert!(settings.visual_bell());
            assert!(!settings.paste_guard());
            assert_eq!(settings.agent_idle_timeout(), 60);
        });
    }

    #[test]
    fn the_system_font_wins_while_it_is_asked_for() {
        session::tests::with_settings(|settings| {
            settings.set_font("Fira Code 12");
            settings.set_use_system_font(true);

            assert_eq!(settings.font(), system_monospace_font());
            assert_eq!(
                settings.font_setting(),
                "Fira Code 12",
                "the choice is remembered even while unused"
            );
        });
    }

    #[test]
    fn missing_schema_is_reported_not_aborted() {
        assert!(!schema_exists("me.dusansimic.terminalko.DoesNotExist"));
    }
}
