//! The application window: a workspace sidebar beside the tabs of one workspace.
//!
//! The sidebar lists **workspaces**, which are persisted; each owns tabs, which
//! are not. Every workspace gets its own `AdwTabView`, created on its first tab
//! and kept in a `GtkStack`, with its own `AdwTabBar` in a second stack. The
//! single `AdwTabButton` and `AdwTabOverview` are pointed at whichever view is
//! showing. A workspace with no tabs shows an empty page instead. See
//! `docs/spec/workspaces.md`.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use terminalko_config::{WindowState, Workspace, WorkspaceDraft, Workspaces};

use crate::cwd::{abbreviate_home, resolve_cwd};
use crate::page::TkPage;
use crate::workspace_dialog::TkWorkspaceDialog;
use crate::workspace_row::{TkWorkspaceRow, UNNAMED_WORKSPACE};

/// Title of a tab that has neither a title from its shell nor a directory.
const DEFAULT_TAB_TITLE: &str = "Terminal";

/// `ListBox` model item: the id of one workspace and nothing else, so that a
/// row is always built from current settings rather than from a copy.
mod item {
    use std::cell::RefCell;

    use gtk::glib;
    use gtk::subclass::prelude::*;

    mod imp {
        use super::*;

        #[derive(Debug, Default)]
        pub struct TkWorkspaceItem {
            pub id: RefCell<String>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for TkWorkspaceItem {
            const NAME: &'static str = "TkWorkspaceItem";
            type Type = super::TkWorkspaceItem;
            type ParentType = glib::Object;
        }

        impl ObjectImpl for TkWorkspaceItem {}
    }

    glib::wrapper! {
        pub struct TkWorkspaceItem(ObjectSubclass<imp::TkWorkspaceItem>);
    }

    impl TkWorkspaceItem {
        pub fn new(id: &str) -> Self {
            let item: Self = glib::Object::new();
            item.imp().id.replace(id.to_owned());
            item
        }

        pub fn id(&self) -> String {
            self.imp().id.borrow().clone()
        }
    }
}

use item::TkWorkspaceItem;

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
        pub workspace_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub workspace_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub tab_bar_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub tab_button: TemplateChild<adw::TabButton>,
        #[template_child]
        pub overview: TemplateChild<adw::TabOverview>,
        #[template_child]
        pub content_bars: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub window_title: TemplateChild<adw::WindowTitle>,

        pub settings: terminalko_config::Settings,
        pub workspaces: Workspaces,

        /// What `workspace_list` is bound to: one item per workspace, in order.
        pub store: OnceCell<gio::ListStore>,
        /// The tab view of each workspace that has ever had a tab.
        pub views: RefCell<HashMap<String, adw::TabView>>,
        /// The workspace being shown, if there is one.
        pub current: RefCell<Option<String>>,
        /// Workspaces already shown once this run. One that is shown for the
        /// first time gets a tab; one whose tabs were all closed does not get
        /// another behind the user's back.
        pub opened: RefCell<HashSet<String>>,
        /// Workspaces with a tab that rang while the user was elsewhere.
        pub attention: RefCell<HashSet<String>>,
        /// Each workspace's settings and the handler watching them, so a rename
        /// or recolour shows at once.
        pub watched: RefCell<HashMap<String, (gio::Settings, glib::SignalHandlerId)>>,
        /// Set while the list selection is being brought into line with
        /// `current`, so that the list does not select the workspace back.
        pub syncing: Cell<bool>,
        /// Set once the user has agreed to close with programs running.
        pub close_confirmed: Cell<bool>,
        /// Set while a workspace being removed closes its tabs: the user has
        /// already agreed to that, so a busy tab must not ask again.
        pub force_close: Cell<bool>,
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
            obj.setup_row_menu();
            obj.setup_content();
            obj.setup_fullscreen();
            obj.restore_window_state();
            obj.load_workspaces();
        }
    }

    impl WidgetImpl for TkWindow {}

    impl WindowImpl for TkWindow {
        fn close_request(&self) -> glib::Propagation {
            let window = self.obj().clone();

            if !self.close_confirmed.get() {
                let busy = window.busy_tabs();
                if busy > 0 {
                    glib::spawn_future_local(async move {
                        let plural = if busy == 1 { "tab has" } else { "tabs have" };
                        let body = format!(
                            "{busy} {plural} a program still running. Closing the window stops it."
                        );
                        if window.confirm("Close Terminalko?", &body, "_Close").await {
                            window.imp().close_confirmed.set(true);
                            window.close();
                        }
                    });
                    return glib::Propagation::Stop;
                }
            }

            window.save_window_state();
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

    fn workspaces(&self) -> &Workspaces {
        &self.imp().workspaces
    }

    fn store(&self) -> &gio::ListStore {
        self.imp()
            .store
            .get()
            .expect("the store is created before anything reads it")
    }

    fn current_id(&self) -> Option<String> {
        self.imp().current.borrow().clone()
    }

    fn view(&self, id: &str) -> Option<adw::TabView> {
        self.imp().views.borrow().get(id).cloned()
    }

    fn current_view(&self) -> Option<adw::TabView> {
        self.view(&self.current_id()?)
    }

    /// The page of the selected tab of the workspace being shown.
    fn selected_page(&self) -> Option<TkPage> {
        self.current_view()?
            .selected_page()?
            .child()
            .downcast::<TkPage>()
            .ok()
    }

    /// The workspace a command applies to. An empty id, which is what a
    /// shortcut passes, means the one being shown.
    fn target_workspace(&self, id: &str) -> Option<String> {
        if id.is_empty() {
            self.current_id()
        } else {
            Some(id.to_owned())
        }
    }

    fn has_tabs(&self, id: &str) -> bool {
        self.view(id).is_some_and(|view| view.n_pages() > 0)
    }

    /// How many tabs, in any workspace, have a program running besides their
    /// shell.
    fn busy_tabs(&self) -> usize {
        self.imp()
            .views
            .borrow()
            .values()
            .map(|view| {
                (0..view.n_pages())
                    .filter(|index| {
                        view.nth_page(*index)
                            .child()
                            .downcast_ref::<TkPage>()
                            .is_some_and(TkPage::is_busy)
                    })
                    .count()
            })
            .sum()
    }

    // -- startup ------------------------------------------------------------

    /// Makes sure there is a workspace, then shows the one used last time.
    fn load_workspaces(&self) {
        let workspaces = self.workspaces();

        if workspaces.ids().is_empty() {
            workspaces.create(&WorkspaceDraft {
                name: "Home".to_owned(),
                description: String::new(),
                cwd: String::new(),
                colour: "blue".to_owned(),
            });
        }

        self.workspaces_changed();

        workspaces.connect_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move || window.workspaces_changed()
        ));

        let ids = workspaces.ids();
        let first = workspaces
            .last_selected()
            .filter(|last| ids.contains(last))
            .or_else(|| ids.first().cloned());

        if let Some(id) = first {
            self.select_workspace(&id);
        }
    }

    // -- sidebar ------------------------------------------------------------

    fn setup_sidebar(&self) {
        let imp = self.imp();

        let store = gio::ListStore::new::<TkWorkspaceItem>();
        imp.workspace_list.bind_model(
            Some(&store),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or_else]
                || gtk::Label::new(None).upcast(),
                move |item| window.workspace_row(item)
            ),
        );
        imp.store.set(store).expect("the sidebar is set up once");

        imp.workspace_list.connect_row_selected(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, row| {
                if window.imp().syncing.get() {
                    return;
                }
                let id = row.and_then(|row| window.id_at(row.index()));
                if let Some(id) = id {
                    window.select_workspace(&id);
                }
            }
        ));

        // A collapsed sidebar covers the terminal, so choosing something in it
        // is also asking it to get out of the way.
        imp.workspace_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _| {
                let split_view = &window.imp().split_view;
                if split_view.is_collapsed() {
                    split_view.set_show_sidebar(false);
                }
            }
        ));

        imp.settings
            .inner()
            .bind("sidebar-visible", &*imp.split_view, "show-sidebar")
            .build();
    }

    fn workspace_row(&self, item: &glib::Object) -> gtk::Widget {
        let workspace = item
            .downcast_ref::<TkWorkspaceItem>()
            .and_then(|item| self.workspaces().get(&item.id()));

        let Some(workspace) = workspace else {
            return gtk::ListBoxRow::new().upcast();
        };

        let row = TkWorkspaceRow::new(&workspace);
        row.set_attention(self.imp().attention.borrow().contains(workspace.id()));
        row.upcast()
    }

    /// The row showing a workspace.
    fn row_of(&self, id: &str) -> Option<TkWorkspaceRow> {
        let position = self
            .workspaces()
            .ids()
            .iter()
            .position(|other| other == id)?;
        self.imp()
            .workspace_list
            .row_at_index(i32::try_from(position).ok()?)
            .and_downcast::<TkWorkspaceRow>()
    }

    /// Shows the attention mark on a workspace's row as the window's set says.
    fn show_attention(&self, id: &str) {
        let marked = self.imp().attention.borrow().contains(id);
        if let Some(row) = self.row_of(id) {
            row.set_attention(marked);
        }
    }

    /// The workspace on a sidebar row.
    fn id_at(&self, index: i32) -> Option<String> {
        let index = u32::try_from(index).ok()?;
        self.store()
            .item(index)?
            .downcast::<TkWorkspaceItem>()
            .ok()
            .map(|item| item.id())
    }

    /// Runs `change` with the list's own selection signal muted.
    fn while_syncing(&self, change: impl FnOnce()) {
        let syncing = &self.imp().syncing;
        let before = syncing.replace(true);
        change();
        syncing.set(before);
    }

    /// Rebuilds the rows from the stored order and keeps the selection on the
    /// workspace being shown.
    fn refill_store(&self) {
        let items: Vec<TkWorkspaceItem> = self
            .workspaces()
            .ids()
            .iter()
            .map(|id| TkWorkspaceItem::new(id))
            .collect();

        self.while_syncing(|| {
            let store = self.store();
            store.splice(0, store.n_items(), &items);
            self.sync_list_selection();
        });
    }

    fn sync_list_selection(&self) {
        let list = &self.imp().workspace_list;
        let position = self.current_id().and_then(|current| {
            let ids = self.workspaces().ids();
            ids.iter().position(|id| *id == current)
        });

        match position.and_then(|position| list.row_at_index(i32::try_from(position).ok()?)) {
            Some(row) => list.select_row(Some(&row)),
            None => list.unselect_all(),
        }
    }

    /// Reacts to the list of workspaces changing: a workspace was added,
    /// removed or moved.
    fn workspaces_changed(&self) {
        self.sync_watchers();
        self.refill_store();

        let ids = self.workspaces().ids();
        let gone = self
            .current_id()
            .is_none_or(|current| !ids.contains(&current));
        if gone {
            match ids.first() {
                Some(id) => self.select_workspace(id),
                None => self.show_nothing(),
            }
        }

        self.update_move_actions();
        self.update_new_tab_action();
    }

    /// Watches each workspace's own settings, and stops watching the ones that
    /// went away.
    fn sync_watchers(&self) {
        let imp = self.imp();
        let ids = self.workspaces().ids();

        let mut watched = imp.watched.borrow_mut();

        let gone: Vec<String> = watched
            .keys()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        for id in gone {
            if let Some((settings, handler)) = watched.remove(&id) {
                settings.disconnect(handler);
            }
        }

        for id in ids {
            if watched.contains_key(&id) {
                continue;
            }
            let Some(workspace) = self.workspaces().get(&id) else {
                continue;
            };
            let settings = workspace.settings().clone();
            let handler = settings.connect_changed(
                None,
                glib::clone!(
                    #[weak(rename_to = window)]
                    self,
                    #[strong]
                    id,
                    move |_, key| window.workspace_changed(&id, key)
                ),
            );
            watched.insert(id, (settings, handler));
        }
    }

    /// One of a workspace's own settings changed.
    fn workspace_changed(&self, id: &str, key: &str) {
        if key == "colour" {
            if let (Some(view), Some(workspace)) = (self.view(id), self.workspaces().get(id)) {
                let colour = workspace.colour();
                for index in 0..view.n_pages() {
                    if let Ok(page) = view.nth_page(index).child().downcast::<TkPage>() {
                        page.set_accent(Some(&colour));
                    }
                }
            }
        }

        if self.current_id().as_deref() == Some(id) {
            self.update_title();
        }
    }

    /// Enables the move actions only where moving the workspace being shown does
    /// something.
    fn update_move_actions(&self) {
        self.set_move_actions_for(self.current_id().as_deref());
    }

    /// Enables the move actions for one workspace. A context menu points them at
    /// the row it was opened on, which need not be the one being shown.
    fn set_move_actions_for(&self, id: Option<&str>) {
        for (name, delta) in [("workspace-move-up", -1), ("workspace-move-down", 1)] {
            let movable = id.is_some_and(|id| self.workspaces().can_shift(id, delta));
            self.set_action_enabled(name, movable);
        }
    }

    /// A tab needs a workspace to live in.
    fn update_new_tab_action(&self) {
        let any = !self.workspaces().ids().is_empty();
        self.set_action_enabled("workspace-new-tab", any);
    }

    fn set_action_enabled(&self, name: &str, enabled: bool) {
        if let Some(action) = self.lookup_action(name).and_downcast::<gio::SimpleAction>() {
            action.set_enabled(enabled);
        }
    }

    // -- showing a workspace ------------------------------------------------

    /// Selects a workspace; the first time this run, with no tabs yet, that also
    /// opens one.
    fn select_workspace(&self, id: &str) {
        if self.workspaces().get(id).is_none() {
            self.report("that workspace no longer exists");
            return;
        }

        let first_visit = self.imp().opened.borrow_mut().insert(id.to_owned());
        self.show_workspace(id);

        if first_visit && !self.has_tabs(id) {
            self.new_tab(id);
        }
    }

    /// Brings the sidebar, the bars and the title into line with `id`.
    ///
    /// The overview is closed first: pointing it at another view while it is open
    /// leaves it showing tabs that are no longer on screen.
    fn show_workspace(&self, id: &str) {
        self.imp().overview.set_open(false);
        self.imp().current.replace(Some(id.to_owned()));

        self.while_syncing(|| self.sync_list_selection());
        self.refresh_view();
        self.clear_attention(id);
        self.update_title();
        self.update_move_actions();

        if let Some(page) = self.selected_page() {
            page.focus_terminal();
        }
    }

    /// The state with no workspace at all.
    fn show_nothing(&self) {
        self.imp().overview.set_open(false);
        self.imp().current.replace(None);
        self.while_syncing(|| self.sync_list_selection());
        self.refresh_view();
        self.update_title();
        self.update_move_actions();
    }

    /// Shows the current workspace's tabs, or the page saying it has none, and
    /// points the tab bar, the tab button and the overview at the same view.
    fn refresh_view(&self) {
        let imp = self.imp();
        let current = self.current_id();

        let showing = current
            .as_deref()
            .and_then(|id| self.view(id))
            .filter(|view| view.n_pages() > 0);

        if let (Some(view), Some(id)) = (&showing, &current) {
            imp.workspace_stack.set_visible_child_name(id);
            imp.tab_bar_stack.set_visible_child_name(id);
            // Setting the view a widget already has makes it drop and rebuild
            // its tabs, so only a real change is passed on.
            if imp.tab_button.view().as_ref() != Some(view) {
                imp.tab_button.set_view(Some(view));
            }
            if imp.overview.view().as_ref() != Some(view) {
                imp.overview.set_view(Some(view));
            }
        } else {
            imp.overview.set_open(false);
            imp.workspace_stack
                .set_visible_child_name(if current.is_some() {
                    "empty-workspace"
                } else {
                    "no-workspaces"
                });
            imp.tab_bar_stack.set_visible_child_name("none");
            if imp.tab_button.view().is_some() {
                imp.tab_button.set_view(None);
            }
            if imp.overview.view().is_some() {
                imp.overview.set_view(None);
            }
        }
    }

    fn update_title(&self) {
        let imp = self.imp();

        let Some(workspace) = self.current_id().and_then(|id| self.workspaces().get(&id)) else {
            imp.window_title.set_title("Terminalko");
            imp.window_title.set_subtitle("");
            self.set_title(Some("Terminalko"));
            return;
        };

        let name = workspace.name();
        let name = if name.is_empty() {
            UNNAMED_WORKSPACE
        } else {
            &name
        };

        let subtitle = self
            .selected_page()
            .and_then(|page| page.current_directory())
            .map(|path| abbreviate_home(&path))
            .unwrap_or_default();

        imp.window_title.set_title(name);
        imp.window_title.set_subtitle(&subtitle);
        self.set_title(Some(name));
    }

    // -- tabs ---------------------------------------------------------------

    fn setup_content(&self) {
        let imp = self.imp();

        // The overview's own new-tab button asks for a tab in the workspace it
        // is showing. It is only ever open while a view is set, which means
        // while a workspace is selected.
        imp.overview.connect_create_tab(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or_panic]
            move |_| window
                .new_tab("")
                .expect("the overview is only open while a workspace is selected")
        ));

        // Looking at a tab is what clears its mark, and coming back to the window
        // counts as looking at the one that was already showing.
        self.connect_is_active_notify(|window| {
            if window.is_active() {
                window.selection_changed();
            }
        });
    }

    /// Returns the tab view of a workspace, creating it with the first tab.
    fn ensure_view(&self, id: &str) -> adw::TabView {
        if let Some(view) = self.view(id) {
            return view;
        }

        let id = id.to_owned();
        let view = adw::TabView::new();

        view.connect_selected_page_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            id,
            move |_| {
                if window.current_id().as_deref() == Some(id.as_str()) {
                    window.selection_changed();
                }
            }
        ));

        // The first tab of a workspace swaps its empty page for the view, and the
        // last one swaps it back.
        view.connect_n_pages_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            id,
            move |_| {
                if window.current_id().as_deref() == Some(id.as_str()) {
                    window.refresh_view();
                    window.update_title();
                }
            }
        ));

        view.connect_close_page(|view, tab_page| {
            let busy = tab_page
                .child()
                .downcast_ref::<TkPage>()
                .is_some_and(TkPage::is_busy);
            if !busy {
                return glib::Propagation::Proceed;
            }

            // AdwTabView's contract: stop the close, then finish it once the
            // answer is known.
            if let Some(window) = view.root().and_downcast::<TkWindow>() {
                if window.imp().force_close.get() {
                    return glib::Propagation::Proceed;
                }

                let view = view.clone();
                let tab_page = tab_page.clone();
                glib::spawn_future_local(async move {
                    let confirmed = window
                        .confirm(
                            "Close this tab?",
                            "A program is still running in it. Closing the tab stops it.",
                            "_Close",
                        )
                        .await;
                    view.close_page_finish(&tab_page, confirmed);
                });
                return glib::Propagation::Stop;
            }

            glib::Propagation::Proceed
        });

        // Each workspace has its own bar, bound once: pointing one shared bar at
        // another view while pages come and go leaves it drawing stale tabs.
        let bar = adw::TabBar::builder().view(&view).autohide(false).build();
        self.imp().tab_bar_stack.add_named(&bar, Some(&id));
        self.imp().workspace_stack.add_named(&view, Some(&id));
        self.imp().views.borrow_mut().insert(id, view.clone());
        view
    }

    /// Opens a tab in a workspace (the current one for an empty id), selects it,
    /// and shows that workspace.
    fn new_tab(&self, target: &str) -> Option<adw::TabPage> {
        let id = self.target_workspace(target)?;
        let Some(workspace) = self.workspaces().get(&id) else {
            self.report("that workspace no longer exists");
            return None;
        };

        let imp = self.imp();
        let view = self.ensure_view(&id);
        imp.opened.borrow_mut().insert(id.clone());

        let (cwd, fell_back) = resolve_cwd(&workspace.cwd(), &glib::home_dir());

        let page = TkPage::new(&id, &cwd.to_string_lossy());
        page.set_accent(Some(&workspace.colour()));
        self.connect_page(&page);

        let tab_page = view.append(&page);
        tab_page.set_title(DEFAULT_TAB_TITLE);
        view.set_selected_page(&tab_page);

        if self.current_id().as_deref() != Some(id.as_str()) {
            self.show_workspace(&id);
        }

        page.spawn();
        page.focus_terminal();

        if fell_back {
            imp.toasts
                .add_toast(adw::Toast::new("Directory not found, opened in home"));
        }

        Some(tab_page)
    }

    fn connect_page(&self, page: &TkPage) {
        page.connect_closure(
            "title-changed",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |page: TkPage| window.page_title_changed(&page)
            ),
        );

        page.connect_closure(
            "bell",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |page: TkPage| window.page_rang(&page)
            ),
        );

        // A shell that ends takes its tab with it, without asking: there is
        // nothing left to lose.
        page.connect_closure(
            "exited",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |page: TkPage, _status: i32| window.close_tab_of(&page)
            ),
        );
    }

    fn close_tab_of(&self, page: &TkPage) {
        if let Some(view) = self.view(&page.workspace_id()) {
            view.close_page(&view.page(page));
        }
    }

    fn page_title_changed(&self, page: &TkPage) {
        let id = page.workspace_id();
        if let Some(view) = self.view(&id) {
            view.page(page).set_title(&tab_title(
                page.shell_title().as_deref(),
                page.current_directory().as_deref(),
            ));
        }

        if self.selected_page().as_ref() == Some(page) {
            self.update_title();
        }
    }

    /// The selected tab of the current workspace changed, or was looked at again.
    fn selection_changed(&self) {
        self.update_title();
        if let Some(id) = self.current_id() {
            self.clear_attention(&id);
        }
        if let Some(page) = self.selected_page() {
            page.focus_terminal();
        }
    }

    /// A tab rang its bell.
    ///
    /// Marking it is only useful when the user is not already looking at it, so a
    /// tab that is selected, in the workspace being shown, in a focused window is
    /// left alone. The mark is drawn only when `visual-bell` is set; the sound is
    /// VTE's own business.
    fn page_rang(&self, page: &TkPage) {
        if !self.imp().settings.visual_bell() {
            return;
        }

        let id = page.workspace_id();
        let Some(view) = self.view(&id) else {
            return;
        };
        let tab_page = view.page(page);

        let watching = self.is_active()
            && self.current_id().as_deref() == Some(id.as_str())
            && view.selected_page().as_ref() == Some(&tab_page);
        if watching {
            return;
        }

        tab_page.set_needs_attention(true);
        let newly = self.imp().attention.borrow_mut().insert(id.clone());
        if newly {
            self.show_attention(&id);
        }
    }

    /// Clears the mark of the tab being looked at, and of the workspace once none
    /// of its tabs is marked any more.
    fn clear_attention(&self, id: &str) {
        let Some(view) = self.view(id) else {
            return;
        };

        if let Some(selected) = view.selected_page() {
            selected.set_needs_attention(false);
        }

        let marked = (0..view.n_pages()).any(|index| view.nth_page(index).needs_attention());
        if !marked && self.imp().attention.borrow_mut().remove(id) {
            self.show_attention(id);
        }
    }

    fn open_nth_workspace(&self, index: i32) {
        let ids = self.workspaces().ids();
        if let Some(id) = usize::try_from(index).ok().and_then(|index| ids.get(index)) {
            self.select_workspace(id);
        }
    }

    /// Moves the selection by `delta` workspaces, stopping at the ends.
    fn step_workspace(&self, delta: isize) {
        let ids = self.workspaces().ids();
        let Some(current) = self
            .current_id()
            .and_then(|current| ids.iter().position(|id| *id == current))
        else {
            return;
        };

        if let Some(id) = current
            .checked_add_signed(delta)
            .and_then(|next| ids.get(next))
        {
            self.select_workspace(id);
        }
    }

    fn shift_workspace(&self, target: &str, delta: i32) {
        if let Some(id) = self.target_workspace(target) {
            self.workspaces().shift(&id, delta);
        }
    }

    fn report(&self, message: &str) {
        glib::g_message!("terminalko", "{message}");
        self.imp().toasts.add_toast(adw::Toast::new(message));
    }

    // -- managing workspaces ------------------------------------------------

    fn new_workspace_dialog(&self) {
        let colours: Vec<String> = self
            .workspaces()
            .all()
            .iter()
            .map(Workspace::colour)
            .collect();

        TkWorkspaceDialog::create(
            &colours,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |draft| window.create_workspace(&draft)
            ),
        )
        .present(Some(self));
    }

    /// Stores a workspace and shows it. Showing a workspace for the first time
    /// is what opens its first tab.
    fn create_workspace(&self, draft: &WorkspaceDraft) {
        let workspace = self.workspaces().create(draft);
        self.select_workspace(workspace.id());
    }

    fn edit_workspace_dialog(&self, target: &str) {
        let Some(workspace) = self
            .target_workspace(target)
            .and_then(|id| self.workspaces().get(&id))
        else {
            return;
        };

        let id = workspace.id().to_owned();
        TkWorkspaceDialog::edit(
            &workspace,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |draft| {
                    window.workspaces().update(&id, &draft);
                }
            ),
        )
        .present(Some(self));
    }

    /// Asks, then removes a workspace together with its tabs.
    async fn remove_workspace(&self, target: &str) {
        let Some(workspace) = self
            .target_workspace(target)
            .and_then(|id| self.workspaces().get(&id))
        else {
            return;
        };
        let id = workspace.id().to_owned();

        let (tabs, busy) = self.tab_counts(&id);
        let name = workspace.name();
        let name = if name.is_empty() {
            UNNAMED_WORKSPACE
        } else {
            &name
        };

        let mut body = match tabs {
            0 => "No tabs are open in it.".to_owned(),
            1 => "Its open tab will be closed.".to_owned(),
            tabs => format!("Its {tabs} open tabs will be closed."),
        };
        match busy {
            0 => {}
            1 => body.push_str(" A program is still running in it."),
            busy => body.push_str(&format!(" Programs are still running in {busy} of them.")),
        }

        let heading = format!("Remove \u{201c}{name}\u{201d}?");
        if self.confirm(&heading, &body, "_Remove").await {
            self.drop_workspace(&id);
        }
    }

    /// How many tabs a workspace has open, and how many of those are busy.
    fn tab_counts(&self, id: &str) -> (i32, usize) {
        let Some(view) = self.view(id) else {
            return (0, 0);
        };

        let busy = (0..view.n_pages())
            .filter(|index| {
                view.nth_page(*index)
                    .child()
                    .downcast_ref::<TkPage>()
                    .is_some_and(TkPage::is_busy)
            })
            .count();

        (view.n_pages(), busy)
    }

    /// Removes a workspace whose removal was already agreed to.
    ///
    /// Another workspace is shown first, so that closing the tabs and taking the
    /// view out of the stack never happen to the one on screen. Whatever the
    /// window kept for the workspace goes with it; the settings watcher and the
    /// row are cleaned up by the list changing.
    fn drop_workspace(&self, id: &str) {
        let imp = self.imp();
        let ids = self.workspaces().ids();
        let Some(position) = ids.iter().position(|other| other == id) else {
            return;
        };

        if self.current_id().as_deref() == Some(id) {
            let neighbour = ids
                .get(position + 1)
                .or_else(|| position.checked_sub(1).and_then(|before| ids.get(before)));
            match neighbour {
                Some(next) => self.select_workspace(next),
                None => self.show_nothing(),
            }
        }

        let view = imp.views.borrow_mut().remove(id);
        if let Some(view) = view {
            imp.force_close.set(true);
            for index in (0..view.n_pages()).rev() {
                view.close_page(&view.nth_page(index));
            }
            imp.force_close.set(false);

            imp.workspace_stack.remove(&view);
            if let Some(bar) = imp.tab_bar_stack.child_by_name(id) {
                imp.tab_bar_stack.remove(&bar);
            }
        }
        imp.opened.borrow_mut().remove(id);
        imp.attention.borrow_mut().remove(id);

        self.workspaces().remove(id);
    }

    // -- context menu -------------------------------------------------------

    /// Opens a workspace's menu on the sidebar: from a right click, or from the
    /// keyboard.
    fn setup_row_menu(&self) {
        let list = &*self.imp().workspace_list;

        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            list,
            move |gesture, _, x, y| {
                #[allow(clippy::cast_possible_truncation)]
                if let Some(row) = list.row_at_y(y as i32) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    window.popup_row_menu(&row, Some((x, y)));
                }
            }
        ));
        list.add_controller(click);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            list,
            #[upgrade_or_else]
            || glib::Propagation::Proceed,
            move |_, key, _, state| {
                let asked = key == gdk::Key::Menu
                    || (key == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK));
                let row = list
                    .focus_child()
                    .and_downcast::<gtk::ListBoxRow>()
                    .or_else(|| list.selected_row());

                match row {
                    Some(row) if asked => {
                        window.popup_row_menu(&row, None);
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            }
        ));
        list.add_controller(keys);
    }

    /// Shows the menu of the workspace on `row`, at a point of the list or, with
    /// none, along the row.
    ///
    /// Every item carries the workspace's id: the menu was opened on this row,
    /// and the selection may be on another. The popover hangs off the list, which
    /// lives as long as the window, rather than off a row that a change to the
    /// list would destroy under it.
    #[allow(clippy::cast_possible_truncation)]
    fn popup_row_menu(&self, row: &gtk::ListBoxRow, point: Option<(f64, f64)>) {
        let Some(id) = row
            .downcast_ref::<TkWorkspaceRow>()
            .map(TkWorkspaceRow::workspace_id)
        else {
            return;
        };
        let list = &*self.imp().workspace_list;

        let area = match point {
            Some((x, y)) => gdk::Rectangle::new(x as i32, y as i32, 1, 1),
            None => row.compute_bounds(list).map_or_else(
                || gdk::Rectangle::new(0, 0, 1, 1),
                |bounds| {
                    gdk::Rectangle::new(
                        bounds.x() as i32,
                        bounds.y() as i32,
                        bounds.width() as i32,
                        bounds.height() as i32,
                    )
                },
            ),
        };

        self.set_move_actions_for(Some(&id));

        let popover = gtk::PopoverMenu::from_model(Some(&row_menu(&id)));
        popover.set_parent(list);
        popover.set_pointing_to(Some(&area));
        popover.set_has_arrow(false);
        popover.set_halign(if point.is_some() {
            gtk::Align::Start
        } else {
            gtk::Align::Center
        });

        popover.connect_closed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |popover| {
                window.update_move_actions();

                // A menu item is activated after its popover closes; unparenting
                // right here would take the action down with it.
                let popover = popover.clone();
                glib::idle_add_local_once(move || popover.unparent());
            }
        ));

        // Shown from an idle, once the popover has had a frame to resolve its
        // style: popped up at once, its surface is sized from a first measure
        // that is shorter than the final one, and the last items need scrolling to.
        glib::idle_add_local_once(move || popover.popup());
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
            // The workspace actions take the workspace's id, because the row a
            // menu was opened on says which one it is and the selection may say
            // something else. An empty id means the one being shown.
            gio::ActionEntry::builder("workspace-select")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    if let Some(id) = window.target_workspace(string_param(parameter)) {
                        window.select_workspace(&id);
                    }
                })
                .build(),
            gio::ActionEntry::builder("workspace-new")
                .activate(|window: &Self, _, _| window.new_workspace_dialog())
                .build(),
            // The dialog's result without the dialog, for anything that drives
            // the window from outside.
            gio::ActionEntry::builder("workspace-create")
                .parameter_type(Some(glib::VariantTy::new("(ssss)").expect("a valid type")))
                .activate(|window: &Self, _, parameter| {
                    if let Some((name, description, cwd, colour)) =
                        parameter.and_then(glib::Variant::get::<(String, String, String, String)>)
                    {
                        window.create_workspace(&WorkspaceDraft {
                            name,
                            description,
                            cwd,
                            colour,
                        });
                    }
                })
                .build(),
            gio::ActionEntry::builder("workspace-edit")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    window.edit_workspace_dialog(string_param(parameter));
                })
                .build(),
            gio::ActionEntry::builder("workspace-remove")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    let window = window.clone();
                    let target = string_param(parameter).to_owned();
                    glib::spawn_future_local(async move {
                        window.remove_workspace(&target).await;
                    });
                })
                .build(),
            gio::ActionEntry::builder("workspace-new-tab")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    window.new_tab(string_param(parameter));
                })
                .build(),
            gio::ActionEntry::builder("workspace-move-up")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    window.shift_workspace(string_param(parameter), -1);
                })
                .build(),
            gio::ActionEntry::builder("workspace-move-down")
                .parameter_type(Some(glib::VariantTy::STRING))
                .activate(|window: &Self, _, parameter| {
                    window.shift_workspace(string_param(parameter), 1);
                })
                .build(),
            gio::ActionEntry::builder("workspace-nth")
                .parameter_type(Some(glib::VariantTy::INT32))
                .activate(|window: &Self, _, parameter| {
                    if let Some(index) = parameter.and_then(glib::Variant::get::<i32>) {
                        window.open_nth_workspace(index);
                    }
                })
                .build(),
            gio::ActionEntry::builder("workspace-next")
                .activate(|window: &Self, _, _| window.step_workspace(1))
                .build(),
            gio::ActionEntry::builder("workspace-previous")
                .activate(|window: &Self, _, _| window.step_workspace(-1))
                .build(),
            gio::ActionEntry::builder("tab-close")
                .activate(|window: &Self, _, _| {
                    if let Some(view) = window.current_view()
                        && let Some(tab_page) = view.selected_page()
                    {
                        view.close_page(&tab_page);
                    }
                })
                .build(),
            gio::ActionEntry::builder("tab-overview")
                .activate(|window: &Self, _, _| {
                    let overview = &window.imp().overview;
                    if overview.is_open() {
                        overview.set_open(false);
                    } else if overview.view().is_some() {
                        overview.set_open(true);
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
        ]);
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

    // -- dialogs ------------------------------------------------------------

    /// Asks before something destructive. `accept` is the label of the button
    /// that goes ahead; cancelling is the default.
    async fn confirm(&self, heading: &str, body: &str, accept: &str) -> bool {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_responses(&[("cancel", "_Cancel"), ("accept", accept)]);
        dialog.set_response_appearance("accept", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        dialog.choose_future(Some(self)).await == "accept"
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
        let (width, height) = self.default_size();

        self.imp().settings.set_window_state(WindowState {
            width,
            height,
            maximised: self.is_maximized(),
        });

        if let Some(id) = self.current_id() {
            self.workspaces().set_last_selected(&id);
        }
    }
}

/// The context menu of the workspace `id`.
fn row_menu(id: &str) -> gio::Menu {
    let target = id.to_variant();
    let item = |label: &str, action: &str| {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some(action), Some(&target));
        item
    };

    let menu = gio::Menu::new();

    let open = gio::Menu::new();
    open.append_item(&item("_New Tab", "win.workspace-new-tab"));
    open.append_item(&item("Workspace _Settings…", "win.workspace-edit"));
    menu.append_section(None, &open);

    let order = gio::Menu::new();
    order.append_item(&item("Move _Up", "win.workspace-move-up"));
    order.append_item(&item("Move _Down", "win.workspace-move-down"));
    menu.append_section(None, &order);

    let remove = gio::Menu::new();
    remove.append_item(&item("_Remove Workspace…", "win.workspace-remove"));
    menu.append_section(None, &remove);

    menu
}

/// The text of an action's string parameter; empty when it has none.
fn string_param(parameter: Option<&glib::Variant>) -> &str {
    parameter.and_then(glib::Variant::str).unwrap_or_default()
}

/// What a tab is called: the title its shell asked for, else the directory it is
/// in, else a plain name.
fn tab_title(shell_title: Option<&str>, cwd: Option<&str>) -> String {
    if let Some(title) = shell_title.filter(|title| !title.is_empty()) {
        return title.to_owned();
    }

    match cwd.filter(|cwd| !cwd.is_empty()) {
        Some(cwd) => Path::new(cwd).file_name().map_or_else(
            // The root has no last component, and "/" says where it is.
            || cwd.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
        None => DEFAULT_TAB_TITLE.to_owned(),
    }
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
    fn a_shell_title_names_the_tab() {
        assert_eq!(
            tab_title(Some("vim main.rs"), Some("/srv/www")),
            "vim main.rs"
        );
    }

    #[test]
    fn without_a_title_the_directory_names_the_tab() {
        assert_eq!(tab_title(None, Some("/srv/www")), "www");
        assert_eq!(tab_title(Some(""), Some("/srv/www")), "www");
        assert_eq!(tab_title(None, Some("/")), "/");
    }

    #[test]
    fn without_either_the_tab_is_a_terminal() {
        assert_eq!(tab_title(None, None), "Terminal");
        assert_eq!(tab_title(Some(""), Some("")), "Terminal");
    }
}
