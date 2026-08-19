//! The application window: one terminal, for now.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use terminalko_config::WindowState;
use vte4::prelude::*;

use crate::terminal::TkTerminal;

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
                .activate(|window: &Self, _, _| window.terminal().paste_clipboard())
                .build(),
            gio::ActionEntry::builder("select-all")
                .activate(|window: &Self, _, _| window.terminal().select_all())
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
