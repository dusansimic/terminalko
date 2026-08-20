//! The `GApplication` subclass: actions, accelerators, windows.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};

use crate::window::TkWindow;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct TkApplication;

    #[glib::object_subclass]
    impl ObjectSubclass for TkApplication {
        const NAME: &'static str = "TkApplication";
        type Type = super::TkApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for TkApplication {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_actions();
            obj.setup_accelerators();
        }
    }

    impl ApplicationImpl for TkApplication {
        fn startup(&self) {
            self.parent_startup();

            // Accent styling needs a display, which exists by the time startup
            // runs but not when the application is constructed.
            if let Some(display) = gtk::gdk::Display::default() {
                crate::accent::install(&display);
            }
        }

        fn activate(&self) {
            self.parent_activate();
            self.obj().present_window();
        }
    }

    impl GtkApplicationImpl for TkApplication {}
    impl AdwApplicationImpl for TkApplication {}
}

glib::wrapper! {
    pub struct TkApplication(ObjectSubclass<imp::TkApplication>)
        @extends adw::Application, gtk::Application, gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl Default for TkApplication {
    fn default() -> Self {
        Self::new()
    }
}

impl TkApplication {
    #[must_use]
    pub fn new() -> Self {
        glib::Object::builder()
            .property("application-id", crate::APP_ID)
            .property("resource-base-path", crate::RESOURCE_PATH)
            .build()
    }

    /// Opens a new window and presents it.
    fn present_window(&self) {
        TkWindow::new(self).present();
    }

    fn setup_actions(&self) {
        self.add_action_entries([
            gio::ActionEntry::builder("new-window")
                .activate(|app: &Self, _, _| app.present_window())
                .build(),
            gio::ActionEntry::builder("focus-session")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|app: &Self, _, parameter| {
                    if let Some(id) = parameter.and_then(glib::Variant::str) {
                        app.focus_session(id);
                    }
                })
                .build(),
            gio::ActionEntry::builder("preferences")
                .activate(|app: &Self, _, _| app.show_preferences())
                .build(),
            gio::ActionEntry::builder("shortcuts")
                .activate(|app: &Self, _, _| {
                    crate::shortcuts::dialog().present(app.active_window().as_ref());
                })
                .build(),
            gio::ActionEntry::builder("about")
                .activate(|app: &Self, _, _| app.show_about())
                .build(),
            gio::ActionEntry::builder("quit")
                .activate(|app: &Self, _, _| app.quit())
                .build(),
        ]);
    }

    fn setup_accelerators(&self) {
        for (action, accels) in [
            ("app.new-window", &["<Control><Shift>n"][..]),
            ("app.quit", &["<Control><Shift>q"][..]),
            ("app.preferences", &["<Control>comma"][..]),
            ("app.shortcuts", &["<Control><Shift>question"][..]),
            ("win.copy", &["<Control><Shift>c"][..]),
            ("win.paste", &["<Control><Shift>v"][..]),
            ("win.select-all", &["<Control><Shift>a"][..]),
            ("win.close", &["<Control><Shift>w"][..]),
            ("win.search", &["<Control><Shift>f"][..]),
            ("win.session-new", &["<Control><Shift>t"][..]),
            ("win.session-new-prompt", &["<Control><Shift><Alt>t"][..]),
            ("win.session-rename", &["F2"][..]),
            ("win.folder-new", &["<Control><Shift>d"][..]),
            ("win.toggle-sidebar", &["F9"][..]),
            ("win.fullscreen", &["F11"][..]),
            ("win.session-edit", &["<Control><Shift>comma"][..]),
            ("win.session-find", &["<Control><Shift>p"][..]),
            ("win.session-overview", &["<Control><Shift>o"][..]),
            ("win.session-next", &["<Alt>Down"][..]),
            ("win.session-previous", &["<Alt>Up"][..]),
            ("win.search-next", &["<Control><Shift>g"][..]),
            ("win.search-previous", &["<Control><Shift>h"][..]),
            // Keypad and both plus spellings, as terminals traditionally accept.
            (
                "win.zoom-in",
                &["<Control>plus", "<Control>equal", "<Control>KP_Add"][..],
            ),
            (
                "win.zoom-out",
                &["<Control>minus", "<Control>KP_Subtract"][..],
            ),
            ("win.zoom-reset", &["<Control>0", "<Control>KP_0"][..]),
        ] {
            self.set_accels_for_action(action, accels);
        }

        // Ctrl+1 through Ctrl+9 jump to a session by position.
        for position in 1..=9 {
            self.set_accels_for_action(
                &format!("win.session-nth({})", position - 1),
                &[&format!("<Control>{position}")],
            );
        }
    }

    /// Shows a session, preferring the window that already has it open.
    ///
    /// Reached by clicking the notification a session raises when it ends, so it
    /// has to work when the application has been left alone for a while: with no
    /// window at all, one is opened.
    fn focus_session(&self, id: &str) {
        let windows: Vec<TkWindow> = self
            .windows()
            .into_iter()
            .filter_map(|window| window.downcast::<TkWindow>().ok())
            .collect();

        if let Some(window) = windows.iter().find(|window| window.has_session(id)) {
            window.focus_session(id);
            return;
        }

        if let Some(window) = windows.first() {
            window.focus_session(id);
            return;
        }

        let window = TkWindow::new(self);
        window.present();
        window.focus_session(id);
    }

    fn show_preferences(&self) {
        let preferences = crate::preferences::TkPreferences::new();
        preferences.present(self.active_window().as_ref());
    }

    fn show_about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Terminalko")
            .application_icon(crate::APP_ID)
            .version(crate::VERSION)
            .developer_name("Dušan Simić")
            .license_type(gtk::License::Bsd)
            .copyright("© 2026 Dušan Simić")
            .build();

        about.present(self.active_window().as_ref());
    }
}
