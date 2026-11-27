//! One tab's page: its terminal and its own search bar.
//!
//! Search state belongs to the tab rather than the window, so switching tabs
//! does not disturb what you were looking for.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use vte4::prelude::*;

use crate::accent;
use crate::terminal::TkTerminal;

mod imp {
    use std::sync::OnceLock;

    use glib::subclass::Signal;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/page.ui")]
    pub struct TkPage {
        #[template_child]
        pub terminal: TemplateChild<TkTerminal>,
        #[template_child]
        pub search_bar: TemplateChild<gtk::SearchBar>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        pub workspace_id: RefCell<String>,
        /// Where the shell starts. Already resolved: the window decides what an
        /// unusable workspace directory falls back to.
        pub cwd: RefCell<String>,
        /// The shell's pid once it has started.
        pub pid: Cell<Option<glib::Pid>>,
        /// Set when the shell has exited. Its pid may be reused, and the pty it
        /// leaves behind has no foreground group worth asking about, so
        /// [`TkPage::is_busy`] must not look.
        pub exited: Cell<bool>,
        /// CSS class currently applied, so it can be removed when the accent
        /// changes.
        pub accent_class: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkPage {
        const NAME: &'static str = "TkPage";
        type Type = super::TkPage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            TkTerminal::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TkPage {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // The shell ended; the window closes the tab.
                    Signal::builder("exited")
                        .param_types([i32::static_type()])
                        .build(),
                    // The shell reported a new title.
                    Signal::builder("title-changed").build(),
                    // The terminal rang.
                    Signal::builder("bell").build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }

    impl WidgetImpl for TkPage {}
    impl BinImpl for TkPage {}
}

glib::wrapper! {
    pub struct TkPage(ObjectSubclass<imp::TkPage>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TkPage {
    #[must_use]
    pub fn new(workspace_id: &str, cwd: &str) -> Self {
        let page: Self = glib::Object::new();
        page.imp().workspace_id.replace(workspace_id.to_owned());
        page.imp().cwd.replace(cwd.to_owned());
        page.add_css_class("tk-page");
        page
    }

    #[must_use]
    pub fn workspace_id(&self) -> String {
        self.imp().workspace_id.borrow().clone()
    }

    /// Starts the shell. Called once, after the page is in its tab view, so the
    /// terminal has a size to start with.
    pub fn spawn(&self) {
        let cwd = self.imp().cwd.borrow().clone();
        self.terminal().spawn_shell(
            &cwd,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |result| match result {
                    Ok(pid) => page.imp().pid.set(Some(pid)),
                    Err(error) => page.show_notice(&format!("Could not start a shell: {error}")),
                }
            ),
        );
    }

    /// Whether something other than the shell is running in the foreground.
    ///
    /// At its prompt the shell owns the pty's foreground process group; `vim` or
    /// `cargo build` take it over, so a different group means closing would kill
    /// work. Anything unknown (no pty yet, shell gone) counts as not busy, since
    /// asking about nothing helps nobody.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        let imp = self.imp();
        if imp.exited.get() {
            return false;
        }
        let (Some(pty), Some(pid)) = (self.terminal().pty(), imp.pid.get()) else {
            return false;
        };

        rustix::termios::tcgetpgrp(pty.fd())
            .is_ok_and(|group| group.as_raw_nonzero().get() != pid.0)
    }

    #[must_use]
    pub fn terminal(&self) -> TkTerminal {
        self.imp().terminal.get()
    }

    /// The working directory the shell last reported through OSC 7, as a path.
    ///
    /// VTE holds it as a **URI** termprop, and `vte_terminal_ref_termprop_uri` is
    /// left unbound in vte4 0.10 — reading `vte.cwd` as a string trips a
    /// `VTE-CRITICAL` assertion, which `G_DEBUG=fatal-warnings` turns into a
    /// crash. So this uses the accessor VTE deprecated in favour of termprops,
    /// which is bound and correct. Swap it for the termprop once the bindings
    /// expose URI properties.
    #[must_use]
    pub fn current_directory(&self) -> Option<String> {
        #[expect(
            deprecated,
            reason = "vte4 0.10 does not bind vte_terminal_ref_termprop_uri"
        )]
        let uri = self.terminal().current_directory_uri()?;

        let (path, _host) = glib::filename_from_uri(&uri).ok()?;
        Some(path.to_string_lossy().into_owned())
    }

    /// The title the shell last reported, if any.
    #[must_use]
    pub fn shell_title(&self) -> Option<String> {
        let (title, _length) = self
            .terminal()
            .dup_termprop_string(crate::TERMPROP_XTERM_TITLE);
        title
            .map(|title| title.to_string())
            .filter(|title| !title.is_empty())
    }

    /// Shows one of Terminalko's own messages inside the terminal.
    pub fn show_notice(&self, text: &str) {
        self.terminal().show_notice(text);
    }

    /// Applies a named accent, replacing any previous one.
    pub fn set_accent(&self, accent: Option<&str>) {
        let mut held = self.imp().accent_class.borrow_mut();

        if let Some(previous) = held.take() {
            self.remove_css_class(&previous);
        }

        if let Some(class) = accent::css_class(accent) {
            self.add_css_class(&class);
            *held = Some(class);
        }
    }

    pub fn start_search(&self) {
        let imp = self.imp();
        imp.search_bar.set_search_mode(true);
        imp.search_entry.grab_focus();
    }

    pub fn stop_search(&self) {
        let imp = self.imp();
        imp.search_bar.set_search_mode(false);
        self.terminal().find("");
        self.terminal().grab_focus();
    }

    pub fn find_next(&self) {
        self.terminal().find_next();
    }

    pub fn find_previous(&self) {
        self.terminal().find_previous();
    }

    pub fn copy(&self) {
        self.terminal().copy_clipboard_format(vte4::Format::Text);
    }

    pub fn paste(&self) {
        self.terminal().paste_clipboard();
    }

    pub fn select_all(&self) {
        self.terminal().select_all();
    }

    pub fn zoom_in(&self) {
        self.terminal().zoom_in();
    }

    pub fn zoom_out(&self) {
        self.terminal().zoom_out();
    }

    pub fn zoom_reset(&self) {
        self.terminal().zoom_reset();
    }

    pub fn focus_terminal(&self) {
        self.terminal().grab_focus();
    }

    fn setup(&self) {
        let imp = self.imp();

        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |entry| page.terminal().find(entry.text().as_str())
        ));

        imp.search_entry.connect_activate(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.find_next()
        ));

        imp.search_entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.stop_search()
        ));

        // Leaving key-capture-widget unset is deliberate: it would route
        // terminal keystrokes into the search entry.
        imp.search_bar.set_key_capture_widget(None::<&gtk::Widget>);

        let terminal = self.terminal();

        terminal.connect_termprop_changed(
            None,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move |_, name| {
                    if name == crate::TERMPROP_XTERM_TITLE
                        || name == crate::TERMPROP_CURRENT_DIRECTORY_URI
                    {
                        page.emit_by_name::<()>("title-changed", &[]);
                    }
                }
            ),
        );

        terminal.connect_bell(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.emit_by_name::<()>("bell", &[])
        ));

        terminal.connect_child_exited(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_, status| {
                page.imp().exited.set(true);
                page.emit_by_name::<()>("exited", &[&status]);
            }
        ));
    }
}
