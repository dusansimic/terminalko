//! The application window: a session sidebar beside a stack of terminals.
//!
//! The sidebar lists **sessions**, not tabs: a configured session appears
//! whether or not it is running. Pages exist only for running sessions, and the
//! `AdwTabView` deliberately has no `AdwTabBar` — the sidebar is the only tab
//! UI. See `docs/spec/session-sidebar.md`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::os::fd::OwnedFd;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use terminalko_config::{
    ContainerRuntime, Session, SessionKind, Store, WindowState, default_session_name,
};
use terminalko_proto::{Event, Request, State};

use crate::accent;
use crate::link::AgentLink;
use crate::page::TkPage;

/// Section title for sessions that belong to no folder. Only shown when there
/// are folders to distinguish them from.
const SCRATCH_TITLE: &str = "Scratch";

/// What a sidebar row stands for.
///
/// An empty folder is given a placeholder row, because `AdwSidebar` draws a
/// section's title on that section's first row: a section with no rows is not
/// drawn at all, so an empty folder would be invisible. The placeholder is also
/// the way to fill the folder — activating it creates a session there.
#[derive(Debug, Clone)]
pub enum Row {
    Session(String),
    /// The placeholder of an empty folder, holding that folder's id.
    Placeholder(String),
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/window.ui")]
    pub struct TkWindow {
        #[template_child]
        pub toasts: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub split_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub sidebar: TemplateChild<adw::Sidebar>,
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,
        #[template_child]
        pub overview: TemplateChild<adw::TabOverview>,
        #[template_child]
        pub content_bars: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub new_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub session_search_bar: TemplateChild<gtk::SearchBar>,
        #[template_child]
        pub session_search_entry: TemplateChild<gtk::SearchEntry>,

        pub settings: terminalko_config::Settings,
        pub store: Store,

        /// Pages for sessions shown in this window, by session id.
        pub pages: RefCell<HashMap<String, TkPage>>,
        /// The connection to the session agent, absent if it could not be
        /// reached.
        pub link: RefCell<Option<AgentLink>>,
        /// Sessions the agent says are running — including ones this window has
        /// no page for, so the sidebar can show work happening elsewhere.
        pub running: RefCell<HashSet<String>>,
        /// Hosts from the user's ssh configuration, as the agent found them.
        pub hosts: RefCell<Vec<String>>,
        /// Containers the installed runtimes know about: runtime, name, running.
        pub containers: RefCell<Vec<(String, String, bool)>>,
        /// Sessions that rang while the user was looking elsewhere.
        pub rang: RefCell<HashSet<String>>,
        /// What each session is running, as the agent reports it: program name and
        /// whether it is root.
        pub foreground: RefCell<HashMap<String, (String, bool)>>,
        /// What each sidebar row is, in display order. Parallel to
        /// `AdwSidebar::items()`, which is how a row is mapped back to a
        /// session.
        pub rows: RefCell<Vec<Row>>,
        /// The placeholder rows currently in the sidebar, kept so that the
        /// session filter can tell them apart from real rows. `AdwSidebarItem`
        /// carries no payload, so identity is the only thing to go on.
        pub placeholders: RefCell<Vec<adw::SidebarItem>>,
        /// The session a context menu was opened on.
        pub menu_target: RefCell<Option<String>>,
        /// Set while the sidebar and the tab view are being brought into
        /// agreement, so that neither reacts to the other and loops.
        pub syncing: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkWindow {
        const NAME: &'static str = "TkWindow";
        type Type = super::TkWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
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
            obj.setup_sidebar();
            obj.setup_tab_view();
            obj.setup_agent();
            obj.setup_fullscreen();
            obj.restore_window_state();
            obj.load_sessions();
        }
    }

    impl WidgetImpl for TkWindow {}

    impl WindowImpl for TkWindow {
        fn close_request(&self) -> glib::Propagation {
            let obj = self.obj();
            obj.save_window_state();
            // Hand every pty back before going away: a persistent session keeps
            // running, and one that is not persistent is stopped rather than
            // orphaned.
            obj.release_all_sessions();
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

    fn store(&self) -> Store {
        self.imp().store.clone()
    }

    /// The page of the selected session, if that session is running.
    fn selected_page(&self) -> Option<TkPage> {
        self.imp()
            .tab_view
            .selected_page()
            .map(|page| page.child())
            .and_then(|child| child.downcast::<TkPage>().ok())
    }

    /// The session a command applies to: the one whose menu is open, else the
    /// selected one.
    fn target_session(&self) -> Option<Session> {
        let imp = self.imp();

        if let Some(id) = imp.menu_target.borrow().clone() {
            return Some(imp.store.session(&id));
        }

        self.selected_session_id().map(|id| imp.store.session(&id))
    }

    fn selected_session_id(&self) -> Option<String> {
        self.session_id_at(self.imp().sidebar.selected() as usize)
    }

    /// The session of a sidebar row, or `None` when that row is a placeholder.
    fn session_id_at(&self, index: usize) -> Option<String> {
        match self.imp().rows.borrow().get(index) {
            Some(Row::Session(id)) => Some(id.clone()),
            _ => None,
        }
    }

    /// Which sidebar row a session is on.
    fn row_index_of(&self, id: &str) -> Option<usize> {
        self.imp()
            .rows
            .borrow()
            .iter()
            .position(|row| matches!(row, Row::Session(other) if other == id))
    }

    /// Every session in the sidebar, in display order and without the
    /// placeholders. This is what a position means to the user: `Ctrl+2` is the
    /// second *session*, not the second row.
    fn session_order(&self) -> Vec<String> {
        self.imp()
            .rows
            .borrow()
            .iter()
            .filter_map(|row| match row {
                Row::Session(id) => Some(id.clone()),
                Row::Placeholder(_) => None,
            })
            .collect()
    }

    // -- startup ------------------------------------------------------------

    /// Repairs the tree, makes sure there is something to show, and reopens
    /// whatever was selected last time.
    fn load_sessions(&self) {
        let store = self.store();

        let report = store.tidy();
        if !report.is_clean() {
            glib::g_message!(
                "terminalko",
                "session tree repaired: {} adopted, {} dangling references dropped",
                report.adopted,
                report.dangling
            );
        }

        if store.layout().is_empty() {
            // Through the same rule `Ctrl+Shift+T` uses, so the name a first run
            // produces cannot drift from the name a new session gets. With no
            // sessions and no directory to go by, that rule says `Terminal`.
            store.create_session(None, &default_session_name(None, None, &[]));
        }

        self.rebuild_sidebar();

        let last = self.imp().settings.inner().string("last-selected");
        let to_open = if last.is_empty() {
            self.session_order().first().cloned()
        } else {
            Some(last.to_string())
        };

        if let Some(id) = to_open {
            self.open_session(&id);
        }
    }

    // -- sidebar ------------------------------------------------------------

    fn setup_sidebar(&self) {
        let imp = self.imp();

        imp.sidebar.connect_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, index| {
                if window.imp().syncing.get() {
                    return;
                }

                let row = window.imp().rows.borrow().get(index as usize).cloned();
                match row {
                    Some(Row::Session(id)) => window.open_session(&id),
                    // The placeholder of an empty folder is a button: it fills
                    // the folder it stands in.
                    Some(Row::Placeholder(folder)) => window.new_session_in(Some(&folder)),
                    None => {}
                }
            }
        ));

        // The menu is built per row so that it can name the session it acts on.
        imp.sidebar.connect_setup_menu(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |sidebar, item| {
                let id = item.and_then(|item| window.session_id_for_item(sidebar, item));
                *window.imp().menu_target.borrow_mut() = id;
            }
        ));

        // The row menu names the folders a session can be moved to, so it is
        // built with the rows in `rebuild_sidebar` rather than once here.

        // Typing narrows the list; the filter reads each row's title, which is the
        // session's name.
        imp.session_search_entry
            .connect_search_changed(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |entry| window.filter_sessions(entry.text().as_str())
            ));

        imp.session_search_entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.stop_session_search()
        ));

        imp.session_search_bar
            .set_key_capture_widget(None::<&gtk::Widget>);
    }

    /// Shows only the sessions whose name contains `text`.
    fn filter_sessions(&self, text: &str) {
        let imp = self.imp();

        if text.is_empty() {
            imp.sidebar.set_filter(None::<&gtk::CustomFilter>);
            return;
        }

        let needle = text.to_lowercase();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |item| {
                let Some(item) = item.downcast_ref::<adw::SidebarItem>() else {
                    return false;
                };

                // A placeholder is not a session, so searching must never offer
                // it, however well "New Session" matches what was typed.
                if window.is_placeholder(item) {
                    return false;
                }

                item.title()
                    .is_some_and(|title| title.to_lowercase().contains(&needle))
            }
        ));

        imp.sidebar.set_filter(Some(&filter));
    }

    fn start_session_search(&self) {
        let imp = self.imp();
        imp.split_view.set_show_sidebar(true);
        imp.session_search_bar.set_search_mode(true);
        imp.session_search_entry.grab_focus();
    }

    fn stop_session_search(&self) {
        let imp = self.imp();
        imp.session_search_bar.set_search_mode(false);
        self.filter_sessions("");

        if let Some(page) = self.selected_page() {
            page.focus_terminal();
        }
    }

    /// Maps a sidebar item back to a session by finding its flat index.
    /// `AdwSidebarItem` carries no payload of its own.
    fn session_id_for_item(
        &self,
        sidebar: &adw::Sidebar,
        item: &adw::SidebarItem,
    ) -> Option<String> {
        let items = sidebar.items();
        let count = items.n_items();

        (0..count)
            .find(|index| {
                items
                    .item(*index)
                    .and_then(|candidate| candidate.downcast::<adw::SidebarItem>().ok())
                    .is_some_and(|candidate| &candidate == item)
            })
            .and_then(|index| self.session_id_at(index as usize))
    }

    /// Whether a row is the placeholder of an empty folder rather than a
    /// session.
    fn is_placeholder(&self, item: &adw::SidebarItem) -> bool {
        self.imp()
            .placeholders
            .borrow()
            .iter()
            .any(|placeholder| placeholder == item)
    }

    /// Rebuilds the sidebar from the stored tree.
    ///
    /// `AdwSidebarItem` has no setters, so rows are rebuilt rather than
    /// updated. With tens of sessions that is far cheaper than the bookkeeping
    /// incremental updates would need.
    fn rebuild_sidebar(&self) {
        let imp = self.imp();
        let layout = imp.store.layout();
        // A session running in the agent counts as running even when this
        // window has no page for it.
        let running: Vec<String> = imp
            .running
            .borrow()
            .iter()
            .cloned()
            .chain(imp.pages.borrow().keys().cloned())
            .collect();

        let previously_selected = self.selected_session_id();

        imp.syncing.set(true);
        imp.sidebar.remove_all();
        imp.placeholders.borrow_mut().clear();

        let mut rows: Vec<Row> = Vec::new();
        let has_folders = !layout.folders.is_empty();

        // The folders a session can be moved to change with every rebuild, so
        // the menus that name them are rebuilt with the rows.
        let destinations = folder_destinations(&layout);
        imp.sidebar
            .set_menu_model(Some(&session_menu(&destinations)));

        for (folder, sessions) in &layout.folders {
            let section = adw::SidebarSection::new();
            section.set_title(Some(&folder.name()));

            if sessions.is_empty() {
                // Nothing to act on but the folder itself, so the menu says only
                // what applies to a folder.
                section.set_menu_model(Some(&folder_menu(folder.id(), None)));

                let item = placeholder_item(&folder.name());
                section.append(item.clone());
                imp.placeholders.borrow_mut().push(item);
                rows.push(Row::Placeholder(folder.id().to_owned()));
            } else {
                section.set_menu_model(Some(&folder_menu(folder.id(), Some(&destinations))));

                for session in sessions {
                    section.append(self.sidebar_item(session, &running));
                    rows.push(Row::Session(session.id().to_owned()));
                }
            }

            imp.sidebar.append(section);
        }

        if !layout.scratch.is_empty() {
            let section = adw::SidebarSection::new();
            if has_folders {
                section.set_title(Some(SCRATCH_TITLE));
            }

            for session in &layout.scratch {
                section.append(self.sidebar_item(session, &running));
                rows.push(Row::Session(session.id().to_owned()));
            }

            imp.sidebar.append(section);
        }

        *imp.rows.borrow_mut() = rows;

        // Keep the selection on the same session across a rebuild.
        let selected = previously_selected.or_else(|| self.running_session_id());
        if let Some(index) = selected.and_then(|id| self.row_index_of(&id)) {
            imp.sidebar.set_selected(index as u32);
        }

        imp.syncing.set(false);
    }

    fn running_session_id(&self) -> Option<String> {
        self.selected_page().map(|page| page.session_id())
    }

    fn sidebar_item(&self, session: &Session, running: &[String]) -> adw::SidebarItem {
        let imp = self.imp();
        let colour = imp.store.resolved_colour(session);
        let is_running = running.iter().any(|id| id == session.id());

        let rang = imp.rang.borrow().contains(session.id());

        let item = adw::SidebarItem::builder()
            .title(session.name())
            .icon_name(session.kind().icon_name())
            .suffix(&accent::row_suffix(colour.as_deref(), is_running, rang))
            .build();

        // What it is running is more use than what it is: "vim" tells you more
        // than "local". The kind is already in the icon.
        let job = imp.foreground.borrow().get(session.id()).cloned();
        let subtitle = match job {
            Some((program, true)) if !program.is_empty() => Some(format!("{program} · root")),
            Some((program, false)) if !program.is_empty() => Some(program),
            _ if session.kind() != SessionKind::Local => Some(session.kind().nick().to_owned()),
            _ => None,
        };

        if let Some(subtitle) = subtitle {
            item.set_subtitle(Some(&subtitle));
        }

        item
    }

    // -- tab view -----------------------------------------------------------

    fn setup_tab_view(&self) {
        let imp = self.imp();

        imp.tab_view.connect_selected_page_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.selection_changed()
        ));

        imp.tab_view.connect_close_page(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |view, page| {
                let Ok(child) = page.child().downcast::<TkPage>() else {
                    return glib::Propagation::Proceed;
                };

                let id = child.session_id();

                if window.needs_close_confirmation(&id) {
                    // AdwTabView's contract: stop the close, then finish it once
                    // the answer is known.
                    glib::spawn_future_local(glib::clone!(
                        #[weak]
                        window,
                        #[strong]
                        view,
                        #[strong]
                        page,
                        async move {
                            let confirmed = window.confirm_close(&id).await;
                            if confirmed {
                                window.finish_closing(&id);
                            }
                            view.close_page_finish(&page, confirmed);
                        }
                    ));

                    return glib::Propagation::Stop;
                }

                window.finish_closing(&id);
                glib::Propagation::Proceed
            }
        ));
    }

    /// Brings the sidebar, the title and the focus into line with the selected
    /// page.
    fn selection_changed(&self) {
        let imp = self.imp();
        if imp.syncing.get() {
            return;
        }

        let Some(page) = self.selected_page() else {
            imp.window_title.set_title("Terminalko");
            self.set_title(Some("Terminalko"));
            return;
        };

        let id = page.session_id();

        imp.syncing.set(true);
        if let Some(index) = self.row_index_of(&id) {
            imp.sidebar.set_selected(index as u32);
        }
        imp.syncing.set(false);

        self.update_title();
        self.clear_attention(&id);
        self.withdraw_exit_notification(&id);
        page.focus_terminal();
    }

    fn update_title(&self) {
        let imp = self.imp();

        let Some(page) = self.selected_page() else {
            return;
        };

        let session = imp.store.session(&page.session_id());
        let name = session.name();

        // The shell's own title first, then where it is, then what it runs: the
        // most specific thing available.
        let subtitle = page
            .shell_title()
            .or_else(|| page.current_directory().map(|path| abbreviate_home(&path)))
            .or_else(|| {
                imp.foreground
                    .borrow()
                    .get(session.id())
                    .map(|(program, _)| program.clone())
                    .filter(|program| !program.is_empty())
            })
            .unwrap_or_default();

        imp.window_title.set_title(&name);
        imp.window_title.set_subtitle(&subtitle);
        self.set_title(Some(&name));
    }

    // -- sessions -----------------------------------------------------------

    /// Selects a session, asking the agent to start it if it is not running.
    fn open_session(&self, id: &str) {
        let imp = self.imp();

        if let Some(page) = imp.pages.borrow().get(id).cloned() {
            let tab_page = imp.tab_view.page(&page);
            imp.tab_view.set_selected_page(&tab_page);
            page.focus_terminal();

            // A page that never held a pty is a start that failed — an agent
            // that was not there, a container that had gone, a session written
            // a moment before. Selecting it again asks once more, rather than
            // handing back the same dead terminal for the rest of the session.
            if !page.has_attached() {
                self.start_and_attach(id);
            }

            return;
        }

        // An id that is not in the tree would otherwise produce a page for a
        // session that does not exist, named "Untitled" and unable to start. Ids
        // arrive from notifications and from other windows, so this is reachable.
        if !self.knows_session(id) {
            self.report("that session no longer exists");
            return;
        }

        let session = imp.store.session(id);
        let page = TkPage::new(&session);
        page.set_accent(imp.store.resolved_colour(&session).as_deref());
        page.apply_session_appearance(&session);

        page.connect_closure(
            "title-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |_page: TkPage| window.update_title()
            ),
        );

        page.connect_closure(
            "bell",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |page: TkPage| window.session_rang(&page)
            ),
        );

        let tab_page = imp.tab_view.append(&page);
        tab_page.set_title(&session.name());
        tab_page.set_icon(Some(&gio::ThemedIcon::new(session.kind().icon_name())));

        imp.pages.borrow_mut().insert(id.to_owned(), page.clone());
        imp.tab_view.set_selected_page(&tab_page);

        self.start_and_attach(id);

        self.rebuild_sidebar();
        page.focus_terminal();
    }

    /// A session rang its bell.
    ///
    /// Marking it is only useful when the user is not already looking at it, so a
    /// session that is both selected and in a focused window is left alone. The
    /// mark is drawn only when `visual-bell` is set; the sound is VTE's own
    /// business.
    fn session_rang(&self, page: &TkPage) {
        if !self.imp().settings.visual_bell() {
            return;
        }

        let id = page.session_id();
        let watching = self.is_active()
            && self
                .selected_page()
                .is_some_and(|selected| selected.session_id() == id);

        if watching {
            return;
        }

        self.imp().rang.borrow_mut().insert(id.clone());

        let tab_page = self
            .imp()
            .pages
            .borrow()
            .get(&id)
            .map(|page| self.imp().tab_view.page(page));
        if let Some(tab_page) = tab_page {
            tab_page.set_needs_attention(true);
        }

        self.rebuild_sidebar();
    }

    /// Takes back a session's notification once the user has looked at it, so a
    /// notification tray does not keep offering something already dealt with.
    fn withdraw_exit_notification(&self, id: &str) {
        if let Some(application) = self.application() {
            application.withdraw_notification(&format!("session-exited-{id}"));
        }
    }

    /// Tells the desktop that a session ended, when the user was not watching it.
    ///
    /// A session ending in front of you needs no notification — the terminal says
    /// so itself. One that ends while the window is unfocused, or while another
    /// session is selected, is exactly what a notification is for. A session
    /// about to be restarted is not worth interrupting anyone over.
    fn notify_exit(&self, id: &str, code: i32, will_restart: bool) {
        if will_restart {
            return;
        }

        let watching = self.is_active()
            && self
                .selected_page()
                .is_some_and(|selected| selected.session_id() == id);
        if watching {
            return;
        }

        let Some(application) = self.application() else {
            return;
        };

        if !notifications_available() {
            return;
        }

        let name = self.store().session(id).name();
        let body = if code == 0 {
            format!("{name} finished")
        } else {
            format!("{name} exited with {code}")
        };

        let notification = gio::Notification::new("Session ended");
        notification.set_body(Some(&body));

        // Clicking it brings the session back up, which is the only thing anyone
        // wants from such a notification.
        notification
            .set_default_action_and_target_value("app.focus-session", Some(&id.to_variant()));

        // Keyed by session, so a session that ends repeatedly replaces its own
        // notification instead of stacking them up.
        application.send_notification(Some(&format!("session-exited-{id}")), &notification);
    }

    /// Presents this window and shows a session, which is what clicking a
    /// notification does.
    pub fn focus_session(&self, id: &str) {
        self.present();
        self.open_session(id);
    }

    /// Whether a session is in the stored tree at all.
    #[must_use]
    fn knows_session(&self, id: &str) -> bool {
        self.imp()
            .store
            .layout()
            .sessions()
            .iter()
            .any(|session| session.id() == id)
    }

    /// Whether this window has a page for a session, so a notification can be
    /// answered by the window already showing it.
    #[must_use]
    pub fn has_session(&self, id: &str) -> bool {
        self.imp().pages.borrow().contains_key(id)
    }

    /// Forgets that a session rang, once the user has looked at it.
    fn clear_attention(&self, id: &str) {
        let had = self.imp().rang.borrow_mut().remove(id);

        let tab_page = self
            .imp()
            .pages
            .borrow()
            .get(id)
            .map(|page| self.imp().tab_view.page(page));
        if let Some(tab_page) = tab_page {
            tab_page.set_needs_attention(false);
        }

        if had {
            self.rebuild_sidebar();
        }
    }

    /// Whether closing this session should ask first: only when something is
    /// actually running in it, it is configured to ask (root sessions always
    /// are), and it would be stopped rather than left running.
    fn needs_close_confirmation(&self, id: &str) -> bool {
        let session = self.store().session(id);

        !session.persistent() && session.confirm_close() && self.imp().running.borrow().contains(id)
    }

    async fn confirm_close(&self, id: &str) -> bool {
        let session = self.store().session(id);
        let name = session.name();

        let body = if session.kind() == terminalko_config::SessionKind::Root {
            format!("“{name}” is running as root. Closing it stops what it is doing.")
        } else {
            format!("Something is still running in “{name}”. Closing it stops that.")
        };

        let dialog = adw::AlertDialog::new(Some(&format!("Close “{name}”?")), Some(&body));
        dialog.add_responses(&[("cancel", "_Cancel"), ("close", "_Close")]);
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        dialog.choose_future(Some(self)).await == "close"
    }

    /// The bookkeeping that happens once a page really is going away.
    fn finish_closing(&self, id: &str) {
        self.release_session(id);
        self.imp().pages.borrow_mut().remove(id);

        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move { window.rebuild_sidebar() }
        ));
    }

    /// Asks the agent to start a session and to hand over its pty.
    ///
    /// Start is harmless when the session is already running — the agent says so
    /// and the attach that follows succeeds anyway.
    fn start_and_attach(&self, id: &str) {
        // The agent reads the session tree from GSettings itself, and a write
        // made here is not visible in another process until the settings backend
        // has committed it. Without this, a session created and opened in one
        // action — every entry in the New menu does exactly that — is "no such
        // session" to the agent.
        self.imp().store.flush();

        self.request(&Request::Start {
            id: id.to_owned(),
            spec: None,
        });
        self.attach_session(id);
    }

    /// Asks the agent for a session's pty, at whatever size its page is now.
    fn attach_session(&self, id: &str) {
        let (columns, rows) = self
            .imp()
            .pages
            .borrow()
            .get(id)
            .map_or((80, 24), TkPage::terminal_size);

        self.request(&Request::Attach {
            id: id.to_owned(),
            columns,
            rows,
        });
    }

    /// Closes a session's page. The session itself keeps running when it is
    /// persistent, and is stopped when it is not.
    fn close_session(&self, id: &str) {
        let page = self.imp().pages.borrow().get(id).cloned();
        if let Some(page) = page {
            let tab_page = self.imp().tab_view.page(&page);
            self.imp().tab_view.close_page(&tab_page);
        }
    }

    /// Lets go of a session, deciding by configuration whether it should keep
    /// running without a window.
    ///
    /// The widget side needs no work: the page's terminal releases the
    /// descriptor when it is destroyed, and VTE cannot be asked to let go of a
    /// pty explicitly without crashing (see `examples/pty_detach.rs`).
    fn release_session(&self, id: &str) {
        let persistent = self.imp().store.session(id).persistent();

        if persistent {
            self.request(&Request::Detach { id: id.to_owned() });
        } else {
            self.request(&Request::Stop { id: id.to_owned() });
        }
    }

    fn release_all_sessions(&self) {
        let ids: Vec<String> = self.imp().pages.borrow().keys().cloned().collect();
        for id in ids {
            self.release_session(&id);
        }
    }

    // -- the agent ----------------------------------------------------------

    fn setup_agent(&self) {
        match AgentLink::connect() {
            Ok(link) => {
                link.on_event(glib::clone!(
                    #[weak(rename_to = window)]
                    self,
                    move |event, descriptor| window.handle_agent_event(event, descriptor)
                ));
                *self.imp().link.borrow_mut() = Some(link);
            }
            Err(error) => {
                glib::g_warning!(
                    "terminalko",
                    "could not reach the session agent at {}: {error}",
                    crate::link::socket_description()
                );
            }
        }
    }

    /// Sends a request, complaining once rather than repeatedly if the agent has
    /// gone.
    fn request(&self, request: &Request) {
        let link = self.imp().link.borrow().clone();

        let Some(link) = link else {
            self.report("there is no session agent to talk to");
            return;
        };

        if let Err(error) = link.send(request) {
            glib::g_warning!("terminalko", "the agent did not take a request: {error}");
        }
    }

    fn handle_agent_event(&self, event: Event, descriptor: Option<OwnedFd>) {
        match event {
            Event::Welcome { .. } => {
                self.request(&Request::ListSessions);
                // What a new session could connect to, for the New menu.
                self.request(&Request::Discover);
            }

            Event::Sessions(sessions) => {
                let running = sessions
                    .iter()
                    .filter(|session| session.state.is_running())
                    .map(|session| session.id.clone())
                    .collect();
                *self.imp().running.borrow_mut() = running;
                self.rebuild_sidebar();
            }

            Event::Attached { id, replay, .. } => {
                let Some(descriptor) = descriptor else {
                    glib::g_warning!("terminalko", "{id} was attached without a descriptor");
                    return;
                };

                let page = self.imp().pages.borrow().get(&id).cloned();
                if let Some(page) = page {
                    if let Err(error) = page.attach_pty(descriptor, &replay) {
                        page.show_notice(&format!("could not take over the terminal: {error}"));
                    }
                    page.focus_terminal();
                }

                self.imp().running.borrow_mut().insert(id);
                self.rebuild_sidebar();
            }

            Event::StateChanged { id, state } => {
                let is_running = matches!(state, State::Running { .. });

                {
                    let mut running = self.imp().running.borrow_mut();
                    if is_running {
                        running.insert(id.clone());
                    } else {
                        running.remove(&id);
                    }
                }

                // A session the agent restarted comes back here: the page is still
                // open and showing a spent terminal, so it asks for the new pty.
                // Only a page that is waiting does this, or the attach that
                // follows opening a session would be sent twice.
                let waiting = self
                    .imp()
                    .pages
                    .borrow()
                    .get(&id)
                    .is_some_and(|page| page.is_awaiting_restart());

                if is_running && waiting {
                    self.attach_session(&id);
                }

                self.rebuild_sidebar();
            }

            Event::Exited {
                id,
                code,
                will_restart,
            } => {
                self.imp().running.borrow_mut().remove(&id);
                self.notify_exit(&id, code, will_restart);

                let page = self.imp().pages.borrow().get(&id).cloned();
                if let Some(page) = page {
                    if will_restart {
                        // Keep the page: the agent is bringing the session back,
                        // and a window that vanished and reappeared would be
                        // worse than one that says what happened. The spent pty
                        // stays attached until the restarted session replaces it.
                        page.expect_restart();
                        page.show_notice(&format!("exited with {code} · restarting"));
                    } else {
                        let tab_page = self.imp().tab_view.page(&page);
                        self.imp().tab_view.close_page(&tab_page);
                    }
                }

                self.rebuild_sidebar();
            }

            Event::Running {
                id,
                program,
                is_root,
            } => {
                let seen = (program, is_root);
                let changed = self
                    .imp()
                    .foreground
                    .borrow_mut()
                    .insert(id.clone(), seen.clone())
                    != Some(seen);

                if changed {
                    self.rebuild_sidebar();
                }

                if self
                    .selected_page()
                    .is_some_and(|page| page.session_id() == id)
                {
                    self.update_title();
                }
            }

            Event::ContainerStopped { id, name, runtime } => {
                // A toast with a button, rather than an error: the obvious next
                // step is to start the container, and the user should not have to
                // find a setting to do it.
                let toast = adw::Toast::new(&format!("{name} is not running ({runtime})"));
                toast.set_button_label(Some("Start"));
                toast.set_action_name(Some("win.container-start"));
                toast.set_action_target_value(Some(&id.to_variant()));
                toast.set_timeout(0);

                self.imp().toasts.add_toast(toast);
            }

            Event::Discovered { hosts, containers } => {
                *self.imp().hosts.borrow_mut() = hosts;
                *self.imp().containers.borrow_mut() = containers
                    .into_iter()
                    .map(|container| (container.runtime, container.name, container.running))
                    .collect();
                self.rebuild_new_menu();
            }

            Event::Error { id, message } => {
                // A session that is already running is the ordinary case when
                // opening one from the sidebar, not a problem worth reporting.
                if message.contains("already running") {
                    return;
                }

                // Both: the page is where the user is looking, and the toast
                // survives switching away from it.
                if let Some(page) = id
                    .as_ref()
                    .and_then(|id| self.imp().pages.borrow().get(id).cloned())
                {
                    // A page with no pty is not coming back by itself, and
                    // selecting the session again now retries: say so, rather
                    // than leaving an empty terminal and no way forward.
                    if page.has_attached() {
                        page.show_notice(&message);
                    } else {
                        page.show_notice(&format!("{message} · select the session again to retry"));
                    }
                }
                self.report(&message);
            }
        }
    }

    /// Opens the session at a sidebar position. Out-of-range positions do
    /// nothing, so Ctrl+9 with three sessions is harmless.
    fn open_nth_session(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };

        // Positions count sessions, not rows: the placeholder of an empty folder
        // is not somewhere `Ctrl+2` can land.
        if let Some(id) = self.session_order().get(index) {
            self.open_session(id);
        }
    }

    /// Moves the selection through the sidebar. Stops at the ends rather than
    /// wrapping, so holding the key cannot cycle past what you were reading.
    fn step_session(&self, delta: isize) {
        let order = self.session_order();
        if order.is_empty() {
            return;
        }

        let current = self
            .selected_session_id()
            .and_then(|id| order.iter().position(|other| *other == id))
            .unwrap_or(0);

        let Some(next) = current.checked_add_signed(delta) else {
            return;
        };

        if let Some(id) = order.get(next) {
            self.open_session(id);
        }
    }

    /// Tells the user something. Anything worth interrupting them for arrives
    /// here, so it goes on screen as well as into the log — a message only in the
    /// journal is a message nobody reads.
    fn report(&self, message: &str) {
        glib::g_message!("terminalko", "{message}");
        self.imp().toasts.add_toast(adw::Toast::new(message));
    }

    // -- actions ------------------------------------------------------------

    fn setup_actions(&self) {
        self.add_action_entries([
            gio::ActionEntry::builder("copy")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.copy();
                    }
                })
                .build(),
            gio::ActionEntry::builder("paste")
                .activate(|window: &Self, _, _| window.paste())
                .build(),
            gio::ActionEntry::builder("select-all")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.select_all();
                    }
                })
                .build(),
            gio::ActionEntry::builder("search")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.start_search();
                    }
                })
                .build(),
            gio::ActionEntry::builder("search-next")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.find_next();
                    }
                })
                .build(),
            gio::ActionEntry::builder("search-previous")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.find_previous();
                    }
                })
                .build(),
            gio::ActionEntry::builder("zoom-in")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.zoom_in();
                    }
                })
                .build(),
            gio::ActionEntry::builder("zoom-out")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.zoom_out();
                    }
                })
                .build(),
            gio::ActionEntry::builder("zoom-reset")
                .activate(|window: &Self, _, _| {
                    if let Some(page) = window.selected_page() {
                        page.zoom_reset();
                    }
                })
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
            gio::ActionEntry::builder("toggle-sidebar")
                .activate(|window: &Self, _, _| {
                    let split_view = &window.imp().split_view;
                    split_view.set_show_sidebar(!split_view.shows_sidebar());
                })
                .build(),
            gio::ActionEntry::builder("session-new")
                .activate(|window: &Self, _, _| window.new_session())
                .build(),
            gio::ActionEntry::builder("session-new-prompt")
                .activate(|window: &Self, _, _| window.prompt_new_session())
                .build(),
            gio::ActionEntry::builder("folder-new")
                .activate(|window: &Self, _, _| window.new_folder())
                .build(),
            // The folder actions carry the folder's id, because the row a menu
            // was opened on says which folder it is and nothing else does.
            gio::ActionEntry::builder("folder-rename")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(id) = parameter.and_then(glib::Variant::str) {
                        window.rename_folder(id);
                    }
                })
                .build(),
            gio::ActionEntry::builder("folder-delete")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(id) = parameter.and_then(glib::Variant::str) {
                        window.delete_folder(id);
                    }
                })
                .build(),
            gio::ActionEntry::builder("folder-new-session")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(id) = parameter.and_then(glib::Variant::str) {
                        window.new_session_in(Some(id));
                    }
                })
                .build(),
            // An empty target means no folder at all, which is Scratch.
            gio::ActionEntry::builder("session-move-to-folder")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    let folder = parameter.and_then(glib::Variant::str).unwrap_or_default();
                    window.move_session_to_folder(folder);
                })
                .build(),
            // Named variants skip the dialog. They exist for scripting and for
            // the smoke test, and are what a future `terminalkoctl` will drive.
            gio::ActionEntry::builder("container-start")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(id) = parameter.and_then(glib::Variant::str) {
                        window.start_container_then_session(id);
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-new-ssh")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(host) = parameter.and_then(glib::Variant::str) {
                        window.create_ssh_session(host);
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-new-container")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(spec) = parameter.and_then(glib::Variant::str) {
                        window.create_container_session(spec);
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-new-root")
                .activate(|window: &Self, _, _| window.create_root_session())
                .build(),
            gio::ActionEntry::builder("session-new-named")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(name) = parameter.and_then(glib::Variant::str) {
                        window.create_session(name);
                    }
                })
                .build(),
            gio::ActionEntry::builder("folder-new-named")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(name) = parameter.and_then(glib::Variant::str) {
                        window.store().create_folder(name);
                        window.rebuild_sidebar();
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-open")
                .activate(|window: &Self, _, _| {
                    if let Some(session) = window.target_session() {
                        window.open_session(session.id());
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-nth")
                .parameter_type(Some(glib::VariantTy::INT32))
                .activate(|window: &Self, _, parameter| {
                    if let Some(index) = parameter.and_then(glib::Variant::get::<i32>) {
                        window.open_nth_session(index);
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-next")
                .activate(|window: &Self, _, _| window.step_session(1))
                .build(),
            gio::ActionEntry::builder("session-previous")
                .activate(|window: &Self, _, _| window.step_session(-1))
                .build(),
            gio::ActionEntry::builder("session-close")
                .activate(|window: &Self, _, _| {
                    if let Some(session) = window.target_session() {
                        window.close_session(session.id());
                    }
                })
                .build(),
            // Closing the top dialog. Escape does this for a user; a script
            // driving the window needs to be able to say it.
            gio::ActionEntry::builder("close-dialog")
                .activate(|window: &Self, _, _| {
                    if let Some(dialog) = window.visible_dialog() {
                        dialog.close();
                    }
                })
                .build(),
            gio::ActionEntry::builder("fullscreen")
                .activate(|window: &Self, _, _| {
                    if window.is_fullscreen() {
                        window.unfullscreen();
                    } else {
                        window.fullscreen();
                    }
                })
                .build(),
            gio::ActionEntry::builder("session-overview")
                .activate(|window: &Self, _, _| {
                    let overview = &window.imp().overview;
                    overview.set_open(!overview.is_open());
                })
                .build(),
            gio::ActionEntry::builder("session-find")
                .activate(|window: &Self, _, _| window.start_session_search())
                .build(),
            gio::ActionEntry::builder("session-edit")
                .activate(|window: &Self, _, _| window.edit_session())
                .build(),
            gio::ActionEntry::builder("session-rename")
                .activate(|window: &Self, _, _| window.rename_session())
                .build(),
            gio::ActionEntry::builder("session-delete")
                .activate(|window: &Self, _, _| window.delete_session())
                .build(),
            gio::ActionEntry::builder("session-move-up")
                .activate(|window: &Self, _, _| window.shift_session(-1))
                .build(),
            gio::ActionEntry::builder("session-move-down")
                .activate(|window: &Self, _, _| window.shift_session(1))
                .build(),
            gio::ActionEntry::builder("session-colour")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    let colour = parameter.and_then(glib::Variant::str).unwrap_or_default();
                    window.set_session_colour(colour);
                })
                .build(),
            gio::ActionEntry::builder("close")
                .activate(|window: &Self, _, _| window.close())
                .build(),
        ]);
    }

    /// Creates a session next to the selection and opens it.
    fn create_session(&self, name: &str) {
        let folder = self
            .selected_session_id()
            .and_then(|id| self.store().folder_of(&id))
            .map(|folder| folder.id().to_owned());

        let session = self.store().create_session(folder.as_deref(), name);
        self.rebuild_sidebar();
        self.open_session(session.id());
    }

    /// In fullscreen the header bar goes away, and comes back when the pointer
    /// reaches the top edge.
    ///
    /// A terminal in fullscreen is being used for its whole screen; a header bar
    /// sitting there is a waste of it. Hiding it outright would strand anyone who
    /// needs the menu, so the top few pixels bring it back.
    fn setup_fullscreen(&self) {
        /// How close to the top edge counts as asking for the header bar.
        const REVEAL_WITHIN: f64 = 4.0;
        /// How far away the pointer must move for it to go again, so that using
        /// the header bar itself does not dismiss it.
        const HIDE_BEYOND: f64 = 48.0;

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _x, y| {
                if !window.is_fullscreen() {
                    return;
                }

                let bars = &window.imp().content_bars;
                if y <= REVEAL_WITHIN {
                    bars.set_reveal_top_bars(true);
                } else if y > HIDE_BEYOND {
                    bars.set_reveal_top_bars(false);
                }
            }
        ));
        self.add_controller(motion);

        self.connect_fullscreened_notify(|window| {
            let fullscreen = window.is_fullscreen();
            let bars = &window.imp().content_bars;

            // Leaving fullscreen must always give the header bar back, whatever
            // the pointer was doing when it happened.
            bars.set_reveal_top_bars(!fullscreen);
        });
    }

    /// Rebuilds the New menu around what the agent found.
    ///
    /// Submenus for ssh and containers appear only when there is something in
    /// them: an empty "Containers" submenu would suggest Terminalko had looked
    /// and found the machine wanting, rather than that podman is not installed.
    fn rebuild_new_menu(&self) {
        let imp = self.imp();
        let menu = gio::Menu::new();

        let first = gio::Menu::new();
        first.append(Some("New _Session"), Some("win.session-new"));
        first.append(Some("New _Named Session…"), Some("win.session-new-prompt"));
        first.append(Some("New _Folder"), Some("win.folder-new"));
        menu.append_section(None, &first);

        let hosts = imp.hosts.borrow();
        if !hosts.is_empty() {
            let submenu = gio::Menu::new();
            for host in hosts.iter() {
                let item = gio::MenuItem::new(Some(host), None);
                item.set_action_and_target_value(
                    Some("win.session-new-ssh"),
                    Some(&host.to_variant()),
                );
                submenu.append_item(&item);
            }
            menu.append_submenu(Some("SSH _Host"), &submenu);
        }

        let containers = imp.containers.borrow();
        if !containers.is_empty() {
            let submenu = gio::Menu::new();
            for (runtime, name, running) in containers.iter() {
                // Say which are not running: entering one starts it only if the
                // session is configured to, and it is better to know beforehand.
                let label = if *running {
                    format!("{name} ({runtime})")
                } else {
                    format!("{name} ({runtime}, stopped)")
                };

                let item = gio::MenuItem::new(Some(&label), None);
                item.set_action_and_target_value(
                    Some("win.session-new-container"),
                    Some(&format!("{runtime}/{name}").to_variant()),
                );
                submenu.append_item(&item);
            }
            menu.append_submenu(Some("_Container"), &submenu);
        }

        let last = gio::Menu::new();
        last.append(Some("New _Root Session"), Some("win.session-new-root"));
        menu.append_section(None, &last);

        imp.new_button.set_menu_model(Some(&menu));
    }

    /// Creates a session beside the selection, without opening it.
    fn add_session(&self, name: &str) -> Session {
        let folder = self
            .selected_session_id()
            .and_then(|id| self.store().folder_of(&id))
            .map(|folder| folder.id().to_owned());

        self.store().create_session(folder.as_deref(), name)
    }

    /// Brings a session's container up, then opens the session.
    ///
    /// The container is started for this attempt only; what the session is
    /// configured to do is left alone, because starting something once is not the
    /// same as asking for it every time.
    fn start_container_then_session(&self, id: &str) {
        // Before StartContainer, not only inside `start_and_attach` below: the
        // agent looks this session up in the configuration for that request too,
        // and it may not have reached it yet. Flushing twice costs nothing — the
        // second one has nothing left to wait for.
        self.imp().store.flush();

        self.request(&Request::StartContainer { id: id.to_owned() });
        self.start_and_attach(id);
    }

    fn create_ssh_session(&self, host: &str) {
        let session = self.add_session(host);
        session.set_kind(SessionKind::Ssh);
        session.set_ssh_host(host);

        self.rebuild_sidebar();
        self.open_session(session.id());
    }

    /// `spec` is `runtime/name`, as the menu built it.
    fn create_container_session(&self, spec: &str) {
        let Some((runtime, name)) = spec.split_once('/') else {
            self.report(&format!("{spec} is not a container"));
            return;
        };

        let session = self.add_session(name);
        session.set_kind(SessionKind::Container);
        session.set_container_runtime(container_runtime(runtime));
        session.set_container_name(name);

        self.rebuild_sidebar();
        self.open_session(session.id());
    }

    /// Root sessions are red by default, because "which terminal am I root in"
    /// should be answerable from across the room.
    fn create_root_session(&self) {
        let session = self.add_session("root");
        session.set_kind(SessionKind::Root);
        session.set_colour(Some("red"));

        self.rebuild_sidebar();
        self.open_session(session.id());
    }

    /// Creates a session and opens it, asking nothing.
    ///
    /// The name comes from the directory the session will start in, because a
    /// dialog between the keystroke and the terminal is the thing this is meant
    /// to remove. The name is not final: `F2` renames, and
    /// `Ctrl+Shift+Alt+T` still asks up front for the times the name matters
    /// more than the keystroke.
    fn new_session(&self) {
        self.new_session_in(None);
    }

    /// The same, in a named folder: what the placeholder row of an empty folder
    /// and the folder menu do. `None` means the folder the selection is in.
    fn new_session_in(&self, folder: Option<&str>) {
        let cwd = self.inheritable_cwd();
        let taken: Vec<String> = self
            .store()
            .layout()
            .sessions()
            .iter()
            .map(Session::name)
            .collect();
        let home = glib::home_dir();
        let name = default_session_name(cwd.as_deref(), home.to_str(), &taken);

        // A new session joins the folder it was asked for, else the folder the
        // selection is in, which is almost always what was meant. The directory
        // is written before the session is opened, so it starts where its name
        // says it is.
        let session = match folder {
            Some(folder) => self.store().create_session(Some(folder), &name),
            None => self.add_session(&name),
        };
        if let Some(cwd) = &cwd {
            session.set_cwd(Some(cwd));
        }

        self.rebuild_sidebar();
        self.open_session(session.id());
    }

    /// Where a new session should start: where the selected session actually is.
    ///
    /// Only a **local** session lends its directory. A path reported by an ssh or
    /// container session names a directory on the other side of the connection,
    /// and dropping a new local session into a root session's directory is not
    /// something to do by default. A shell that reports nothing through OSC 7
    /// simply lends nothing.
    fn inheritable_cwd(&self) -> Option<String> {
        let id = self.selected_session_id()?;
        if self.store().session(&id).kind() != SessionKind::Local {
            return None;
        }

        self.selected_page()?.current_directory()
    }

    /// Creates a session under a name that was typed, the way `Ctrl+Shift+T` used
    /// to before it stopped asking.
    fn prompt_new_session(&self) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Some(name) = window.prompt("New Session", "", "_Create").await else {
                    return;
                };

                window.create_session(&name);
            }
        ));
    }

    fn new_folder(&self) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Some(name) = window.prompt("New Folder", "", "_Create").await else {
                    return;
                };
                window.store().create_folder(&name);
                window.rebuild_sidebar();
            }
        ));
    }

    /// Renames a folder. The id comes from the menu the folder's heading owns,
    /// so this never has to guess which folder was meant.
    fn rename_folder(&self, id: &str) {
        let folder = self.store().folder(id);

        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Some(name) = window
                    .prompt("Rename Folder", &folder.name(), "_Rename")
                    .await
                else {
                    return;
                };

                folder.set_name(&name);
                window.rebuild_sidebar();
            }
        ));
    }

    /// Deletes a folder, asking whether its sessions go with it. The model does
    /// not guess, so neither does this.
    fn delete_folder(&self, id: &str) {
        let store = self.store();
        let folder = store.folder(id);
        let sessions = folder.session_ids();
        let id = id.to_owned();

        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Some(keep) = window
                    .confirm_delete_folder(&folder.name(), &sessions)
                    .await
                else {
                    return;
                };

                // Sessions deleted with the folder are closed first, the way
                // deleting one on its own does: a page whose session no longer
                // exists has nothing behind it.
                if !keep {
                    for session in &sessions {
                        window.close_session(session);
                    }
                }

                window.store().delete_folder(&id, keep);
                window.rebuild_sidebar();
            }
        ));
    }

    /// Moves a session into a folder, or out of every folder when `folder` is
    /// empty. It goes to the end of what it joins.
    fn move_session_to_folder(&self, folder: &str) {
        let Some(session) = self.target_session() else {
            return;
        };

        let folder = (!folder.is_empty()).then_some(folder);
        self.store().move_session(session.id(), folder, usize::MAX);
        self.rebuild_sidebar();
        self.refresh_accents();
    }

    /// Opens the settings for a session. Changes apply as they are made, so the
    /// dialog has nothing to confirm.
    fn edit_session(&self) {
        let Some(session) = self.target_session() else {
            return;
        };

        let editor = crate::editor::TkSessionEditor::new(&session);

        // The sidebar and the open page follow whatever was changed.
        editor.connect_closed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.rebuild_sidebar();
                window.update_title();
                window.refresh_accents();
            }
        ));

        editor.present(Some(self));
    }

    /// Re-applies per-session appearance to open pages, after the editor has
    /// changed something.
    fn refresh_accents(&self) {
        let pages: Vec<(String, TkPage)> = self
            .imp()
            .pages
            .borrow()
            .iter()
            .map(|(id, page)| (id.clone(), page.clone()))
            .collect();

        for (id, page) in pages {
            let session = self.store().session(&id);
            page.set_accent(self.store().resolved_colour(&session).as_deref());
            page.apply_session_appearance(&session);
        }
    }

    fn rename_session(&self) {
        let Some(session) = self.target_session() else {
            return;
        };

        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Some(name) = window
                    .prompt("Rename Session", &session.name(), "_Rename")
                    .await
                else {
                    return;
                };

                session.set_name(&name);
                window.rebuild_sidebar();
                window.update_title();
            }
        ));
    }

    fn delete_session(&self) {
        let Some(session) = self.target_session() else {
            return;
        };

        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let name = session.name();
                if !window.confirm_delete(&name).await {
                    return;
                }

                window.close_session(session.id());
                window.store().delete_session(session.id());
                window.rebuild_sidebar();
            }
        ));
    }

    fn shift_session(&self, delta: isize) {
        let Some(session) = self.target_session() else {
            return;
        };

        if self.store().shift_session(session.id(), delta) {
            self.rebuild_sidebar();
        }
    }

    fn set_session_colour(&self, colour: &str) {
        let Some(session) = self.target_session() else {
            return;
        };

        session.set_colour((!colour.is_empty()).then_some(colour));

        if let Some(page) = self.imp().pages.borrow().get(session.id()) {
            page.set_accent(self.store().resolved_colour(&session).as_deref());
        }

        self.rebuild_sidebar();
    }

    // -- dialogs ------------------------------------------------------------

    async fn prompt(&self, heading: &str, initial: &str, confirm: &str) -> Option<String> {
        let entry = gtk::Entry::builder()
            .text(initial)
            .activates_default(true)
            .build();

        // A name that is already there is a starting point to replace, so it
        // starts selected: typing overwrites it, Enter keeps it.
        entry.select_region(0, -1);

        // Typing belongs in the name, not on the confirm button, so the entry
        // is named as the dialog's focus widget before the dialog is shown.
        let dialog = adw::AlertDialog::builder()
            .heading(heading)
            .extra_child(&entry)
            .focus_widget(&entry)
            .build();

        dialog.add_responses(&[("cancel", "_Cancel"), ("confirm", confirm)]);
        dialog.set_response_appearance("confirm", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("confirm"));
        dialog.set_close_response("cancel");

        if dialog.choose_future(Some(self)).await != "confirm" {
            return None;
        }

        let name = entry.text().trim().to_owned();
        (!name.is_empty()).then_some(name)
    }

    async fn confirm_delete(&self, name: &str) -> bool {
        let dialog = adw::AlertDialog::new(
            Some(&format!("Delete “{name}”?")),
            Some("Its settings are removed. Anything running in it stops."),
        );
        dialog.add_responses(&[("cancel", "_Cancel"), ("delete", "_Delete")]);
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        dialog.choose_future(Some(self)).await == "delete"
    }

    /// Asks what deleting a folder should do with the sessions in it. `Some(true)`
    /// keeps them as unfiled, `Some(false)` deletes them, `None` cancels.
    ///
    /// An empty folder has nothing to decide, so it is a plain confirmation.
    async fn confirm_delete_folder(&self, name: &str, sessions: &[String]) -> Option<bool> {
        let dialog = adw::AlertDialog::new(Some(&format!("Delete folder “{name}”?")), None);

        if sessions.is_empty() {
            dialog.add_responses(&[("cancel", "_Cancel"), ("keep", "_Delete")]);
        } else {
            let count = sessions.len();
            let plural = if count == 1 { "session" } else { "sessions" };
            dialog.set_body(&format!(
                "It holds {count} {plural}. They can be kept, and then appear \
                 under Scratch, or be deleted with the folder."
            ));
            dialog.add_responses(&[
                ("cancel", "_Cancel"),
                ("keep", "_Keep Sessions"),
                ("delete", "Delete _Sessions"),
            ]);
            dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        }

        dialog.set_response_appearance("keep", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        match dialog.choose_future(Some(self)).await.as_str() {
            "keep" => Some(true),
            "delete" => Some(false),
            _ => None,
        }
    }

    /// Pastes, asking first when the clipboard holds something that would run
    /// as more than one command.
    fn paste(&self) {
        let Some(page) = self.selected_page() else {
            return;
        };

        if !self.imp().settings.paste_guard() {
            page.paste();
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
                    page.paste();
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

    // -- window state -------------------------------------------------------

    fn restore_window_state(&self) {
        let state = self.imp().settings.window_state();
        self.set_default_size(state.width, state.height);
        if state.maximised {
            self.maximize();
        }
    }

    fn save_window_state(&self) {
        let imp = self.imp();
        let (width, height) = self.default_size();

        imp.settings.set_window_state(WindowState {
            width,
            height,
            maximised: self.is_maximized(),
        });

        let selected = self.selected_session_id().unwrap_or_default();
        if let Err(error) = imp.settings.inner().set_string("last-selected", &selected) {
            glib::g_warning!("terminalko", "could not save the selected session: {error}");
        }
    }
}

/// The context menu for a session row.
fn session_menu(destinations: &[(String, String)]) -> gio::Menu {
    let menu = gio::Menu::new();

    let section = gio::Menu::new();
    section.append(Some("_Open"), Some("win.session-open"));
    section.append(Some("_Close"), Some("win.session-close"));
    menu.append_section(None, &section);

    let section = gio::Menu::new();
    section.append(Some("_Rename…"), Some("win.session-rename"));
    section.append(Some("_Settings…"), Some("win.session-edit"));
    section.append_submenu(Some("Set _Colour"), &colour_menu());
    section.append_submenu(Some("Move to _Folder"), &move_menu(destinations));
    section.append(Some("Move _Up"), Some("win.session-move-up"));
    section.append(Some("Move _Down"), Some("win.session-move-down"));
    menu.append_section(None, &section);

    let section = gio::Menu::new();
    section.append(Some("_Delete…"), Some("win.session-delete"));
    menu.append_section(None, &section);

    menu
}

/// The context menu for a row in a folder: what a session row offers, plus what
/// the folder itself offers. `destinations` is absent for an empty folder, whose
/// only row is the placeholder — there is no session there to act on.
fn folder_menu(id: &str, destinations: Option<&[(String, String)]>) -> gio::Menu {
    let menu = gio::Menu::new();

    if let Some(destinations) = destinations {
        let sessions = session_menu(destinations);
        for index in 0..sessions.n_items() {
            menu.append_item(&gio::MenuItem::from_model(&sessions, index));
        }
    }

    let section = gio::Menu::new();
    for (label, action) in [
        ("New Session _Here", "win.folder-new-session"),
        ("Rena_me Folder…", "win.folder-rename"),
        ("Delete _Folder…", "win.folder-delete"),
    ] {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(action), Some(&id.to_variant()));
        section.append_item(&item);
    }
    menu.append_section(Some("Folder"), &section);

    menu
}

/// Where a session can be moved: every folder, plus Scratch as the empty id.
fn folder_destinations(layout: &terminalko_config::Layout) -> Vec<(String, String)> {
    layout
        .folders
        .iter()
        .map(|(folder, _)| (folder.id().to_owned(), folder.name()))
        .collect()
}

fn move_menu(destinations: &[(String, String)]) -> gio::Menu {
    let menu = gio::Menu::new();

    let scratch = gio::MenuItem::new(Some(SCRATCH_TITLE), None);
    scratch.set_action_and_target_value(Some("win.session-move-to-folder"), Some(&"".to_variant()));
    menu.append_item(&scratch);

    for (id, name) in destinations {
        let item = gio::MenuItem::new(Some(name), None);
        item.set_action_and_target_value(
            Some("win.session-move-to-folder"),
            Some(&id.to_variant()),
        );
        menu.append_item(&item);
    }

    menu
}

/// The one row an empty folder has, so that the folder is drawn at all — and so
/// that there is something to click to fill it.
fn placeholder_item(folder: &str) -> adw::SidebarItem {
    adw::SidebarItem::builder()
        .title("New Session")
        .icon_name("list-add-symbolic")
        .tooltip(format!("Add a session to “{folder}”"))
        .build()
}

fn colour_menu() -> gio::Menu {
    let menu = gio::Menu::new();

    let none = gio::MenuItem::new(Some("None"), None);
    none.set_action_and_target_value(Some("win.session-colour"), Some(&"".to_variant()));
    menu.append_item(&none);

    for colour in accent::ACCENTS {
        let item = gio::MenuItem::new(Some(colour.name), None);
        item.set_action_and_target_value(
            Some("win.session-colour"),
            Some(&colour.name.to_variant()),
        );
        menu.append_item(&item);
    }

    menu
}

/// Pasted text longer than this is worth confirming even without newlines: it
/// is far more than anyone types deliberately.
const PASTE_GUARD_LENGTH: usize = 1024;

/// Lines of the clipboard shown in the paste confirmation.
const PASTE_PREVIEW_LINES: usize = 10;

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

/// Shortens a path under the home directory to `~/…`, which is how anyone
/// reading a title bar thinks of it.
fn abbreviate_home(path: &str) -> String {
    let Some(home) = std::env::var_os("HOME") else {
        return path.to_owned();
    };

    let home = home.to_string_lossy();
    if home.is_empty() {
        return path.to_owned();
    }

    if path == home {
        return "~".to_owned();
    }

    match path.strip_prefix(&format!("{home}/")) {
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

/// Whether anything on the session bus can show a notification.
///
/// GLib warns loudly when nothing owns `org.freedesktop.Notifications`, and a
/// terminal running on a bare system — or in a test harness on a private bus —
/// should not fill its log with that. Asked once and remembered: a notification
/// daemon appearing later is not worth a round trip per session exit.
fn notifications_available() -> bool {
    use std::cell::OnceCell;

    thread_local! {
        static AVAILABLE: OnceCell<bool> = const { OnceCell::new() };
    }

    AVAILABLE.with(|cached| {
        *cached.get_or_init(|| {
            let Ok(connection) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
            else {
                return false;
            };

            let reply = connection.call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "NameHasOwner",
                Some(&("org.freedesktop.Notifications",).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                1000,
                gio::Cancellable::NONE,
            );

            reply
                .ok()
                .and_then(|value| value.child_value(0).get::<bool>())
                .unwrap_or(false)
        })
    })
}

/// Reads a runtime name as the New menu wrote it. An unknown one falls back
/// rather than refusing, since the menu and the agent could be different builds.
fn container_runtime(nick: &str) -> ContainerRuntime {
    match nick {
        "docker" => ContainerRuntime::Docker,
        "toolbox" => ContainerRuntime::Toolbox,
        "distrobox" => ContainerRuntime::Distrobox,
        _ => ContainerRuntime::Podman,
    }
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

    #[test]
    fn a_path_in_the_home_directory_is_shortened() {
        let home = std::env::var("HOME").expect("a home directory");

        assert_eq!(abbreviate_home(&home), "~");
        assert_eq!(abbreviate_home(&format!("{home}/Projects")), "~/Projects");
        assert_eq!(abbreviate_home("/srv/www"), "/srv/www");
        // A directory that merely starts with the same letters is not inside it.
        assert_eq!(
            abbreviate_home(&format!("{home}-backup")),
            format!("{home}-backup")
        );
    }

    #[test]
    fn runtime_names_from_the_menu_are_understood() {
        assert_eq!(container_runtime("podman"), ContainerRuntime::Podman);
        assert_eq!(container_runtime("docker"), ContainerRuntime::Docker);
        assert_eq!(container_runtime("toolbox"), ContainerRuntime::Toolbox);
        assert_eq!(container_runtime("distrobox"), ContainerRuntime::Distrobox);
    }

    #[test]
    fn an_unknown_runtime_name_falls_back() {
        assert_eq!(container_runtime("rkt"), ContainerRuntime::Podman);
    }
}
