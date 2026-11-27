//! The session tree: folders, sessions, and their order.
//!
//! Everything lives in GSettings. Folders and sessions each have a relocatable
//! schema instance keyed by a UUID, and order is held in list keys:
//!
//! ```text
//! /me/dusansimic/terminalko/            folders=[...]  scratch-sessions=[...]  sessions=[...]
//! /me/dusansimic/terminalko/folders/ID/ name colour sessions=[...]
//! /me/dusansimic/terminalko/sessions/ID/ name colour type command ...
//! ```
//!
//! `sessions` at the top level is an index of everything that exists, because
//! GSettings cannot enumerate relocatable instances. Membership and order live
//! only in each folder's `sessions` list, so they cannot disagree with
//! themselves.

use std::collections::{HashMap, HashSet};

use gio::prelude::*;

/// Where the tree is rooted. Ends in a slash, as GSettings paths must.
pub const BASE_PATH: &str = "/me/dusansimic/terminalko/";

const SESSION_SCHEMA_ID: &str = "me.dusansimic.terminalko.session";
const FOLDER_SCHEMA_ID: &str = "me.dusansimic.terminalko.folder";

const KEY_FOLDERS: &str = "folders";
const KEY_SCRATCH: &str = "scratch-sessions";
const KEY_INDEX: &str = "sessions";

/// What a session connects to, which decides how the agent starts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionKind {
    #[default]
    Local,
    Ssh,
    Container,
    Root,
}

impl SessionKind {
    fn from_nick(nick: &str) -> Self {
        match nick {
            "ssh" => Self::Ssh,
            "container" => Self::Container,
            "root" => Self::Root,
            _ => Self::Local,
        }
    }

    #[must_use]
    pub fn nick(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Ssh => "ssh",
            Self::Container => "container",
            Self::Root => "root",
        }
    }

    /// Symbolic icon shown in the sidebar.
    #[must_use]
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Local => "utilities-terminal-symbolic",
            Self::Ssh => "network-server-symbolic",
            Self::Container => "package-x-generic-symbolic",
            Self::Root => "security-high-symbolic",
        }
    }
}

/// Which tool runs a container session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContainerRuntime {
    #[default]
    Podman,
    Docker,
    Toolbox,
    Distrobox,
}

impl ContainerRuntime {
    fn from_nick(nick: &str) -> Self {
        match nick {
            "docker" => Self::Docker,
            "toolbox" => Self::Toolbox,
            "distrobox" => Self::Distrobox,
            _ => Self::Podman,
        }
    }

    #[must_use]
    pub fn nick(self) -> &'static str {
        match self {
            Self::Podman => "podman",
            Self::Docker => "docker",
            Self::Toolbox => "toolbox",
            Self::Distrobox => "distrobox",
        }
    }

    /// The program that runs it.
    #[must_use]
    pub fn program(self) -> &'static str {
        self.nick()
    }
}

/// How a root session gains privileges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Escalation {
    /// Prompts in the terminal, inheriting the pty. Predictable, so the default.
    #[default]
    Sudo,
    /// systemd's replacement. Authenticates through polkit and allocates its own
    /// pseudo-terminal.
    Run0,
    /// polkit as well, but strips the environment in ways that surprise people.
    Pkexec,
}

impl Escalation {
    fn from_nick(nick: &str) -> Self {
        match nick {
            "run0" => Self::Run0,
            "pkexec" => Self::Pkexec,
            _ => Self::Sudo,
        }
    }

    #[must_use]
    pub fn nick(self) -> &'static str {
        match self {
            Self::Sudo => "sudo",
            Self::Run0 => "run0",
            Self::Pkexec => "pkexec",
        }
    }

    #[must_use]
    pub fn program(self) -> &'static str {
        self.nick()
    }
}

/// What to do when a session's command exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RestartPolicy {
    #[default]
    Never,
    OnFailure,
    Always,
}

impl RestartPolicy {
    fn from_nick(nick: &str) -> Self {
        match nick {
            "on-failure" => Self::OnFailure,
            "always" => Self::Always,
            _ => Self::Never,
        }
    }

    #[must_use]
    pub fn nick(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::OnFailure => "on-failure",
            Self::Always => "always",
        }
    }
}

/// One configured session.
#[derive(Debug, Clone)]
pub struct Session {
    id: String,
    settings: gio::Settings,
}

impl Session {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn settings(&self) -> &gio::Settings {
        &self.settings
    }

    /// The name to show. Falls back to a readable placeholder so a session can
    /// never be invisible in the sidebar.
    #[must_use]
    pub fn name(&self) -> String {
        let name = self.settings.string("name");
        if name.is_empty() {
            "Untitled".to_owned()
        } else {
            name.to_string()
        }
    }

    pub fn set_name(&self, name: &str) {
        write(
            &self.settings,
            "name",
            self.settings.set_string("name", name),
        );
    }

    /// Accent colour name, or `None` to inherit the folder's.
    #[must_use]
    pub fn colour(&self) -> Option<String> {
        let colour = self.settings.string("colour");
        (!colour.is_empty()).then(|| colour.to_string())
    }

    pub fn set_colour(&self, colour: Option<&str>) {
        let value = colour.unwrap_or_default();
        write(
            &self.settings,
            "colour",
            self.settings.set_string("colour", value),
        );
    }

    #[must_use]
    pub fn kind(&self) -> SessionKind {
        SessionKind::from_nick(self.settings.string("type").as_str())
    }

    pub fn set_kind(&self, kind: SessionKind) {
        write(
            &self.settings,
            "type",
            self.settings.set_string("type", kind.nick()),
        );
    }

    /// The command to run, empty meaning the default shell for this kind.
    #[must_use]
    pub fn command(&self) -> Vec<String> {
        self.settings
            .strv("command")
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    pub fn set_command(&self, command: &[&str]) {
        write(
            &self.settings,
            "command",
            self.settings.set_strv("command", command),
        );
    }

    /// Working directory, `None` meaning the home directory.
    #[must_use]
    pub fn cwd(&self) -> Option<String> {
        let cwd = self.settings.string("cwd");
        (!cwd.is_empty()).then(|| cwd.to_string())
    }

    pub fn set_cwd(&self, cwd: Option<&str>) {
        write(
            &self.settings,
            "cwd",
            self.settings.set_string("cwd", cwd.unwrap_or_default()),
        );
    }

    #[must_use]
    pub fn env(&self) -> HashMap<String, String> {
        self.settings
            .value("env")
            .get::<HashMap<String, String>>()
            .unwrap_or_default()
    }

    #[must_use]
    pub fn login_shell(&self) -> bool {
        self.settings.boolean("login-shell")
    }

    pub fn set_login_shell(&self, login_shell: bool) {
        write(
            &self.settings,
            "login-shell",
            self.settings.set_boolean("login-shell", login_shell),
        );
    }

    #[must_use]
    pub fn autostart(&self) -> bool {
        self.settings.boolean("autostart")
    }

    pub fn set_autostart(&self, autostart: bool) {
        write(
            &self.settings,
            "autostart",
            self.settings.set_boolean("autostart", autostart),
        );
    }

    #[must_use]
    pub fn persistent(&self) -> bool {
        self.settings.boolean("persistent")
    }

    pub fn set_persistent(&self, persistent: bool) {
        write(
            &self.settings,
            "persistent",
            self.settings.set_boolean("persistent", persistent),
        );
    }

    #[must_use]
    pub fn restart(&self) -> RestartPolicy {
        RestartPolicy::from_nick(self.settings.string("restart").as_str())
    }

    pub fn set_restart(&self, policy: RestartPolicy) {
        write(
            &self.settings,
            "restart",
            self.settings.set_string("restart", policy.nick()),
        );
    }

    /// Whether closing this session asks first, as configured. [`Self::confirm_close`]
    /// is what callers should use: it also accounts for the session's type.
    #[must_use]
    pub fn confirm_close_setting(&self) -> bool {
        self.settings.boolean("confirm-close")
    }

    pub fn set_confirm_close(&self, confirm: bool) {
        write(
            &self.settings,
            "confirm-close",
            self.settings.set_boolean("confirm-close", confirm),
        );
    }

    #[must_use]
    pub fn confirm_close(&self) -> bool {
        // A root session is dangerous to close by accident regardless of what
        // was configured, so the type forces the guard on.
        self.settings.boolean("confirm-close") || self.kind() == SessionKind::Root
    }

    /// Font for this session alone, or `None` to follow the application
    /// preference.
    #[must_use]
    pub fn font_override(&self) -> Option<String> {
        let font = self.settings.string("font-override");
        (!font.is_empty()).then(|| font.to_string())
    }

    pub fn set_font_override(&self, font: Option<&str>) {
        write(
            &self.settings,
            "font-override",
            self.settings
                .set_string("font-override", font.unwrap_or_default()),
        );
    }

    /// Palette for this session alone, or `None` to follow the application
    /// preference.
    #[must_use]
    pub fn palette_override(&self) -> Option<String> {
        let palette = self.settings.string("palette-override");
        (!palette.is_empty()).then(|| palette.to_string())
    }

    pub fn set_palette_override(&self, palette: Option<&str>) {
        write(
            &self.settings,
            "palette-override",
            self.settings
                .set_string("palette-override", palette.unwrap_or_default()),
        );
    }

    /// Scrollback for this session alone: `None` follows the application
    /// preference, `Some(-1)` is unlimited, otherwise a number of lines.
    ///
    /// The stored sentinel is -2 rather than a separate switch, because VTE
    /// already treats -1 as unlimited and adding a second key would let the two
    /// disagree.
    #[must_use]
    pub fn scrollback_override(&self) -> Option<i64> {
        let lines = self.settings.int("scrollback-override");
        (lines >= -1).then(|| i64::from(lines))
    }

    pub fn set_scrollback_override(&self, lines: Option<i64>) {
        let stored = lines.map_or(-2, |lines| i32::try_from(lines).unwrap_or(i32::MAX).max(-1));

        write(
            &self.settings,
            "scrollback-override",
            self.settings.set_int("scrollback-override", stored),
        );
    }

    #[must_use]
    pub fn ssh_host(&self) -> String {
        self.settings.string("ssh-host").to_string()
    }

    pub fn set_ssh_host(&self, host: &str) {
        write(
            &self.settings,
            "ssh-host",
            self.settings.set_string("ssh-host", host),
        );
    }

    #[must_use]
    pub fn ssh_port(&self) -> u32 {
        self.settings.uint("ssh-port")
    }

    pub fn set_ssh_port(&self, port: u32) {
        write(
            &self.settings,
            "ssh-port",
            self.settings.set_uint("ssh-port", port.clamp(1, 65535)),
        );
    }

    /// Empty means whatever ssh would choose by itself.
    #[must_use]
    pub fn ssh_user(&self) -> String {
        self.settings.string("ssh-user").to_string()
    }

    pub fn set_ssh_user(&self, user: &str) {
        write(
            &self.settings,
            "ssh-user",
            self.settings.set_string("ssh-user", user),
        );
    }

    #[must_use]
    pub fn ssh_extra_args(&self) -> Vec<String> {
        self.settings
            .strv("ssh-extra-args")
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[must_use]
    pub fn container_runtime(&self) -> ContainerRuntime {
        ContainerRuntime::from_nick(self.settings.string("container-runtime").as_str())
    }

    pub fn set_container_runtime(&self, runtime: ContainerRuntime) {
        write(
            &self.settings,
            "container-runtime",
            self.settings
                .set_string("container-runtime", runtime.nick()),
        );
    }

    #[must_use]
    pub fn container_name(&self) -> String {
        self.settings.string("container-name").to_string()
    }

    pub fn set_container_name(&self, name: &str) {
        write(
            &self.settings,
            "container-name",
            self.settings.set_string("container-name", name),
        );
    }

    /// Whether starting the session also starts its container.
    #[must_use]
    pub fn container_autostart(&self) -> bool {
        self.settings.boolean("container-autostart")
    }

    pub fn set_container_autostart(&self, autostart: bool) {
        write(
            &self.settings,
            "container-autostart",
            self.settings.set_boolean("container-autostart", autostart),
        );
    }

    #[must_use]
    pub fn escalation(&self) -> Escalation {
        Escalation::from_nick(self.settings.string("escalation").as_str())
    }

    pub fn set_escalation(&self, escalation: Escalation) {
        write(
            &self.settings,
            "escalation",
            self.settings.set_string("escalation", escalation.nick()),
        );
    }

    /// The user a root session becomes.
    #[must_use]
    pub fn escalation_user(&self) -> String {
        let user = self.settings.string("escalation-user");
        if user.is_empty() {
            "root".to_owned()
        } else {
            user.to_string()
        }
    }

    pub fn set_escalation_user(&self, user: &str) {
        write(
            &self.settings,
            "escalation-user",
            self.settings.set_string("escalation-user", user),
        );
    }

    pub fn set_cwd_string(&self, cwd: &str) {
        self.set_cwd((!cwd.is_empty()).then_some(cwd));
    }

    /// Whether a root session is permitted to start by itself.
    #[must_use]
    pub fn allow_privileged_autostart(&self) -> bool {
        self.settings.boolean("allow-privileged-autostart")
    }

    pub fn set_allow_privileged_autostart(&self, allow: bool) {
        write(
            &self.settings,
            "allow-privileged-autostart",
            self.settings
                .set_boolean("allow-privileged-autostart", allow),
        );
    }

    /// Whether this session may start by itself.
    ///
    /// A root session must ask for it twice — `autostart` and
    /// `allow-privileged-autostart` — because an unattended privilege prompt at
    /// login is bad for the user and worse for security.
    #[must_use]
    pub fn may_autostart(&self) -> bool {
        if !self.autostart() {
            return false;
        }

        self.kind() != SessionKind::Root || self.allow_privileged_autostart()
    }

    /// Clears every key, leaving nothing behind in the backend.
    fn erase(&self) {
        reset_all(&self.settings);
    }
}

/// A group of sessions. One level only, by design.
#[derive(Debug, Clone)]
pub struct Folder {
    id: String,
    settings: gio::Settings,
}

impl Folder {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn name(&self) -> String {
        let name = self.settings.string("name");
        if name.is_empty() {
            "Untitled".to_owned()
        } else {
            name.to_string()
        }
    }

    pub fn set_name(&self, name: &str) {
        write(
            &self.settings,
            "name",
            self.settings.set_string("name", name),
        );
    }

    #[must_use]
    pub fn colour(&self) -> Option<String> {
        let colour = self.settings.string("colour");
        (!colour.is_empty()).then(|| colour.to_string())
    }

    pub fn set_colour(&self, colour: Option<&str>) {
        write(
            &self.settings,
            "colour",
            self.settings
                .set_string("colour", colour.unwrap_or_default()),
        );
    }

    #[must_use]
    pub fn session_ids(&self) -> Vec<String> {
        string_list(&self.settings, "sessions")
    }

    fn set_session_ids(&self, ids: &[String]) {
        set_string_list(&self.settings, "sessions", ids);
    }

    fn erase(&self) {
        reset_all(&self.settings);
    }
}

/// The whole tree, ready to render: folders in order with their sessions, then
/// the unfiled ones.
#[derive(Debug, Clone)]
pub struct Layout {
    pub folders: Vec<(Folder, Vec<Session>)>,
    pub scratch: Vec<Session>,
}

impl Layout {
    /// Every session, in the order the sidebar shows them.
    #[must_use]
    pub fn sessions(&self) -> Vec<Session> {
        self.folders
            .iter()
            .flat_map(|(_, sessions)| sessions.iter().cloned())
            .chain(self.scratch.iter().cloned())
            .collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.scratch.is_empty()
    }
}

/// What [`Store::tidy`] had to repair.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TidyReport {
    /// Sessions that existed but belonged nowhere, adopted as unfiled.
    pub adopted: usize,
    /// References to sessions that do not exist, dropped.
    pub dangling: usize,
}

impl TidyReport {
    #[must_use]
    pub fn is_clean(self) -> bool {
        self.adopted == 0 && self.dangling == 0
    }
}

/// Reads and writes the session tree. The GUI is the only writer; the agent and
/// the CLI construct one of these read-only.
#[derive(Debug, Clone)]
pub struct Store {
    app: gio::Settings,
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl Store {
    #[must_use]
    pub fn new() -> Self {
        Self {
            app: gio::Settings::new(crate::SCHEMA_ID),
        }
    }

    /// Waits until what has been written here is visible to other processes.
    ///
    /// The dconf backend acknowledges a write in the process that made it and
    /// forwards it to `dconf-service`; another process reading the same key sees
    /// the old value for about ten milliseconds afterwards. The agent reads the
    /// session tree the moment a window asks it to start something, so a session
    /// created and opened in one breath would not be there yet.
    ///
    /// Costs nothing when there is nothing outstanding — microseconds — so it is
    /// cheap enough to call before every request that depends on configuration.
    pub fn flush(&self) {
        gio::Settings::sync();
    }

    #[must_use]
    pub fn folder_ids(&self) -> Vec<String> {
        string_list(&self.app, KEY_FOLDERS)
    }

    #[must_use]
    pub fn folder(&self, id: &str) -> Folder {
        Folder {
            id: id.to_owned(),
            settings: settings_at(FOLDER_SCHEMA_ID, &format!("{BASE_PATH}folders/{id}/")),
        }
    }

    #[must_use]
    pub fn session(&self, id: &str) -> Session {
        Session {
            id: id.to_owned(),
            settings: settings_at(SESSION_SCHEMA_ID, &format!("{BASE_PATH}sessions/{id}/")),
        }
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        let folders = self
            .folder_ids()
            .into_iter()
            .map(|id| {
                let folder = self.folder(&id);
                let sessions = folder
                    .session_ids()
                    .into_iter()
                    .map(|id| self.session(&id))
                    .collect();
                (folder, sessions)
            })
            .collect();

        let scratch = string_list(&self.app, KEY_SCRATCH)
            .into_iter()
            .map(|id| self.session(&id))
            .collect();

        Layout { folders, scratch }
    }

    /// Creates a folder and appends it to the end of the sidebar.
    pub fn create_folder(&self, name: &str) -> Folder {
        let id = glib::uuid_string_random().to_string();
        let folder = self.folder(&id);
        folder.set_name(name);

        let mut ids = self.folder_ids();
        ids.push(id);
        set_string_list(&self.app, KEY_FOLDERS, &ids);

        folder
    }

    /// Creates a session in `folder`, or unfiled when `folder` is `None`.
    pub fn create_session(&self, folder: Option<&str>, name: &str) -> Session {
        let id = glib::uuid_string_random().to_string();
        let session = self.session(&id);
        session.set_name(name);

        let mut index = string_list(&self.app, KEY_INDEX);
        index.push(id.clone());
        set_string_list(&self.app, KEY_INDEX, &index);

        match folder {
            Some(folder_id) => {
                let folder = self.folder(folder_id);
                let mut ids = folder.session_ids();
                ids.push(id);
                folder.set_session_ids(&ids);
            }
            None => {
                let mut ids = string_list(&self.app, KEY_SCRATCH);
                ids.push(id);
                set_string_list(&self.app, KEY_SCRATCH, &ids);
            }
        }

        session
    }

    /// The folder a session belongs to, or `None` when it is unfiled.
    #[must_use]
    pub fn folder_of(&self, session_id: &str) -> Option<Folder> {
        self.folder_ids()
            .into_iter()
            .map(|id| self.folder(&id))
            .find(|folder| folder.session_ids().iter().any(|id| id == session_id))
    }

    /// The accent that applies to a session: its own, else its folder's.
    #[must_use]
    pub fn resolved_colour(&self, session: &Session) -> Option<String> {
        session.colour().or_else(|| {
            self.folder_of(session.id())
                .and_then(|folder| folder.colour())
        })
    }

    /// Removes a session and everything stored about it.
    pub fn delete_session(&self, id: &str) {
        self.detach_session(id);

        let index: Vec<String> = string_list(&self.app, KEY_INDEX)
            .into_iter()
            .filter(|existing| existing != id)
            .collect();
        set_string_list(&self.app, KEY_INDEX, &index);

        self.session(id).erase();
    }

    /// Removes a folder. Its sessions are kept as unfiled, or deleted with it.
    pub fn delete_folder(&self, id: &str, keep_sessions: bool) {
        let folder = self.folder(id);

        for session_id in folder.session_ids() {
            if keep_sessions {
                let mut scratch = string_list(&self.app, KEY_SCRATCH);
                scratch.push(session_id);
                set_string_list(&self.app, KEY_SCRATCH, &scratch);
            } else {
                let index: Vec<String> = string_list(&self.app, KEY_INDEX)
                    .into_iter()
                    .filter(|existing| *existing != session_id)
                    .collect();
                set_string_list(&self.app, KEY_INDEX, &index);
                self.session(&session_id).erase();
            }
        }

        let ids: Vec<String> = self
            .folder_ids()
            .into_iter()
            .filter(|existing| existing != id)
            .collect();
        set_string_list(&self.app, KEY_FOLDERS, &ids);

        folder.erase();
    }

    /// Moves a session into `folder` (or unfiled) at `position`, clamped to the
    /// end of the target list.
    pub fn move_session(&self, id: &str, folder: Option<&str>, position: usize) {
        self.detach_session(id);

        match folder {
            Some(folder_id) => {
                let folder = self.folder(folder_id);
                let mut ids = folder.session_ids();
                ids.insert(position.min(ids.len()), id.to_owned());
                folder.set_session_ids(&ids);
            }
            None => {
                let mut ids = string_list(&self.app, KEY_SCRATCH);
                ids.insert(position.min(ids.len()), id.to_owned());
                set_string_list(&self.app, KEY_SCRATCH, &ids);
            }
        }
    }

    /// Moves a session up or down within the list it is already in. Returns
    /// whether anything moved, so callers can leave the action insensitive at
    /// the ends.
    pub fn shift_session(&self, id: &str, delta: isize) -> bool {
        let folder = self.folder_of(id);
        let mut ids = match &folder {
            Some(folder) => folder.session_ids(),
            None => string_list(&self.app, KEY_SCRATCH),
        };

        let Some(from) = ids.iter().position(|existing| existing == id) else {
            return false;
        };

        let Some(to) = from.checked_add_signed(delta) else {
            return false;
        };
        if to >= ids.len() {
            return false;
        }

        ids.swap(from, to);
        match &folder {
            Some(folder) => folder.set_session_ids(&ids),
            None => set_string_list(&self.app, KEY_SCRATCH, &ids),
        }
        true
    }

    /// Repairs the tree: sessions that belong nowhere become unfiled, and
    /// references to sessions that do not exist are dropped.
    ///
    /// Both cases mean an interrupted write, so nothing is deleted here — a
    /// session with real state in it must not vanish because a list key was
    /// half-written.
    pub fn tidy(&self) -> TidyReport {
        let index: HashSet<String> = string_list(&self.app, KEY_INDEX).into_iter().collect();
        let mut report = TidyReport::default();
        let mut referenced: HashSet<String> = HashSet::new();

        for folder_id in self.folder_ids() {
            let folder = self.folder(&folder_id);
            let (kept, dropped): (Vec<String>, Vec<String>) = folder
                .session_ids()
                .into_iter()
                .partition(|id| index.contains(id));

            report.dangling += dropped.len();
            if !dropped.is_empty() {
                folder.set_session_ids(&kept);
            }
            referenced.extend(kept);
        }

        let (mut scratch, dropped): (Vec<String>, Vec<String>) =
            string_list(&self.app, KEY_SCRATCH)
                .into_iter()
                .partition(|id| index.contains(id));
        report.dangling += dropped.len();
        referenced.extend(scratch.iter().cloned());

        let orphans: Vec<String> = string_list(&self.app, KEY_INDEX)
            .into_iter()
            .filter(|id| !referenced.contains(id))
            .collect();
        report.adopted = orphans.len();
        scratch.extend(orphans);

        if !report.is_clean() {
            set_string_list(&self.app, KEY_SCRATCH, &scratch);
        }

        report
    }

    /// Removes every folder and session. Used by tests, and by a future
    /// "reset everything" action.
    pub fn clear(&self) {
        for id in string_list(&self.app, KEY_INDEX) {
            self.session(&id).erase();
        }
        for id in self.folder_ids() {
            self.folder(&id).erase();
        }
        set_string_list(&self.app, KEY_INDEX, &[]);
        set_string_list(&self.app, KEY_FOLDERS, &[]);
        set_string_list(&self.app, KEY_SCRATCH, &[]);
    }

    /// Removes a session from whichever list holds it, leaving its data alone.
    fn detach_session(&self, id: &str) {
        if let Some(folder) = self.folder_of(id) {
            let ids: Vec<String> = folder
                .session_ids()
                .into_iter()
                .filter(|existing| existing != id)
                .collect();
            folder.set_session_ids(&ids);
            return;
        }

        let ids: Vec<String> = string_list(&self.app, KEY_SCRATCH)
            .into_iter()
            .filter(|existing| existing != id)
            .collect();
        set_string_list(&self.app, KEY_SCRATCH, &ids);
    }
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
pub(crate) mod tests {
    use std::sync::{Mutex, Once};

    use super::*;

    /// GSettings state is process-wide, so tests share one backend and must not
    /// overlap. Each test gets the lock and an empty tree.
    pub(crate) fn with_store<T>(body: impl FnOnce(&Store) -> T) -> T {
        static LOCK: Mutex<()> = Mutex::new(());
        static INIT: Once = Once::new();

        let guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());

        INIT.call_once(|| {
            // SAFETY: set before any GSettings use, while the lock is held and
            // no other thread can be inside this module.
            unsafe {
                std::env::set_var("GSETTINGS_SCHEMA_DIR", crate::DEV_SCHEMA_DIR);
                // The memory backend keeps the developer's real settings out of
                // the tests, and the tests out of the developer's settings.
                std::env::set_var("GSETTINGS_BACKEND", "memory");
            }
        });

        let store = Store::new();
        store.clear();
        let outcome = body(&store);
        store.clear();
        drop(guard);
        outcome
    }

    /// The same lock and environment, for tests about application preferences.
    pub(crate) fn with_settings<T>(body: impl FnOnce(&crate::Settings) -> T) -> T {
        with_store(|_| {
            let settings = crate::Settings::new();
            let outcome = body(&settings);

            // Leave the preferences as they were found, so tests stay independent.
            for key in [
                "font",
                "use-system-font",
                "font-scale",
                "scrollback-lines",
                "theme",
                "palette",
                "cursor-shape",
                "cursor-blink",
                "audible-bell",
                "visual-bell",
                "paste-guard",
                "agent-idle-timeout",
            ] {
                settings.inner().reset(key);
            }

            outcome
        })
    }

    #[test]
    fn a_new_tree_is_empty() {
        with_store(|store| {
            assert!(store.layout().is_empty());
        });
    }

    #[test]
    fn a_session_survives_a_flush() {
        // `flush` exists for the agent's benefit — it reads this tree from
        // another process — and cannot be tested across processes here, since the
        // tests use the memory backend. What is worth pinning down is that it
        // waits rather than discards.
        with_store(|store| {
            let session = store.create_session(None, "flushed");
            store.flush();

            let ids: Vec<String> = store
                .layout()
                .sessions()
                .iter()
                .map(|session| session.id().to_owned())
                .collect();

            assert_eq!(ids, vec![session.id().to_owned()]);
            assert_eq!(store.session(session.id()).name(), "flushed");
        });
    }

    #[test]
    fn sessions_keep_the_order_they_were_created_in() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            for name in ["api", "worker", "psql"] {
                store.create_session(Some(folder.id()), name);
            }

            let names: Vec<String> = folder
                .session_ids()
                .iter()
                .map(|id| store.session(id).name())
                .collect();
            assert_eq!(names, ["api", "worker", "psql"]);
        });
    }

    #[test]
    fn a_session_without_a_folder_is_unfiled() {
        with_store(|store| {
            let session = store.create_session(None, "scratch");
            let layout = store.layout();

            assert!(layout.folders.is_empty());
            assert_eq!(layout.scratch.len(), 1);
            assert_eq!(layout.scratch[0].id(), session.id());
            assert!(store.folder_of(session.id()).is_none());
        });
    }

    #[test]
    fn settings_survive_being_reread() {
        with_store(|store| {
            let session = store.create_session(None, "build");
            session.set_kind(SessionKind::Ssh);
            session.set_cwd(Some("/tmp"));
            session.set_command(&["htop"]);
            session.set_persistent(true);

            // A fresh handle reads the same backend, which is what a restart does.
            let reread = store.session(session.id());
            assert_eq!(reread.name(), "build");
            assert_eq!(reread.kind(), SessionKind::Ssh);
            assert_eq!(reread.cwd().as_deref(), Some("/tmp"));
            assert_eq!(reread.command(), ["htop"]);
            assert!(reread.persistent());
        });
    }

    #[test]
    fn moving_a_session_changes_only_its_membership() {
        with_store(|store| {
            let work = store.create_folder("Work");
            let personal = store.create_folder("Personal");
            let session = store.create_session(Some(work.id()), "notes");

            store.move_session(session.id(), Some(personal.id()), 0);

            assert!(work.session_ids().is_empty());
            assert_eq!(personal.session_ids(), [session.id()]);
            assert_eq!(store.session(session.id()).name(), "notes");
        });
    }

    #[test]
    fn moving_past_the_end_lands_at_the_end() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let first = store.create_session(Some(folder.id()), "first");
            let second = store.create_session(None, "second");

            store.move_session(second.id(), Some(folder.id()), 99);

            assert_eq!(
                folder.session_ids(),
                [first.id().to_owned(), second.id().to_owned()]
            );
        });
    }

    #[test]
    fn moving_a_session_out_of_every_folder_makes_it_scratch() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let session = store.create_session(Some(folder.id()), "notes");

            store.move_session(session.id(), None, 0);

            assert!(folder.session_ids().is_empty());
            assert!(store.folder_of(session.id()).is_none());
            let layout = store.layout();
            assert_eq!(layout.scratch.len(), 1);
            assert_eq!(layout.scratch[0].id(), session.id());
        });
    }

    /// An empty folder is a folder. The sidebar draws it with a placeholder row,
    /// which it can only do if the model still reports it.
    #[test]
    fn an_empty_folder_stays_in_the_layout() {
        with_store(|store| {
            let folder = store.create_folder("Work");

            let layout = store.layout();
            assert_eq!(layout.folders.len(), 1);
            assert_eq!(layout.folders[0].0.id(), folder.id());
            assert!(layout.folders[0].1.is_empty());
            assert!(store.tidy().is_clean());
        });
    }

    #[test]
    fn shifting_moves_within_the_list_and_stops_at_the_ends() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let first = store.create_session(Some(folder.id()), "first");
            let second = store.create_session(Some(folder.id()), "second");

            assert!(store.shift_session(second.id(), -1));
            assert_eq!(
                folder.session_ids(),
                [second.id().to_owned(), first.id().to_owned()]
            );

            assert!(!store.shift_session(second.id(), -1), "already first");
            assert!(!store.shift_session(first.id(), 1), "already last");
        });
    }

    #[test]
    fn deleting_a_session_removes_its_data_and_its_reference() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let session = store.create_session(Some(folder.id()), "doomed");
            let id = session.id().to_owned();

            store.delete_session(&id);

            assert!(folder.session_ids().is_empty());
            // The folder itself stays; only the session went.
            let layout = store.layout();
            assert_eq!(layout.folders.len(), 1);
            assert!(layout.sessions().is_empty());
            // Keys are back to defaults, so nothing is left in the backend.
            assert_eq!(store.session(&id).name(), "Untitled");
            assert!(store.tidy().is_clean());
        });
    }

    #[test]
    fn deleting_a_folder_can_keep_its_sessions() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let session = store.create_session(Some(folder.id()), "keep me");

            store.delete_folder(folder.id(), true);

            let layout = store.layout();
            assert!(layout.folders.is_empty());
            assert_eq!(layout.scratch.len(), 1);
            assert_eq!(layout.scratch[0].name(), "keep me");
            assert_eq!(layout.scratch[0].id(), session.id());
        });
    }

    #[test]
    fn deleting_a_folder_can_take_its_sessions_with_it() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            store.create_session(Some(folder.id()), "goes too");

            store.delete_folder(folder.id(), false);

            assert!(store.layout().is_empty());
            assert!(store.tidy().is_clean());
        });
    }

    #[test]
    fn a_session_colour_overrides_its_folder() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            folder.set_colour(Some("cyan"));
            let inherits = store.create_session(Some(folder.id()), "inherits");
            let overrides = store.create_session(Some(folder.id()), "overrides");
            overrides.set_colour(Some("red"));

            assert_eq!(store.resolved_colour(&inherits).as_deref(), Some("cyan"));
            assert_eq!(store.resolved_colour(&overrides).as_deref(), Some("red"));
        });
    }

    #[test]
    fn an_unfiled_session_has_no_colour_to_inherit() {
        with_store(|store| {
            let session = store.create_session(None, "plain");
            assert!(store.resolved_colour(&session).is_none());
        });
    }

    #[test]
    fn tidy_adopts_a_session_that_belongs_nowhere() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let session = store.create_session(Some(folder.id()), "orphan");
            // Simulate a write interrupted between the two keys.
            folder.set_session_ids(&[]);

            let report = store.tidy();

            assert_eq!(report.adopted, 1);
            assert_eq!(report.dangling, 0);
            let layout = store.layout();
            assert_eq!(layout.scratch.len(), 1);
            assert_eq!(layout.scratch[0].id(), session.id());
            assert_eq!(layout.scratch[0].name(), "orphan");
        });
    }

    #[test]
    fn tidy_drops_a_reference_to_a_session_that_does_not_exist() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            folder.set_session_ids(&["not-a-real-id".to_owned()]);

            let report = store.tidy();

            assert_eq!(report.dangling, 1);
            assert_eq!(report.adopted, 0);
            assert!(folder.session_ids().is_empty());
        });
    }

    #[test]
    fn tidy_is_idempotent() {
        with_store(|store| {
            let folder = store.create_folder("Work");
            let session = store.create_session(Some(folder.id()), "orphan");
            folder.set_session_ids(&[]);

            assert!(!store.tidy().is_clean());
            assert!(store.tidy().is_clean(), "a tidy tree needs no repair");
            assert_eq!(store.layout().scratch[0].id(), session.id());
        });
    }

    #[test]
    fn every_editable_setting_survives_a_round_trip() {
        with_store(|store| {
            let session = store.create_session(None, "everything");

            session.set_login_shell(true);
            session.set_restart(RestartPolicy::Always);
            session.set_confirm_close(true);
            session.set_ssh_port(2222);
            session.set_ssh_user("dusan");
            session.set_container_autostart(true);
            session.set_escalation_user("postgres");
            session.set_cwd_string("/srv");

            let reread = store.session(session.id());
            assert!(reread.login_shell());
            assert_eq!(reread.restart(), RestartPolicy::Always);
            assert!(reread.confirm_close_setting());
            assert_eq!(reread.ssh_port(), 2222);
            assert_eq!(reread.ssh_user(), "dusan");
            assert!(reread.container_autostart());
            assert_eq!(reread.escalation_user(), "postgres");
            assert_eq!(reread.cwd().as_deref(), Some("/srv"));

            session.set_cwd_string("");
            assert!(
                store.session(session.id()).cwd().is_none(),
                "an empty directory means the home directory"
            );
        });
    }

    #[test]
    fn an_impossible_port_is_brought_into_range() {
        with_store(|store| {
            let session = store.create_session(None, "port");
            session.set_ssh_port(0);
            assert_eq!(session.ssh_port(), 1, "zero is not a port");
        });
    }

    #[test]
    fn a_root_session_always_confirms_before_closing() {
        with_store(|store| {
            let session = store.create_session(None, "root shell");
            assert!(!session.confirm_close());

            session.set_kind(SessionKind::Root);
            assert!(
                session.confirm_close(),
                "closing a root session by accident must not be possible"
            );
        });
    }

    #[test]
    fn a_root_session_does_not_autostart_without_being_asked_twice() {
        with_store(|store| {
            let session = store.create_session(None, "root shell");
            session.set_autostart(true);
            assert!(session.may_autostart(), "an ordinary session is enough");

            session.set_kind(SessionKind::Root);
            assert!(
                !session.may_autostart(),
                "a privilege prompt must not appear unasked at login"
            );

            session.set_allow_privileged_autostart(true);
            assert!(session.may_autostart(), "explicit permission is honoured");
        });
    }

    #[test]
    fn a_session_that_is_not_set_to_autostart_never_does() {
        with_store(|store| {
            let session = store.create_session(None, "manual");
            assert!(!session.may_autostart());

            session.set_kind(SessionKind::Root);
            session.set_allow_privileged_autostart(true);
            assert!(
                !session.may_autostart(),
                "permission is not a request to start"
            );
        });
    }

    #[test]
    fn appearance_overrides_default_to_following_the_application() {
        with_store(|store| {
            let session = store.create_session(None, "plain");
            assert!(session.font_override().is_none());
            assert!(session.palette_override().is_none());

            session.set_font_override(Some("Fira Code 13"));
            session.set_palette_override(Some("nord"));

            let reread = store.session(session.id());
            assert_eq!(reread.font_override().as_deref(), Some("Fira Code 13"));
            assert_eq!(reread.palette_override().as_deref(), Some("nord"));

            session.set_font_override(None);
            session.set_palette_override(None);
            assert!(store.session(session.id()).font_override().is_none());
            assert!(store.session(session.id()).palette_override().is_none());
        });
    }

    #[test]
    fn a_scrollback_override_is_absent_until_it_is_set() {
        with_store(|store| {
            let session = store.create_session(None, "scrolling");
            assert!(
                session.scrollback_override().is_none(),
                "by default a session follows the preferences"
            );

            session.set_scrollback_override(Some(5_000));
            assert_eq!(
                store.session(session.id()).scrollback_override(),
                Some(5_000)
            );

            session.set_scrollback_override(Some(-1));
            assert_eq!(
                store.session(session.id()).scrollback_override(),
                Some(-1),
                "unlimited is a value, not an absence"
            );

            session.set_scrollback_override(None);
            assert!(store.session(session.id()).scrollback_override().is_none());
        });
    }

    #[test]
    fn a_nonsensical_scrollback_override_is_brought_into_range() {
        with_store(|store| {
            let session = store.create_session(None, "scrolling");
            session.set_scrollback_override(Some(-99));

            assert_eq!(
                store.session(session.id()).scrollback_override(),
                Some(-1),
                "anything below unlimited is unlimited"
            );
        });
    }

    #[test]
    fn ssh_and_container_settings_survive_a_round_trip() {
        with_store(|store| {
            let session = store.create_session(None, "remote");
            session.set_kind(SessionKind::Ssh);
            session.set_ssh_host("example.com");

            let reread = store.session(session.id());
            assert_eq!(reread.ssh_host(), "example.com");
            assert_eq!(reread.ssh_port(), 22, "the default port applies");
            assert!(reread.ssh_user().is_empty(), "empty means ssh decides");

            session.set_kind(SessionKind::Container);
            session.set_container_runtime(ContainerRuntime::Toolbox);
            session.set_container_name("fedora-toolbox-44");

            let reread = store.session(session.id());
            assert_eq!(reread.container_runtime(), ContainerRuntime::Toolbox);
            assert_eq!(reread.container_name(), "fedora-toolbox-44");
        });
    }

    #[test]
    fn a_root_session_becomes_root_unless_told_otherwise() {
        with_store(|store| {
            let session = store.create_session(None, "privileged");
            assert_eq!(
                session.escalation(),
                Escalation::Sudo,
                "the predictable one"
            );
            assert_eq!(session.escalation_user(), "root");

            session.set_escalation(Escalation::Run0);
            assert_eq!(store.session(session.id()).escalation(), Escalation::Run0);
        });
    }

    #[test]
    fn unknown_runtimes_and_escalations_fall_back() {
        assert_eq!(
            ContainerRuntime::from_nick("from-the-future"),
            ContainerRuntime::Podman
        );
        assert_eq!(Escalation::from_nick("from-the-future"), Escalation::Sudo);
    }

    #[test]
    fn every_session_kind_has_an_icon_and_survives_a_round_trip() {
        with_store(|store| {
            let session = store.create_session(None, "kinds");
            for kind in [
                SessionKind::Local,
                SessionKind::Ssh,
                SessionKind::Container,
                SessionKind::Root,
            ] {
                session.set_kind(kind);
                assert_eq!(store.session(session.id()).kind(), kind);
                assert!(!kind.icon_name().is_empty());
            }
        });
    }

    #[test]
    fn an_unknown_kind_or_policy_falls_back_instead_of_failing() {
        assert_eq!(
            SessionKind::from_nick("from-the-future"),
            SessionKind::Local
        );
        assert_eq!(
            RestartPolicy::from_nick("from-the-future"),
            RestartPolicy::Never
        );
    }

    #[test]
    fn a_nameless_session_still_shows_something() {
        with_store(|store| {
            let session = store.create_session(None, "");
            assert_eq!(session.name(), "Untitled");
        });
    }
}
