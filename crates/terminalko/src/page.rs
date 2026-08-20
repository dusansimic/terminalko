//! One session's page: its terminal and its own search bar.
//!
//! Search state belongs to the session rather than the window, so switching
//! sessions does not disturb what you were looking for.

use std::cell::{Cell, RefCell};
use std::os::fd::OwnedFd;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use terminalko_config::Session;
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
        pub session_id: RefCell<String>,
        /// Set when the session behind this page exited and the agent said it
        /// would bring it back, so the page knows to take the new pty when it
        /// appears.
        pub awaiting_restart: Cell<bool>,
        /// Whether this page has ever held a pty. A page that never has is a
        /// start that failed, not a session to switch to.
        pub ever_attached: Cell<bool>,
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
                    // The child process ended; the window decides what that
                    // means for the session.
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
    pub fn new(session: &Session) -> Self {
        let page: Self = glib::Object::new();
        page.imp().session_id.replace(session.id().to_owned());
        page.add_css_class("tk-page");
        page
    }

    #[must_use]
    pub fn session_id(&self) -> String {
        self.imp().session_id.borrow().clone()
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

    /// Takes over the pty the agent has handed us.
    ///
    /// # Errors
    ///
    /// If VTE refuses the descriptor.
    pub fn attach_pty(&self, descriptor: OwnedFd, replay: &[u8]) -> Result<(), glib::Error> {
        self.imp().awaiting_restart.set(false);
        self.imp().ever_attached.set(true);
        self.terminal().attach_pty(descriptor, replay)
    }

    /// Whether the page has held a pty at any point.
    ///
    /// False means the session never started: the terminal is empty apart from
    /// whatever went wrong, and selecting the session again should try again
    /// rather than bring this page back as it is.
    #[must_use]
    pub fn has_attached(&self) -> bool {
        self.imp().ever_attached.get()
    }

    /// Notes that the session is being restarted, so the page should take the new
    /// pty rather than sit there showing a dead one.
    pub fn expect_restart(&self) {
        self.imp().awaiting_restart.set(true);
    }

    #[must_use]
    pub fn is_awaiting_restart(&self) -> bool {
        self.imp().awaiting_restart.get()
    }

    /// Terminal size to ask the agent for, falling back to a sane default before
    /// the widget has been laid out.
    #[must_use]
    pub fn terminal_size(&self) -> (u16, u16) {
        let terminal = self.terminal();
        let columns = u16::try_from(terminal.column_count()).unwrap_or(80).max(20);
        let rows = u16::try_from(terminal.row_count()).unwrap_or(24).max(5);
        (columns, rows)
    }

    /// Shows one of Terminalko's own messages inside the terminal.
    pub fn show_notice(&self, text: &str) {
        self.terminal().show_notice(text);
    }

    /// Applies the session's own font and palette, if it has them.
    pub fn apply_session_appearance(&self, session: &Session) {
        self.terminal().set_overrides(
            session.font_override().as_deref(),
            session.palette_override().as_deref(),
            session.scrollback_override(),
        );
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
            move |_, status| page.emit_by_name::<()>("exited", &[&status])
        ));
    }
}
