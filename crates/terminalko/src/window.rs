//! The application window: one terminal, for now.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use terminalko_config::WindowState;
use vte4::prelude::*;

use crate::terminal::TkTerminal;

/// Pasted text longer than this is worth confirming even without newlines: it
/// is far more than anyone types deliberately.
const PASTE_GUARD_LENGTH: usize = 1024;

/// Lines of the clipboard shown in the paste confirmation.
const PASTE_PREVIEW_LINES: usize = 10;

/// Termprop carrying the title the shell asked for. VTE 0.78 replaced the
/// window-title signal with termprops; the names are C macros in
/// `vteglobals.h` (`VTE_TERMPROP_XTERM_TITLE`) that the bindings do not export.
const TERMPROP_XTERM_TITLE: &str = "xterm.title";

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/window.ui")]
    pub struct TkWindow {
        #[template_child]
        pub terminal: TemplateChild<TkTerminal>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub search_bar: TemplateChild<gtk::SearchBar>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        pub settings: terminalko_config::Settings,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkWindow {
        const NAME: &'static str = "TkWindow";
        type Type = super::TkWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            // The template instantiates TkTerminal by name, so its GType has to
            // exist before the template is parsed.
            TkTerminal::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TkWindow {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            obj.setup_actions();
            obj.setup_search();
            obj.restore_window_state();
            obj.watch_terminal();

            self.terminal.spawn_shell(None);
            self.terminal.grab_focus();
        }
    }

    impl WidgetImpl for TkWindow {}

    impl WindowImpl for TkWindow {
        fn close_request(&self) -> glib::Propagation {
            self.obj().save_window_state();
            self.parent_close_request()
        }
    }

    impl ApplicationWindowImpl for TkWindow {}
    impl AdwApplicationWindowImpl for TkWindow {}
}

glib::wrapper! {
    pub struct TkWindow(ObjectSubclass<imp::TkWindow>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl TkWindow {
    #[must_use]
    pub fn new(application: &impl IsA<gtk::Application>) -> Self {
        glib::Object::builder()
            .property("application", application)
            .build()
    }

    fn terminal(&self) -> TkTerminal {
        self.imp().terminal.get()
    }

    fn setup_actions(&self) {
        self.add_action_entries([
            gio::ActionEntry::builder("copy")
                .activate(|window: &Self, _, _| {
                    window.terminal().copy_clipboard_format(vte4::Format::Text);
                })
                .build(),
            gio::ActionEntry::builder("paste")
                .activate(|window: &Self, _, _| window.paste())
                .build(),
            gio::ActionEntry::builder("select-all")
                .activate(|window: &Self, _, _| window.terminal().select_all())
                .build(),
            gio::ActionEntry::builder("search")
                .activate(|window: &Self, _, _| window.start_search())
                .build(),
            gio::ActionEntry::builder("search-next")
                .activate(|window: &Self, _, _| window.terminal().find_next())
                .build(),
            gio::ActionEntry::builder("search-previous")
                .activate(|window: &Self, _, _| window.terminal().find_previous())
                .build(),
            gio::ActionEntry::builder("open-link")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(uri) = parameter.and_then(glib::Variant::str) {
                        window.open_uri(uri);
                    }
                })
                .build(),
            gio::ActionEntry::builder("copy-link")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(uri) = parameter.and_then(glib::Variant::str) {
                        window.clipboard().set_text(uri);
                    }
                })
                .build(),
            gio::ActionEntry::builder("zoom-in")
                .activate(|window: &Self, _, _| window.terminal().zoom_in())
                .build(),
            gio::ActionEntry::builder("zoom-out")
                .activate(|window: &Self, _, _| window.terminal().zoom_out())
                .build(),
            gio::ActionEntry::builder("zoom-reset")
                .activate(|window: &Self, _, _| window.terminal().zoom_reset())
                .build(),
            gio::ActionEntry::builder("close")
                .activate(|window: &Self, _, _| window.close())
                .build(),
        ]);
    }

    /// Mirrors the title the shell reports into the header bar, and closes the
    /// window when the child exits — the M0 stand-in for session handling.
    fn watch_terminal(&self) {
        let terminal = self.terminal();

        terminal.connect_termprop_changed(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |terminal, name| {
                    if name == TERMPROP_XTERM_TITLE {
                        window.update_title(terminal);
                    }
                }
            ),
        );

        terminal.connect_child_exited(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, status| {
                if status != 0 {
                    glib::g_debug!("terminalko", "child exited with status {status}");
                }
                window.close();
            }
        ));
    }

    fn update_title(&self, terminal: &TkTerminal) {
        let (title, _length) = terminal.dup_termprop_string(TERMPROP_XTERM_TITLE);
        let title = title.filter(|title| !title.is_empty());
        let title = title.as_deref().unwrap_or("Terminalko");

        self.imp().window_title.set_title(title);
        self.set_title(Some(title));
    }

    fn setup_search(&self) {
        let imp = self.imp();

        // Typing narrows as you go; Enter and the buttons step through matches.
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |entry| window.terminal().find(entry.text().as_str())
        ));

        imp.search_entry.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.terminal().find_next()
        ));

        // Escape in the entry closes the bar and gives the terminal its keys
        // back, which is where the user was working.
        imp.search_entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.stop_search()
        ));

        imp.search_bar.set_key_capture_widget(None::<&gtk::Widget>);
    }

    fn start_search(&self) {
        let imp = self.imp();
        imp.search_bar.set_search_mode(true);
        imp.search_entry.grab_focus();
    }

    fn stop_search(&self) {
        let imp = self.imp();
        imp.search_bar.set_search_mode(false);
        self.terminal().find("");
        self.terminal().grab_focus();
    }

    /// Pastes, asking first when the clipboard holds something that would run
    /// as more than one command.
    fn paste(&self) {
        if !self.imp().settings.paste_guard() {
            self.terminal().paste_clipboard();
            return;
        }

        let clipboard = self.clipboard();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let text = clipboard
                    .read_text_future()
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default();

                if !needs_confirmation(&text) || window.confirm_paste(&text).await {
                    // VTE performs the paste itself so that bracketed-paste
                    // framing is applied exactly as the shell expects.
                    window.terminal().paste_clipboard();
                }
            }
        ));
    }

    async fn confirm_paste(&self, text: &str) -> bool {
        let lines = text.lines().count();

        let dialog = adw::AlertDialog::new(Some("Paste this text?"), None);
        dialog.set_body(&format!(
            "The clipboard holds {lines} lines. Pasting runs them as if typed, \
             including any final newline."
        ));
        dialog.set_extra_child(Some(&paste_preview(text)));
        dialog.add_responses(&[("cancel", "_Cancel"), ("paste", "_Paste")]);
        dialog.set_response_appearance("paste", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        dialog.choose_future(Some(self)).await == "paste"
    }

    /// Hands a link to the desktop. Uses the launcher rather than spawning a
    /// browser so that it works the same inside a sandbox.
    fn open_uri(&self, uri: &str) {
        gtk::UriLauncher::new(uri).launch(Some(self), None::<&gio::Cancellable>, |result| {
            if let Err(error) = result {
                glib::g_warning!("terminalko", "could not open link: {error}");
            }
        });
    }

    fn restore_window_state(&self) {
        let state = self.imp().settings.window_state();
        self.set_default_size(state.width, state.height);
        if state.maximised {
            self.maximize();
        }
    }

    fn save_window_state(&self) {
        let (width, height) = self.default_size();
        self.imp().settings.set_window_state(WindowState {
            width,
            height,
            maximised: self.is_maximized(),
        });
    }
}

/// Whether pasting this text deserves a confirmation: anything spanning lines
/// can run commands the user did not read, and anything very long is unlikely
/// to be deliberate.
fn needs_confirmation(text: &str) -> bool {
    text.contains('\n') || text.chars().count() > PASTE_GUARD_LENGTH
}

/// A monospace, scrollable preview of what would be pasted.
fn paste_preview(text: &str) -> gtk::Widget {
    let mut preview: String = text
        .lines()
        .take(PASTE_PREVIEW_LINES)
        .collect::<Vec<&str>>()
        .join("\n");

    if text.lines().count() > PASTE_PREVIEW_LINES {
        preview.push_str("\n…");
    }

    let label = gtk::Label::builder()
        .label(preview)
        .wrap(false)
        .xalign(0.0)
        .selectable(false)
        .build();
    label.add_css_class("monospace");

    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .max_content_height(200)
        .propagate_natural_height(true)
        .child(&label)
        .build();
    scrolled.add_css_class("card");

    scrolled.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_line_pastes_without_asking() {
        assert!(!needs_confirmation("git status"));
    }

    #[test]
    fn multiple_lines_ask() {
        assert!(needs_confirmation("git status\ngit push"));
    }

    #[test]
    fn a_trailing_newline_asks() {
        assert!(needs_confirmation("rm -rf /tmp/x\n"));
    }

    #[test]
    fn very_long_text_asks() {
        assert!(needs_confirmation(&"a".repeat(PASTE_GUARD_LENGTH + 1)));
    }
}
