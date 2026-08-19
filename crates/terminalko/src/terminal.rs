//! `TkTerminal` — a `VteTerminal` subclass carrying Terminalko's defaults.
//!
//! M0 spawns the shell here, in the GUI process. From M3 the session agent owns
//! the PTY and this widget attaches to a foreign fd instead; the settings
//! handling below is unaffected by that change.

use adw::prelude::*;
use gtk::glib;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use terminalko_config::{CursorBlink, CursorShape, Settings, Theme};
use vte4::prelude::*;

use crate::palette;

/// Characters treated as part of a word when double-clicking, so that paths,
/// URLs and flags select in one go.
const WORD_CHAR_EXCEPTIONS: &str = "-,./?%&#:_=+@~";

/// Zoom levels, in order. A fixed ladder makes zooming reversible: stepping out
/// and back in returns to the size you started from, which repeated
/// multiplication does not guarantee.
const ZOOM_STEPS: &[f64] = &[
    0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.4, 1.6, 1.8, 2.0, 2.5, 3.0, 3.5, 4.0,
];

const ZOOM_DEFAULT: f64 = 1.0;

mod imp {
    use super::*;
    use vte4::subclass::prelude::*;

    #[derive(Debug, Default)]
    pub struct TkTerminal {
        pub settings: Settings,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkTerminal {
        const NAME: &'static str = "TkTerminal";
        type Type = super::TkTerminal;
        type ParentType = vte4::Terminal;
    }

    impl ObjectImpl for TkTerminal {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }

    impl WidgetImpl for TkTerminal {}
    impl TerminalImpl for TkTerminal {}
}

glib::wrapper! {
    pub struct TkTerminal(ObjectSubclass<imp::TkTerminal>)
        @extends vte4::Terminal, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl Default for TkTerminal {
    fn default() -> Self {
        Self::new()
    }
}

impl TkTerminal {
    #[must_use]
    pub fn new() -> Self {
        glib::Object::new()
    }

    fn settings(&self) -> &Settings {
        &self.imp().settings
    }

    fn setup(&self) {
        self.set_mouse_autohide(true);
        self.set_allow_hyperlink(true);
        self.set_scroll_on_keystroke(true);
        self.set_scroll_on_output(false);
        self.set_scroll_unit_is_pixels(true);
        self.set_bold_is_bright(true);
        self.set_word_char_exceptions(WORD_CHAR_EXCEPTIONS);

        self.apply_settings();

        // The desktop light/dark preference feeds the `auto` theme.
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak(rename_to = terminal)]
            self,
            move |_| terminal.apply_colours()
        ));

        // One handler for every key: applying all of them is cheap and cannot
        // drift out of sync with the key list.
        self.settings().inner().connect_changed(
            None,
            glib::clone!(
                #[weak(rename_to = terminal)]
                self,
                move |_, _| terminal.apply_settings()
            ),
        );
    }

    fn apply_settings(&self) {
        let settings = self.settings();

        let font = gtk::pango::FontDescription::from_string(&settings.font());
        self.set_font_desc(Some(&font));
        self.set_font_scale(settings.font_scale());

        self.set_scrollback_lines(settings.scrollback_lines() as _);
        self.set_audible_bell(settings.audible_bell());

        self.set_cursor_shape(match settings.cursor_shape() {
            CursorShape::Block => vte4::CursorShape::Block,
            CursorShape::IBeam => vte4::CursorShape::Ibeam,
            CursorShape::Underline => vte4::CursorShape::Underline,
        });
        self.set_cursor_blink_mode(match settings.cursor_blink() {
            CursorBlink::System => vte4::CursorBlinkMode::System,
            CursorBlink::On => vte4::CursorBlinkMode::On,
            CursorBlink::Off => vte4::CursorBlinkMode::Off,
        });

        self.apply_colours();
    }

    /// Resolves palette, theme and transparency into VTE's colour state.
    fn apply_colours(&self) {
        let settings = self.settings();

        let dark = match settings.theme() {
            Theme::Auto => adw::StyleManager::default().is_dark(),
            Theme::Day => false,
            Theme::Night => true,
        };

        let scheme = palette::by_id(&settings.palette())
            .scheme(dark)
            .resolve(settings.transparency());
        let colours: Vec<&gtk::gdk::RGBA> = scheme.colours.iter().collect();

        self.set_colors(Some(&scheme.foreground), Some(&scheme.background), &colours);
        self.set_color_cursor(Some(&scheme.cursor));
    }

    /// Steps up the zoom ladder. Font scale is a global preference for now, so
    /// this zooms every terminal; per-session overrides arrive with the session
    /// model.
    pub fn zoom_in(&self) {
        let current = self.settings().font_scale();
        if let Some(next) = ZOOM_STEPS
            .iter()
            .find(|step| **step > current + f64::EPSILON)
        {
            self.settings().set_font_scale(*next);
        }
    }

    pub fn zoom_out(&self) {
        let current = self.settings().font_scale();
        if let Some(previous) = ZOOM_STEPS
            .iter()
            .rev()
            .find(|step| **step < current - f64::EPSILON)
        {
            self.settings().set_font_scale(*previous);
        }
    }

    pub fn zoom_reset(&self) {
        self.settings().set_font_scale(ZOOM_DEFAULT);
    }

    /// Spawns the user's shell. Failures are written into the terminal itself,
    /// which is where the user is already looking.
    pub fn spawn_shell(&self, working_directory: Option<&str>) {
        let shell = default_shell();
        let environment = spawn_environment();
        let environment: Vec<&str> = environment.iter().map(String::as_str).collect();
        let failed_shell = shell.clone();

        self.spawn_async(
            vte4::PtyFlags::DEFAULT,
            working_directory,
            &[shell.as_str()],
            &environment,
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            None::<&gtk::gio::Cancellable>,
            glib::clone!(
                #[weak(rename_to = terminal)]
                self,
                move |result| {
                    if let Err(error) = result {
                        glib::g_warning!("terminalko", "spawn failed: {error}");
                        terminal.feed(
                            format!(
                                "\r\n\x1b[1;31mCould not start {failed_shell}\x1b[0m: {error}\r\n"
                            )
                            .as_bytes(),
                        );
                    }
                }
            ),
        );
    }
}

/// The user's shell. A passwd lookup for users whose `SHELL` is unset comes
/// with the session model in M2; `/bin/sh` is guaranteed to exist meanwhile.
fn default_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned())
}

/// The child's full environment. VTE treats this list as additions to its own
/// environment, so passing everything explicitly keeps behaviour identical
/// whichever way it is interpreted.
fn spawn_environment() -> Vec<String> {
    let overridden = [
        "TERM",
        "COLORTERM",
        "TERM_PROGRAM",
        "TERM_PROGRAM_VERSION",
        // A development build points this at OUT_DIR; children must not inherit it.
        "GSETTINGS_SCHEMA_DIR",
    ];

    let mut environment: Vec<(String, String)> = std::env::vars()
        .filter(|(key, _)| !overridden.contains(&key.as_str()))
        .collect();

    environment.push(("TERM".to_owned(), "xterm-256color".to_owned()));
    environment.push(("COLORTERM".to_owned(), "truecolor".to_owned()));
    environment.push(("TERM_PROGRAM".to_owned(), "terminalko".to_owned()));
    environment.push(("TERM_PROGRAM_VERSION".to_owned(), crate::VERSION.to_owned()));

    environment
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect()
}
