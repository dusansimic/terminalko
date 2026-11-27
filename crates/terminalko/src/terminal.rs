//! `TkTerminal` — a `VteTerminal` subclass carrying Terminalko's defaults.
//!
//! The shell is spawned here, by VTE, in the GUI process: a tab lives and dies
//! with its terminal, so nothing else needs to own the pty. [`shell_environment`]
//! decides what the shell inherits.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;

use adw::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, gio, glib};
use terminalko_config::{CursorBlink, CursorShape, Settings, Theme};
use vte4::prelude::*;

use crate::matcher::{self, MatchKind};
use crate::palette;
use crate::shell_quote;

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
        /// Which kind of link each VTE match tag corresponds to.
        pub match_kinds: RefCell<HashMap<i32, MatchKind>>,
        /// Built on first use, then reused with a fresh model each time.
        pub context_menu: RefCell<Option<gtk::PopoverMenu>>,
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

        fn dispose(&self) {
            // GTK4 requires widgets to unparent their children before being
            // finalised, and a popover is a child even while hidden.
            if let Some(menu) = self.context_menu.take() {
                menu.unparent();
            }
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
        // Scrolling belongs to the parent ScrolledWindow, and these two go
        // together. VTE's own scroll handling predates `GdkScrollUnit`: it reads
        // every delta as a mouse-wheel detent and moves `ceil(rows / 10)` lines
        // per unit, so the pixel deltas a Wayland touchpad reports scroll tens
        // of lines per frame. GtkScrolledWindow does inspect the unit, and needs
        // the adjustment in pixels to do it, which is what asking VTE for pixel
        // units gives it.
        self.set_scroll_unit_is_pixels(true);
        self.set_enable_fallback_scrolling(false);
        self.set_bold_is_bright(true);
        self.set_word_char_exceptions(WORD_CHAR_EXCEPTIONS);

        self.search_set_wrap_around(true);

        self.install_matchers();
        self.install_gestures();
        self.install_kinetic_guard();
        self.install_drop_target();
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

    /// Resolves palette and theme into VTE's colour state.
    fn apply_colours(&self) {
        let settings = self.settings();

        let dark = match settings.theme() {
            Theme::Auto => adw::StyleManager::default().is_dark(),
            Theme::Day => false,
            Theme::Night => true,
        };

        let scheme = palette::by_id(&settings.palette()).scheme(dark).resolve();
        let colours: Vec<&gtk::gdk::RGBA> = scheme.colours.iter().collect();

        self.set_colors(Some(&scheme.foreground), Some(&scheme.background), &colours);
        self.set_color_cursor(Some(&scheme.cursor));
    }

    /// Teaches VTE to recognise links, and to show a pointer cursor over them.
    fn install_matchers(&self) {
        match matcher::compile() {
            Ok(matchers) => {
                let mut kinds = self.imp().match_kinds.borrow_mut();
                for (kind, regex) in matchers {
                    let tag = self.match_add_regex(&regex, matcher::MATCH_FLAGS);
                    self.match_set_cursor_name(tag, "pointer");
                    kinds.insert(tag, kind);
                }
            }
            Err(error) => {
                glib::g_warning!("terminalko", "link patterns did not compile: {error}");
            }
        }
    }

    /// The link at a widget position, if any, as an openable URI.
    #[must_use]
    pub fn link_at(&self, x: f64, y: f64) -> Option<String> {
        // An OSC 8 hyperlink wins over a pattern match: the program said
        // explicitly what it meant, so guessing would only get in the way.
        if let Some(uri) = self.check_hyperlink_at(x, y) {
            return Some(uri.to_string());
        }

        let (text, tag) = self.check_match_at(x, y);
        let text = text?;
        let kind = *self.imp().match_kinds.borrow().get(&tag)?;
        Some(kind.to_uri(&text))
    }

    /// vte4 0.10 does not bind VTE's `setup-context-menu` signal (its
    /// `VteEventContext` argument is unsupported by the bindings), so the menu
    /// is driven from our own gesture instead.
    fn install_gestures(&self) {
        let secondary = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        secondary.connect_pressed(glib::clone!(
            #[weak(rename_to = terminal)]
            self,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                terminal.show_context_menu(x, y);
            }
        ));
        self.add_controller(secondary);

        // Ctrl+click opens links. Plain click must not: a stray click in output
        // full of URLs should never launch a browser.
        let primary = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        primary.connect_released(glib::clone!(
            #[weak(rename_to = terminal)]
            self,
            move |gesture, _, x, y| {
                if !gesture
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
                {
                    return;
                }
                if let Some(uri) = terminal.link_at(x, y) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    let _ = terminal.activate_action("win.open-link", Some(&uri.to_variant()));
                }
            }
        ));
        self.add_controller(primary);
    }

    /// Stops `scroll-on-keystroke` from losing a race with kinetic scrolling.
    /// The parent ScrolledWindow owns scrolling, so a trackpad fling keeps
    /// animating the adjustment after the finger has left; VTE moves the view to
    /// the bottom on a keypress and the next animation frame drags it back up
    /// again. Turning `kinetic-scrolling` off and on drops the pending fling, so
    /// do that on the way in, before the key reaches VTE.
    fn install_kinetic_guard(&self) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = terminal)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _, _, _| {
                // A modifier on its own does not move the view, so it must not
                // cancel a fling either. VTE draws the same line.
                let modifier = controller.current_event().is_some_and(|event| {
                    event
                        .downcast_ref::<gdk::KeyEvent>()
                        .is_some_and(gdk::KeyEvent::is_modifier)
                });
                if !modifier {
                    terminal.drop_pending_fling();
                }
                glib::Propagation::Proceed
            }
        ));
        self.add_controller(keys);
    }

    fn drop_pending_fling(&self) {
        if !self.is_scroll_on_keystroke() {
            return;
        }

        let Some(scroller) = self
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        else {
            return;
        };
        if !scroller.is_kinetic_scrolling() {
            return;
        }

        // Toggling the property is not free, so leave it alone when the view is
        // already where the keystroke would put it.
        let adjustment = scroller.vadjustment();
        if adjustment.value() + adjustment.page_size() >= adjustment.upper() {
            return;
        }

        scroller.set_kinetic_scrolling(false);
        scroller.set_kinetic_scrolling(true);
    }

    fn show_context_menu(&self, x: f64, y: f64) {
        let model = self.context_menu_model(self.link_at(x, y).as_deref());

        let existing = self.imp().context_menu.borrow().clone();
        let menu = match existing {
            Some(menu) => {
                menu.set_menu_model(Some(&model));
                menu
            }
            None => {
                let menu = gtk::PopoverMenu::from_model(Some(&model));
                menu.set_parent(self);
                menu.set_has_arrow(false);
                menu.set_halign(gtk::Align::Start);
                *self.imp().context_menu.borrow_mut() = Some(menu.clone());
                menu
            }
        };

        #[expect(
            clippy::cast_possible_truncation,
            reason = "widget coordinates are small positive values"
        )]
        let position = gdk::Rectangle::new(x as i32, y as i32, 1, 1);
        menu.set_pointing_to(Some(&position));
        menu.popup();
    }

    /// The link section only appears when there is a link under the pointer.
    fn context_menu_model(&self, link: Option<&str>) -> gio::Menu {
        let menu = gio::Menu::new();

        if let Some(link) = link {
            let section = gio::Menu::new();

            let open = gio::MenuItem::new(Some("_Open Link"), None);
            open.set_action_and_target_value(Some("win.open-link"), Some(&link.to_variant()));
            section.append_item(&open);

            let copy = gio::MenuItem::new(Some("Copy _Link"), None);
            copy.set_action_and_target_value(Some("win.copy-link"), Some(&link.to_variant()));
            section.append_item(&copy);

            menu.append_section(None, &section);
        }

        let section = gio::Menu::new();
        section.append(Some("_Copy"), Some("win.copy"));
        section.append(Some("_Paste"), Some("win.paste"));
        section.append(Some("Select _All"), Some("win.select-all"));
        menu.append_section(None, &section);

        menu
    }

    /// Starts the user's shell in `cwd`, with the environment from
    /// [`shell_environment`].
    ///
    /// `NO_PARENT_ENVV` is what makes the scrubbing stick: without it VTE merges
    /// the given environment into its own, so a variable removed from the list
    /// would come straight back. `on_spawned` gets the child's pid, or the reason
    /// the shell did not start.
    pub fn spawn_shell(
        &self,
        cwd: &str,
        on_spawned: impl FnOnce(Result<glib::Pid, glib::Error>) + 'static,
    ) {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| FALLBACK_SHELL.to_owned());
        let environment = shell_environment(glib::environ());
        let environment: Vec<&str> = environment.iter().map(String::as_str).collect();

        // The flag is a bit VTE defines beyond the ones GLib names, which is why
        // `SpawnFlags` has no constant for it.
        let flags = glib::SpawnFlags::from_bits_retain(vte4::ffi::VTE_SPAWN_NO_PARENT_ENVV as u32);

        self.spawn_async(
            vte4::PtyFlags::DEFAULT,
            Some(cwd),
            &[shell.as_str()],
            &environment,
            flags,
            || {},
            -1,
            None::<&gio::Cancellable>,
            on_spawned,
        );
    }

    /// Writes a line of Terminalko's own text into the terminal, for the cases
    /// where the user is looking here and nowhere else.
    pub fn show_notice(&self, text: &str) {
        self.feed(format!("\r\n\x1b[1;33m{text}\x1b[0m\r\n").as_bytes());
    }

    /// Points the search at a literal term. An empty term clears it.
    pub fn find(&self, text: &str) {
        if text.is_empty() {
            self.search_set_regex(None, 0);
            return;
        }

        match matcher::compile_search(text) {
            Ok(regex) => self.search_set_regex(Some(&regex), 0),
            Err(error) => glib::g_warning!("terminalko", "search term rejected: {error}"),
        }
    }

    pub fn find_next(&self) {
        self.search_find_next();
    }

    pub fn find_previous(&self) {
        self.search_find_previous();
    }

    /// Types text into the terminal, as if the user had entered it.
    pub fn insert_text(&self, text: &str) {
        self.feed_child(text.as_bytes());
    }

    /// Dropped files are typed as shell-quoted paths; dropped text is typed
    /// verbatim.
    fn install_drop_target(&self) {
        let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
        target.set_types(&[
            gdk::FileList::static_type(),
            gio::File::static_type(),
            glib::Type::STRING,
        ]);

        target.connect_drop(glib::clone!(
            #[weak(rename_to = terminal)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| terminal.accept_drop(value)
        ));

        self.add_controller(target);
    }

    fn accept_drop(&self, value: &glib::Value) -> bool {
        if let Ok(files) = value.get::<gdk::FileList>() {
            let paths: Vec<String> = files
                .files()
                .iter()
                .map(|file| match file.path() {
                    Some(path) => path.to_string_lossy().into_owned(),
                    // A file with no local path (a remote URI) is still useful
                    // as text.
                    None => file.uri().to_string(),
                })
                .collect();

            if paths.is_empty() {
                return false;
            }

            let quoted: Vec<String> = paths.iter().map(|path| shell_quote::quote(path)).collect();
            self.insert_text(&quoted.join(" "));
            return true;
        }

        if let Ok(file) = value.get::<gio::File>() {
            let text = match file.path() {
                Some(path) => path.to_string_lossy().into_owned(),
                None => file.uri().to_string(),
            };
            self.insert_text(&shell_quote::quote(&text));
            return true;
        }

        if let Ok(text) = value.get::<String>() {
            self.insert_text(&text);
            return true;
        }

        false
    }

    /// Steps up the zoom ladder. Font scale is a global preference, so this zooms
    /// every terminal.
    pub fn zoom_in(&self) {
        if let Some(next) = step_above(self.settings().font_scale()) {
            self.settings().set_font_scale(next);
        }
    }

    pub fn zoom_out(&self) {
        if let Some(previous) = step_below(self.settings().font_scale()) {
            self.settings().set_font_scale(previous);
        }
    }

    pub fn zoom_reset(&self) {
        self.settings().set_font_scale(ZOOM_DEFAULT);
    }
}

/// Shell used when `$SHELL` is unset or empty.
const FALLBACK_SHELL: &str = "/bin/sh";

/// Variables Terminalko sets itself, replacing whatever it was started with.
const TERMINAL_VARIABLES: [&str; 4] = ["TERM", "COLORTERM", "TERM_PROGRAM", "TERM_PROGRAM_VERSION"];

/// The environment a new shell gets: ours, minus what only matters to
/// Terminalko, plus what identifies the terminal.
///
/// A debug build points `GSETTINGS_SCHEMA_DIR` at its own schemas, and a shell
/// that inherited that would make every GSettings program it launched read them
/// instead of the installed ones. `TK_*` is reserved for the same kind of
/// development switch. Entries that are not valid UTF-8 are dropped, because
/// VTE's binding takes strings.
fn shell_environment(base: Vec<OsString>) -> Vec<String> {
    let mut environment: Vec<String> = base
        .into_iter()
        .filter_map(|entry| entry.into_string().ok())
        .filter(|entry| {
            let name = entry.split('=').next().unwrap_or_default();
            !(name == "GSETTINGS_SCHEMA_DIR"
                || name == "GSETTINGS_BACKEND"
                || name.starts_with("TK_")
                || TERMINAL_VARIABLES.contains(&name))
        })
        .collect();

    environment.extend([
        "TERM=xterm-256color".to_owned(),
        "COLORTERM=truecolor".to_owned(),
        "TERM_PROGRAM=terminalko".to_owned(),
        format!("TERM_PROGRAM_VERSION={}", env!("CARGO_PKG_VERSION")),
    ]);
    environment
}

/// Next zoom level above `current`, if there is one.
fn step_above(current: f64) -> Option<f64> {
    ZOOM_STEPS
        .iter()
        .copied()
        .find(|step| *step > current + f64::EPSILON)
}

/// Next zoom level below `current`, if there is one.
fn step_below(current: f64) -> Option<f64> {
    ZOOM_STEPS
        .iter()
        .rev()
        .copied()
        .find(|step| *step < current - f64::EPSILON)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(entries: &[&str]) -> Vec<String> {
        shell_environment(entries.iter().map(OsString::from).collect())
    }

    #[test]
    fn development_variables_do_not_reach_the_shell() {
        let result = environment(&[
            "HOME=/home/dusan",
            "GSETTINGS_SCHEMA_DIR=/build/schemas",
            "GSETTINGS_BACKEND=memory",
            "TK_APP_ID=x",
            "TKX=kept",
        ]);

        assert!(result.contains(&"HOME=/home/dusan".to_owned()));
        assert!(result.contains(&"TKX=kept".to_owned()), "only TK_ is ours");
        assert!(
            !result
                .iter()
                .any(|entry| entry.starts_with("GSETTINGS_") || entry.starts_with("TK_"))
        );
    }

    #[test]
    fn the_terminal_identifies_itself_exactly_once() {
        let result = environment(&["TERM=dumb", "COLORTERM=no", "TERM_PROGRAM=other", "A=b"]);

        for name in TERMINAL_VARIABLES {
            let prefix = format!("{name}=");
            let count = result
                .iter()
                .filter(|entry| entry.starts_with(&prefix))
                .count();
            assert_eq!(count, 1, "{name} should be set once");
        }
        assert!(result.contains(&"TERM=xterm-256color".to_owned()));
        assert!(result.contains(&"COLORTERM=truecolor".to_owned()));
        assert!(result.contains(&"TERM_PROGRAM=terminalko".to_owned()));
        assert!(result.contains(&format!(
            "TERM_PROGRAM_VERSION={}",
            env!("CARGO_PKG_VERSION")
        )));
    }

    #[test]
    fn a_value_containing_equals_signs_survives() {
        assert!(environment(&["LESS=-R=x"]).contains(&"LESS=-R=x".to_owned()));
    }

    #[test]
    fn zooming_in_takes_one_step() {
        assert_eq!(step_above(1.0), Some(1.1));
        assert_eq!(step_above(1.1), Some(1.2));
    }

    #[test]
    fn zooming_out_takes_one_step() {
        assert_eq!(step_below(1.2), Some(1.1));
        assert_eq!(step_below(1.0), Some(0.9));
    }

    #[test]
    fn the_ladder_is_reversible() {
        let start = 1.0;
        let up = step_above(start).expect("a step above 1.0 exists");
        assert_eq!(step_below(up), Some(start));
    }

    #[test]
    fn the_ends_of_the_ladder_hold() {
        let first = ZOOM_STEPS[0];
        let last = ZOOM_STEPS[ZOOM_STEPS.len() - 1];
        assert_eq!(step_below(first), None);
        assert_eq!(step_above(last), None);
    }

    /// A value from a hand-edited setting must still land on the ladder.
    #[test]
    fn off_ladder_values_snap_to_a_neighbour() {
        assert_eq!(step_above(1.05), Some(1.1));
        assert_eq!(step_below(1.05), Some(1.0));
    }

    #[test]
    fn the_ladder_is_sorted_and_contains_the_default() {
        assert!(ZOOM_STEPS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(ZOOM_STEPS.contains(&ZOOM_DEFAULT));
    }
}
