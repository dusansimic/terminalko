//! The session editor.
//!
//! Changes apply as they are made, because the configuration is the truth and
//! there is nowhere else to keep a draft. Which groups are shown follows the
//! session's type, so the dialog only ever asks for settings that mean something.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use terminalko_config::{ContainerRuntime, Escalation, RestartPolicy, Session, SessionKind};

use terminalko_agent::shell_quote;

use crate::accent;

/// Colour choices, in the order the dialog offers them. The first is "no
/// colour".
fn colour_names() -> Vec<&'static str> {
    std::iter::once("none")
        .chain(accent::ACCENTS.iter().map(|accent| accent.name))
        .collect()
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/session_editor.ui")]
    pub struct TkSessionEditor {
        #[template_child]
        pub name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub type_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub colour_row: TemplateChild<adw::ComboRow>,

        #[template_child]
        pub command_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub command_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub cwd_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub login_shell_row: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub font_override_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub palette_override_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub scrollback_override_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub scrollback_lines_row: TemplateChild<adw::SpinRow>,

        #[template_child]
        pub ssh_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub ssh_host_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub ssh_port_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub ssh_user_row: TemplateChild<adw::EntryRow>,

        #[template_child]
        pub container_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub runtime_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub container_name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub container_autostart_row: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub root_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub escalation_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub escalation_user_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub privileged_autostart_row: TemplateChild<adw::SwitchRow>,

        #[template_child]
        pub autostart_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub persistent_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub restart_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub confirm_close_row: TemplateChild<adw::SwitchRow>,

        pub session: RefCell<Option<Session>>,
        /// Set while the dialog is being filled in, so that putting a value into
        /// a row does not write it straight back.
        pub loading: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkSessionEditor {
        const NAME: &'static str = "TkSessionEditor";
        type Type = super::TkSessionEditor;
        type ParentType = adw::PreferencesDialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TkSessionEditor {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }

    impl WidgetImpl for TkSessionEditor {}
    impl AdwDialogImpl for TkSessionEditor {}
    impl PreferencesDialogImpl for TkSessionEditor {}
}

glib::wrapper! {
    pub struct TkSessionEditor(ObjectSubclass<imp::TkSessionEditor>)
        @extends adw::PreferencesDialog, adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TkSessionEditor {
    /// Builds an editor for a session and fills it in.
    #[must_use]
    pub fn new(session: &Session) -> Self {
        let editor: Self = glib::Object::new();
        editor.load(session);
        editor
    }

    /// Sets the colour choices, which come from the accent table rather than the
    /// template.
    fn setup(&self) {
        let names = gtk::StringList::new(&[]);
        for name in colour_names() {
            names.append(&pretty(name));
        }
        self.imp().colour_row.set_model(Some(&names));

        // "Default" first, then every palette: a session follows the application
        // preference unless it says otherwise.
        let palettes = gtk::StringList::new(&["Default"]);
        for entry in crate::palette::all() {
            palettes.append(entry.name);
        }
        self.imp().palette_override_row.set_model(Some(&palettes));

        self.connect_rows();
    }

    fn load(&self, session: &Session) {
        let imp = self.imp();
        imp.loading.set(true);

        imp.name_row.set_text(&session.name());
        imp.type_row.set_selected(kind_position(session.kind()));

        let colour = session.colour().unwrap_or_else(|| "none".to_owned());
        let position = colour_names()
            .iter()
            .position(|name| *name == colour)
            .unwrap_or(0);
        imp.colour_row
            .set_selected(u32::try_from(position).unwrap_or(0));

        imp.font_override_row
            .set_text(&session.font_override().unwrap_or_default());
        imp.palette_override_row
            .set_selected(palette_override_position(
                session.palette_override().as_deref(),
            ));

        // Shown quoted, so an argument containing a space comes back as one.
        imp.command_row.set_text(&shell_quote::quote_all(
            session.command().iter().map(String::as_str),
        ));
        imp.cwd_row.set_text(&session.cwd().unwrap_or_default());
        imp.login_shell_row.set_active(session.login_shell());

        imp.ssh_host_row.set_text(&session.ssh_host());
        imp.ssh_port_row.set_value(f64::from(session.ssh_port()));
        imp.ssh_user_row.set_text(&session.ssh_user());

        imp.runtime_row
            .set_selected(runtime_position(session.container_runtime()));
        imp.container_name_row.set_text(&session.container_name());
        imp.container_autostart_row
            .set_active(session.container_autostart());

        imp.escalation_row
            .set_selected(escalation_position(session.escalation()));
        imp.escalation_user_row.set_text(&session.escalation_user());
        imp.privileged_autostart_row
            .set_active(session.allow_privileged_autostart());

        imp.autostart_row.set_active(session.autostart());
        imp.persistent_row.set_active(session.persistent());
        imp.restart_row
            .set_selected(restart_position(session.restart()));
        imp.confirm_close_row
            .set_active(session.confirm_close_setting());

        // A root session confirms before closing whatever this says, so the row
        // would be a lie if it stayed editable.
        let is_root = session.kind() == SessionKind::Root;
        imp.confirm_close_row.set_sensitive(!is_root);
        if is_root {
            imp.confirm_close_row.set_active(true);
        }

        *imp.session.borrow_mut() = Some(session.clone());
        imp.loading.set(false);

        self.show_groups_for(session.kind());
    }

    /// Shows only the settings that mean something for this type.
    fn show_groups_for(&self, kind: SessionKind) {
        let imp = self.imp();

        imp.ssh_group.set_visible(kind == SessionKind::Ssh);
        imp.container_group
            .set_visible(kind == SessionKind::Container);
        imp.root_group.set_visible(kind == SessionKind::Root);

        // A login shell is the shell's own idea; ssh and containers decide it
        // themselves.
        imp.login_shell_row
            .set_visible(matches!(kind, SessionKind::Local | SessionKind::Root));
    }

    fn with_session(&self, apply: impl Fn(&Session)) {
        if self.imp().loading.get() {
            return;
        }

        let session = self.imp().session.borrow().clone();
        if let Some(session) = session {
            apply(&session);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one handler per row; splitting it would only scatter the same list"
    )]
    fn connect_rows(&self) {
        let imp = self.imp();

        imp.name_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let name = row.text();
                editor.with_session(|session| session.set_name(name.trim()));
            }
        ));

        imp.type_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let kind = kind_at(row.selected());
                editor.with_session(|session| session.set_kind(kind));
                editor.show_groups_for(kind);

                // Reload so the type's own guards apply, such as a root session
                // insisting on a close confirmation.
                let session = editor.imp().session.borrow().clone();
                if let Some(session) = session {
                    editor.load(&session);
                }
            }
        ));

        imp.colour_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let names = colour_names();
                let chosen = names
                    .get(usize::try_from(row.selected()).unwrap_or(0))
                    .copied()
                    .unwrap_or("none");

                editor.with_session(|session| {
                    session.set_colour((chosen != "none").then_some(chosen));
                });
            }
        ));

        imp.command_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();

                match shell_quote::split(&text) {
                    Ok(parts) => {
                        row.remove_css_class("error");
                        row.set_tooltip_text(None);

                        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                        editor.with_session(|session| session.set_command(&parts));
                    }
                    Err(error) => {
                        // Half-typed quotes are normal while typing, so this
                        // marks the row and keeps the last good value rather than
                        // interrupting.
                        row.add_css_class("error");
                        row.set_tooltip_text(Some(&error.to_string()));
                    }
                }
            }
        ));

        imp.cwd_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();
                editor.with_session(|session| session.set_cwd_string(text.trim()));
            }
        ));

        imp.login_shell_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let active = row.is_active();
                editor.with_session(|session| session.set_login_shell(active));
            }
        ));

        imp.font_override_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();
                let font = text.trim();
                editor.with_session(|session| {
                    session.set_font_override((!font.is_empty()).then_some(font));
                });
            }
        ));

        imp.palette_override_row
            .connect_selected_notify(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |row| {
                    let chosen = palette_override_at(row.selected());
                    editor.with_session(|session| session.set_palette_override(chosen));
                }
            ));

        imp.scrollback_override_row
            .connect_active_notify(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |row| {
                    let own = row.is_active();
                    let lines = scrollback_from(&editor.imp().scrollback_lines_row);

                    editor.imp().scrollback_lines_row.set_sensitive(own);
                    editor.with_session(|session| {
                        session.set_scrollback_override(own.then_some(lines));
                    });
                }
            ));

        imp.scrollback_lines_row.connect_value_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                if !editor.imp().scrollback_override_row.is_active() {
                    return;
                }

                let lines = scrollback_from(row);
                editor.with_session(|session| session.set_scrollback_override(Some(lines)));
            }
        ));

        imp.ssh_host_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();
                editor.with_session(|session| session.set_ssh_host(text.trim()));
            }
        ));

        imp.ssh_port_row.connect_value_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the adjustment is bounded to 1..=65535"
                )]
                let port = row.value() as u32;
                editor.with_session(|session| session.set_ssh_port(port));
            }
        ));

        imp.ssh_user_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();
                editor.with_session(|session| session.set_ssh_user(text.trim()));
            }
        ));

        imp.runtime_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let runtime = runtime_at(row.selected());
                editor.with_session(|session| session.set_container_runtime(runtime));
            }
        ));

        imp.container_name_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();
                editor.with_session(|session| session.set_container_name(text.trim()));
            }
        ));

        imp.container_autostart_row
            .connect_active_notify(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |row| {
                    let active = row.is_active();
                    editor.with_session(|session| session.set_container_autostart(active));
                }
            ));

        imp.escalation_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let escalation = escalation_at(row.selected());
                editor.with_session(|session| session.set_escalation(escalation));
            }
        ));

        imp.escalation_user_row.connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let text = row.text();
                editor.with_session(|session| session.set_escalation_user(text.trim()));
            }
        ));

        imp.privileged_autostart_row
            .connect_active_notify(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |row| {
                    let active = row.is_active();
                    editor.with_session(|session| session.set_allow_privileged_autostart(active));
                }
            ));

        imp.autostart_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let active = row.is_active();
                editor.with_session(|session| session.set_autostart(active));
            }
        ));

        imp.persistent_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let active = row.is_active();
                editor.with_session(|session| session.set_persistent(active));
            }
        ));

        imp.restart_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let policy = restart_at(row.selected());
                editor.with_session(|session| session.set_restart(policy));
            }
        ));

        imp.confirm_close_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |row| {
                let active = row.is_active();
                editor.with_session(|session| session.set_confirm_close(active));
            }
        ));
    }
}

/// Turns an internal name into something to show. Accent names are single words,
/// so capitalising the first letter is enough.
fn pretty(name: &str) -> String {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => String::new(),
    }
}

/// The spinner shows zero for "keep everything", which VTE spells -1.
fn scrollback_from(row: &adw::SpinRow) -> i64 {
    let value = row.value();

    if value <= 0.0 {
        -1
    } else {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the adjustment is bounded to 0..=1000000"
        )]
        let lines = value as i64;
        lines
    }
}

/// Position of a palette override in the picker, where zero means "default".
fn palette_override_position(id: Option<&str>) -> u32 {
    let Some(id) = id else {
        return 0;
    };

    crate::palette::all()
        .iter()
        .position(|entry| entry.id == id)
        .and_then(|index| u32::try_from(index + 1).ok())
        .unwrap_or(0)
}

/// The palette a picker position means, or `None` for "default".
fn palette_override_at(position: u32) -> Option<&'static str> {
    if position == 0 {
        return None;
    }

    let index = usize::try_from(position).unwrap_or(0) - 1;
    crate::palette::all().get(index).map(|entry| entry.id)
}

fn kind_position(kind: SessionKind) -> u32 {
    match kind {
        SessionKind::Local => 0,
        SessionKind::Ssh => 1,
        SessionKind::Container => 2,
        SessionKind::Root => 3,
    }
}

fn kind_at(position: u32) -> SessionKind {
    match position {
        1 => SessionKind::Ssh,
        2 => SessionKind::Container,
        3 => SessionKind::Root,
        _ => SessionKind::Local,
    }
}

fn runtime_position(runtime: ContainerRuntime) -> u32 {
    match runtime {
        ContainerRuntime::Podman => 0,
        ContainerRuntime::Docker => 1,
        ContainerRuntime::Toolbox => 2,
        ContainerRuntime::Distrobox => 3,
    }
}

fn runtime_at(position: u32) -> ContainerRuntime {
    match position {
        1 => ContainerRuntime::Docker,
        2 => ContainerRuntime::Toolbox,
        3 => ContainerRuntime::Distrobox,
        _ => ContainerRuntime::Podman,
    }
}

fn escalation_position(escalation: Escalation) -> u32 {
    match escalation {
        Escalation::Sudo => 0,
        Escalation::Run0 => 1,
        Escalation::Pkexec => 2,
    }
}

fn escalation_at(position: u32) -> Escalation {
    match position {
        1 => Escalation::Run0,
        2 => Escalation::Pkexec,
        _ => Escalation::Sudo,
    }
}

fn restart_position(policy: RestartPolicy) -> u32 {
    match policy {
        RestartPolicy::Never => 0,
        RestartPolicy::OnFailure => 1,
        RestartPolicy::Always => 2,
    }
}

fn restart_at(position: u32) -> RestartPolicy {
    match position {
        1 => RestartPolicy::OnFailure,
        2 => RestartPolicy::Always,
        _ => RestartPolicy::Never,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_maps_both_ways() {
        for kind in [
            SessionKind::Local,
            SessionKind::Ssh,
            SessionKind::Container,
            SessionKind::Root,
        ] {
            assert_eq!(kind_at(kind_position(kind)), kind);
        }

        for runtime in [
            ContainerRuntime::Podman,
            ContainerRuntime::Docker,
            ContainerRuntime::Toolbox,
            ContainerRuntime::Distrobox,
        ] {
            assert_eq!(runtime_at(runtime_position(runtime)), runtime);
        }

        for escalation in [Escalation::Sudo, Escalation::Run0, Escalation::Pkexec] {
            assert_eq!(escalation_at(escalation_position(escalation)), escalation);
        }

        for policy in [
            RestartPolicy::Never,
            RestartPolicy::OnFailure,
            RestartPolicy::Always,
        ] {
            assert_eq!(restart_at(restart_position(policy)), policy);
        }
    }

    #[test]
    fn a_position_out_of_range_falls_back_to_the_first_choice() {
        assert_eq!(kind_at(99), SessionKind::Local);
        assert_eq!(runtime_at(99), ContainerRuntime::Podman);
        assert_eq!(escalation_at(99), Escalation::Sudo);
        assert_eq!(restart_at(99), RestartPolicy::Never);
    }

    #[test]
    fn zero_lines_means_unlimited() {
        // The mapping, without a widget: zero and anything below it are VTE's -1.
        assert_eq!(unlimited_or(0.0), -1);
        assert_eq!(unlimited_or(-5.0), -1);
        assert_eq!(unlimited_or(4_000.0), 4_000);
    }

    /// The same rule as [`scrollback_from`], without needing a widget to test it.
    fn unlimited_or(value: f64) -> i64 {
        if value <= 0.0 { -1 } else { value as i64 }
    }

    #[test]
    fn a_palette_override_maps_both_ways_with_default_first() {
        assert_eq!(palette_override_position(None), 0);
        assert_eq!(palette_override_at(0), None);

        for entry in crate::palette::all() {
            let position = palette_override_position(Some(entry.id));
            assert!(position > 0, "a palette is never in the default slot");
            assert_eq!(palette_override_at(position), Some(entry.id));
        }
    }

    #[test]
    fn an_unknown_palette_override_shows_as_default() {
        assert_eq!(palette_override_position(Some("no-such-palette")), 0);
        assert_eq!(palette_override_at(999), None);
    }

    #[test]
    fn no_colour_comes_first_and_every_accent_follows() {
        let names = colour_names();
        assert_eq!(names.first(), Some(&"none"));
        assert_eq!(names.len(), accent::ACCENTS.len() + 1);
    }

    #[test]
    fn names_are_shown_capitalised() {
        assert_eq!(pretty("cyan"), "Cyan");
        assert_eq!(pretty("none"), "None");
        assert_eq!(pretty(""), "");
    }
}
