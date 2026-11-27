//! Workspaces: named, coloured working directories that tabs belong to.
//!
//! Everything lives in GSettings. Each workspace is a relocatable schema
//! instance keyed by a UUID, and the order is one list key on the app schema:
//!
//! ```text
//! /me/dusansimic/terminalko/                  workspaces=[...]  last-workspace=ID
//! /me/dusansimic/terminalko/workspaces/ID/    name description cwd colour
//! ```
//!
//! `workspaces` is both the index and the order, because GSettings cannot
//! enumerate relocatable instances. Writes are ordered so a crash can leave
//! invisible defaults behind but never a listed workspace with no data.

use gio::prelude::*;

pub const WORKSPACE_SCHEMA_ID: &str = "me.dusansimic.terminalko.workspace";

const BASE_PATH: &str = "/me/dusansimic/terminalko/workspaces/";
const KEY_WORKSPACES: &str = "workspaces";
const KEY_LAST: &str = "last-workspace";

/// Accent names in palette order. The GUI owns the colours; this crate has no
/// GTK, so it keeps the names only, to rotate through them for new workspaces.
/// A test in the GUI crate pins this to its accent table.
pub const ACCENT_NAMES: [&str; 9] = [
    "red", "orange", "amber", "green", "teal", "cyan", "blue", "purple", "pink",
];

/// One workspace's settings instance. Cheap to clone; a handle, not a copy.
#[derive(Clone, Debug)]
pub struct Workspace {
    id: String,
    settings: gio::Settings,
}

impl Workspace {
    fn at(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            settings: settings_at(WORKSPACE_SCHEMA_ID, &format!("{BASE_PATH}{id}/")),
        }
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The underlying instance, so the GUI can bind or watch individual keys
    /// instead of this crate growing a callback per field.
    #[must_use]
    pub fn settings(&self) -> &gio::Settings {
        &self.settings
    }

    #[must_use]
    pub fn name(&self) -> String {
        self.settings.string("name").into()
    }

    pub fn set_name(&self, value: &str) {
        write(
            &self.settings,
            "name",
            self.settings.set_string("name", value),
        );
    }

    #[must_use]
    pub fn description(&self) -> String {
        self.settings.string("description").into()
    }

    pub fn set_description(&self, value: &str) {
        write(
            &self.settings,
            "description",
            self.settings.set_string("description", value),
        );
    }

    /// Working directory for new tabs; empty means the home directory.
    #[must_use]
    pub fn cwd(&self) -> String {
        self.settings.string("cwd").into()
    }

    pub fn set_cwd(&self, value: &str) {
        write(
            &self.settings,
            "cwd",
            self.settings.set_string("cwd", value),
        );
    }

    #[must_use]
    pub fn colour(&self) -> String {
        self.settings.string("colour").into()
    }

    pub fn set_colour(&self, value: &str) {
        write(
            &self.settings,
            "colour",
            self.settings.set_string("colour", value),
        );
    }

    fn apply(&self, draft: &WorkspaceDraft) {
        self.set_name(&draft.name);
        self.set_description(&draft.description);
        self.set_cwd(&draft.cwd);
        self.set_colour(&draft.colour);
    }
}

/// The editable fields of a workspace, as the dialog collects them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceDraft {
    pub name: String,
    pub description: String,
    pub cwd: String,
    pub colour: String,
}

/// The ordered set of workspaces.
#[derive(Clone, Debug)]
pub struct Workspaces {
    root: gio::Settings,
}

impl Default for Workspaces {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspaces {
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: gio::Settings::new(crate::SCHEMA_ID),
        }
    }

    #[must_use]
    pub fn ids(&self) -> Vec<String> {
        string_list(&self.root, KEY_WORKSPACES)
    }

    /// `None` when the id is not in the list, even if stray data exists at its
    /// path: the list is the only thing that says a workspace exists.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Workspace> {
        self.ids()
            .iter()
            .any(|existing| existing == id)
            .then(|| Workspace::at(id))
    }

    /// Every workspace, in display order.
    #[must_use]
    pub fn all(&self) -> Vec<Workspace> {
        self.ids().iter().map(|id| Workspace::at(id)).collect()
    }

    /// Writes the instance first and lists it last, so a crash in between
    /// leaves invisible defaults rather than a visible workspace with no data.
    pub fn create(&self, draft: &WorkspaceDraft) -> Workspace {
        let id = glib::uuid_string_random().to_string();
        let workspace = Workspace::at(&id);
        workspace.apply(draft);

        let mut ids = self.ids();
        ids.push(id);
        set_string_list(&self.root, KEY_WORKSPACES, &ids);

        workspace
    }

    /// Returns false when the workspace does not exist.
    pub fn update(&self, id: &str, draft: &WorkspaceDraft) -> bool {
        let Some(workspace) = self.get(id) else {
            return false;
        };
        workspace.apply(draft);
        true
    }

    /// Delists first, then resets the keys: a crash in between leaves only
    /// unreachable values, never a listed workspace that has lost its data.
    /// Returns false when the workspace does not exist.
    pub fn remove(&self, id: &str) -> bool {
        let Some(workspace) = self.get(id) else {
            return false;
        };

        let ids: Vec<String> = self.ids().into_iter().filter(|other| other != id).collect();
        set_string_list(&self.root, KEY_WORKSPACES, &ids);
        reset_all(workspace.settings());

        if self.last_selected().as_deref() == Some(id) {
            write(&self.root, KEY_LAST, self.root.set_string(KEY_LAST, ""));
        }

        true
    }

    /// Moves a workspace `delta` places (negative is up). Returns false, and
    /// changes nothing, when that would pass either end or the id is unknown.
    pub fn shift(&self, id: &str, delta: i32) -> bool {
        let mut ids = self.ids();
        let Some(target) = Self::shifted_index(&ids, id, delta) else {
            return false;
        };
        let from = ids.iter().position(|other| other == id).unwrap_or_default();

        let moved = ids.remove(from);
        ids.insert(target, moved);
        set_string_list(&self.root, KEY_WORKSPACES, &ids);
        true
    }

    /// Whether [`Self::shift`] would move the workspace; drives enabling of the
    /// move actions.
    #[must_use]
    pub fn can_shift(&self, id: &str, delta: i32) -> bool {
        Self::shifted_index(&self.ids(), id, delta).is_some()
    }

    fn shifted_index(ids: &[String], id: &str, delta: i32) -> Option<usize> {
        if delta == 0 {
            return None;
        }
        let from = ids.iter().position(|other| other == id)?;
        let target = i64::try_from(from).ok()?.checked_add(i64::from(delta))?;
        usize::try_from(target)
            .ok()
            .filter(|&index| index < ids.len())
    }

    /// The workspace selected when the window last closed. May name a workspace
    /// that no longer exists; callers resolve it with [`Self::get`].
    #[must_use]
    pub fn last_selected(&self) -> Option<String> {
        let value = self.root.string(KEY_LAST);
        (!value.is_empty()).then(|| value.into())
    }

    pub fn set_last_selected(&self, id: &str) {
        write(&self.root, KEY_LAST, self.root.set_string(KEY_LAST, id));
    }

    /// Calls `f` whenever the list changes: a workspace was added, removed or
    /// moved. Edits to one workspace's keys are watched on its own
    /// [`Workspace::settings`].
    pub fn connect_changed(&self, f: impl Fn() + 'static) -> glib::SignalHandlerId {
        self.root
            .connect_changed(Some(KEY_WORKSPACES), move |_, _| f())
    }

    /// Removes every workspace. Used by tests.
    pub fn clear(&self) {
        for id in self.ids() {
            reset_all(&Workspace::at(&id).settings);
        }
        self.root.reset(KEY_WORKSPACES);
        self.root.reset(KEY_LAST);
    }
}

/// The accent to give a new workspace: the least used so far, so colours stay
/// distinguishable as long as possible, with ties broken in palette order.
/// Names that are not accents are ignored.
#[must_use]
pub fn next_colour(existing: &[String]) -> String {
    ACCENT_NAMES
        .iter()
        .min_by_key(|name| existing.iter().filter(|used| used == name).count())
        .copied()
        .unwrap_or("blue")
        .to_owned()
}

/// Builds a [`gio::Settings`] for a relocatable schema at `path`. The bindings
/// have no `new_with_path`, so the schema is looked up and passed to
/// `new_full`.
///
/// # Panics
///
/// If the schema is not installed. GLib would abort anyway; this at least says
/// which schema was missing.
fn settings_at(schema_id: &str, path: &str) -> gio::Settings {
    let source = gio::SettingsSchemaSource::default().expect("GLib has a default schema source");
    let schema = source
        .lookup(schema_id, true)
        .unwrap_or_else(|| panic!("GSettings schema {schema_id} should be installed"));

    gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, Some(path))
}

fn string_list(settings: &gio::Settings, key: &str) -> Vec<String> {
    settings.strv(key).iter().map(ToString::to_string).collect()
}

fn set_string_list(settings: &gio::Settings, key: &str, values: &[String]) {
    let borrowed: Vec<&str> = values.iter().map(String::as_str).collect();
    write(settings, key, settings.set_strv(key, borrowed));
}

/// Writes are only expected to fail when the backend is read-only, which is
/// worth a warning but never worth crashing over.
fn write(settings: &gio::Settings, key: &str, result: Result<(), glib::BoolError>) {
    if let Err(error) = result {
        glib::g_warning!(
            "terminalko",
            "could not write {}{key}: {error}",
            settings.path().unwrap_or_default()
        );
    }
}

fn reset_all(settings: &gio::Settings) {
    let Some(schema) = settings.settings_schema() else {
        return;
    };
    for key in schema.list_keys() {
        settings.reset(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::lock_backend;

    fn with_workspaces<T>(body: impl FnOnce(&Workspaces) -> T) -> T {
        let guard = lock_backend();
        let workspaces = Workspaces::new();
        workspaces.clear();
        let outcome = body(&workspaces);
        workspaces.clear();
        drop(guard);
        outcome
    }

    fn draft(name: &str) -> WorkspaceDraft {
        WorkspaceDraft {
            name: name.to_owned(),
            description: format!("about {name}"),
            cwd: "/tmp".to_owned(),
            colour: "teal".to_owned(),
        }
    }

    fn names(workspaces: &Workspaces) -> Vec<String> {
        workspaces.all().iter().map(Workspace::name).collect()
    }

    fn three(workspaces: &Workspaces) -> Vec<String> {
        ["a", "b", "c"]
            .iter()
            .map(|name| workspaces.create(&draft(name)).id().to_owned())
            .collect()
    }

    #[test]
    fn create_appends_in_order_and_stores_fields() {
        with_workspaces(|workspaces| {
            let first = workspaces.create(&draft("first"));
            let second = workspaces.create(&draft("second"));

            assert_eq!(workspaces.ids(), [first.id(), second.id()]);
            assert_eq!(first.name(), "first");
            assert_eq!(first.description(), "about first");
            assert_eq!(first.cwd(), "/tmp");
            assert_eq!(first.colour(), "teal");
        });
    }

    #[test]
    fn get_unknown_is_none() {
        with_workspaces(|workspaces| {
            workspaces.create(&draft("a"));
            assert!(workspaces.get("nope").is_none());
        });
    }

    #[test]
    fn all_follows_list_order() {
        with_workspaces(|workspaces| {
            three(workspaces);
            assert_eq!(names(workspaces), ["a", "b", "c"]);
        });
    }

    #[test]
    fn update_rewrites_fields_and_rejects_unknown_ids() {
        with_workspaces(|workspaces| {
            let id = workspaces.create(&draft("old")).id().to_owned();

            assert!(workspaces.update(&id, &draft("new")));
            assert_eq!(
                workspaces.get(&id).map(|w| w.name()).as_deref(),
                Some("new")
            );
            assert!(!workspaces.update("nope", &draft("x")));
        });
    }

    #[test]
    fn remove_delists_and_resets_every_key() {
        with_workspaces(|workspaces| {
            let ids = three(workspaces);
            let doomed = workspaces.get(&ids[1]).expect("created");

            assert!(workspaces.remove(&ids[1]));

            assert_eq!(workspaces.ids(), [ids[0].as_str(), ids[2].as_str()]);
            assert!(workspaces.get(&ids[1]).is_none());
            let schema = doomed.settings().settings_schema().expect("has schema");
            for key in schema.list_keys() {
                assert!(
                    doomed.settings().user_value(&key).is_none(),
                    "{key} should be back to its default"
                );
            }
            assert!(!workspaces.remove(&ids[1]));
        });
    }

    #[test]
    fn removing_the_last_selected_workspace_forgets_it() {
        with_workspaces(|workspaces| {
            let ids = three(workspaces);
            workspaces.set_last_selected(&ids[0]);
            workspaces.remove(&ids[1]);
            assert_eq!(workspaces.last_selected().as_deref(), Some(ids[0].as_str()));

            workspaces.remove(&ids[0]);
            assert_eq!(workspaces.last_selected(), None);
        });
    }

    #[test]
    fn shift_moves_and_refuses_at_the_ends() {
        with_workspaces(|workspaces| {
            let ids = three(workspaces);

            assert!(workspaces.shift(&ids[0], 1));
            assert_eq!(names(workspaces), ["b", "a", "c"]);
            assert!(workspaces.shift(&ids[2], -1));
            assert_eq!(names(workspaces), ["b", "c", "a"]);

            assert!(!workspaces.shift(&ids[1], -1));
            assert!(!workspaces.shift(&ids[0], 1));
            assert!(!workspaces.shift("nope", 1));
            assert!(!workspaces.shift(&ids[0], 0));
            assert_eq!(names(workspaces), ["b", "c", "a"]);
        });
    }

    #[test]
    fn can_shift_matches_shift() {
        with_workspaces(|workspaces| {
            let ids = three(workspaces);

            assert!(!workspaces.can_shift(&ids[0], -1));
            assert!(workspaces.can_shift(&ids[0], 1));
            assert!(workspaces.can_shift(&ids[1], -1));
            assert!(workspaces.can_shift(&ids[1], 1));
            assert!(workspaces.can_shift(&ids[2], -1));
            assert!(!workspaces.can_shift(&ids[2], 1));
            assert!(!workspaces.can_shift("nope", 1));
        });
    }

    #[test]
    fn last_selected_round_trips() {
        with_workspaces(|workspaces| {
            assert_eq!(workspaces.last_selected(), None);
            workspaces.set_last_selected("abc");
            assert_eq!(workspaces.last_selected().as_deref(), Some("abc"));
        });
    }

    #[test]
    fn connect_changed_fires_on_create() {
        use std::cell::Cell;
        use std::rc::Rc;

        with_workspaces(|workspaces| {
            let calls = Rc::new(Cell::new(0));
            let seen = Rc::clone(&calls);
            let handler = workspaces.connect_changed(move || seen.set(seen.get() + 1));

            workspaces.create(&draft("a"));
            assert!(calls.get() >= 1);

            workspaces.root.disconnect(handler);
        });
    }

    #[test]
    fn next_colour_starts_at_red_and_rotates() {
        assert_eq!(next_colour(&[]), "red");

        let mut used: Vec<String> = Vec::new();
        for name in ACCENT_NAMES {
            assert_eq!(next_colour(&used), name);
            used.push(name.to_owned());
        }
        assert_eq!(next_colour(&used), "red");
    }

    #[test]
    fn next_colour_picks_the_least_used() {
        let used: Vec<String> = ["red", "red", "orange", "amber", "green", "teal", "cyan"]
            .iter()
            .map(ToString::to_string)
            .collect();
        // blue, purple and pink are tied at zero; palette order breaks the tie.
        assert_eq!(next_colour(&used), "blue");
    }

    #[test]
    fn next_colour_ignores_unknown_names() {
        let used = vec!["chartreuse".to_owned(), String::new(), "red".to_owned()];
        assert_eq!(next_colour(&used), "orange");
    }
}
