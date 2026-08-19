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
            ("win.copy", &["<Control><Shift>c"][..]),
            ("win.paste", &["<Control><Shift>v"][..]),
            ("win.select-all", &["<Control><Shift>a"][..]),
            ("win.close", &["<Control><Shift>w"][..]),
            ("win.search", &["<Control><Shift>f"][..]),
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
