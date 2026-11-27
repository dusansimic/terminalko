//! The dialog that creates a workspace or edits one.
//!
//! It only collects and checks values; what happens to them is the caller's
//! business, passed in as a closure, so the same dialog serves both.

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use terminalko_config::{Workspace, WorkspaceDraft, next_colour};

use crate::accent::ACCENTS;
use crate::cwd::expand_tilde;

type OnSave = Box<dyn Fn(WorkspaceDraft)>;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/workspace_dialog.ui")]
    pub struct TkWorkspaceDialog {
        #[template_child]
        pub name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub description_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub cwd_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub browse_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub colour_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,

        /// One toggle per accent, in picker order.
        pub swatches: OnceCell<Vec<(&'static str, gtk::ToggleButton)>>,
        pub on_save: RefCell<Option<OnSave>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkWorkspaceDialog {
        const NAME: &'static str = "TkWorkspaceDialog";
        type Type = super::TkWorkspaceDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TkWorkspaceDialog {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }

    impl WidgetImpl for TkWorkspaceDialog {}
    impl AdwDialogImpl for TkWorkspaceDialog {}
}

glib::wrapper! {
    pub struct TkWorkspaceDialog(ObjectSubclass<imp::TkWorkspaceDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl TkWorkspaceDialog {
    /// A dialog for a new workspace. Its colour starts as the one the other
    /// workspaces use least.
    pub fn create(existing_colours: &[String], on_save: impl Fn(WorkspaceDraft) + 'static) -> Self {
        Self::build(
            "New Workspace",
            "_Create",
            &WorkspaceDraft {
                name: String::new(),
                description: String::new(),
                cwd: String::new(),
                colour: next_colour(existing_colours),
            },
            Box::new(on_save),
        )
    }

    /// A dialog for changing an existing workspace.
    pub fn edit(workspace: &Workspace, on_save: impl Fn(WorkspaceDraft) + 'static) -> Self {
        Self::build(
            "Workspace Settings",
            "_Save",
            &WorkspaceDraft {
                name: workspace.name(),
                description: workspace.description(),
                cwd: workspace.cwd(),
                colour: workspace.colour(),
            },
            Box::new(on_save),
        )
    }

    fn build(title: &str, action: &str, draft: &WorkspaceDraft, on_save: OnSave) -> Self {
        let dialog: Self = glib::Object::builder().property("title", title).build();
        let imp = dialog.imp();

        imp.save_button.set_label(action);
        imp.on_save.replace(Some(on_save));

        imp.name_row.set_text(&draft.name);
        imp.description_row.set_text(&draft.description);
        imp.cwd_row.set_text(&draft.cwd);
        dialog.select_colour(&draft.colour);

        dialog.validate();
        dialog
    }

    fn setup(&self) {
        let imp = self.imp();

        let mut first: Option<gtk::ToggleButton> = None;
        let mut swatches = Vec::new();
        for accent in ACCENTS {
            let name = accent.name;
            let label = capitalise(name);

            let swatch = gtk::ToggleButton::new();
            swatch.add_css_class("tk-colour-swatch");
            swatch.add_css_class(&accent.css_class());
            swatch.set_tooltip_text(Some(&label));
            swatch.update_property(&[gtk::accessible::Property::Label(&label)]);
            // Grouping makes them behave as radio buttons: choosing one releases
            // the others, and one cannot be switched off.
            swatch.set_group(first.as_ref());
            first.get_or_insert_with(|| swatch.clone());

            imp.colour_box.append(&swatch);
            swatches.push((name, swatch));
        }
        imp.swatches
            .set(swatches)
            .expect("the swatches are made once");

        for row in [&*imp.name_row, &*imp.cwd_row] {
            row.connect_changed(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.validate()
            ));
        }

        imp.cancel_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                dialog.close();
            }
        ));

        imp.save_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.save()
        ));

        imp.browse_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.browse()
        ));
    }

    fn select_colour(&self, colour: &str) {
        if let Some((_, swatch)) = self
            .imp()
            .swatches
            .get()
            .and_then(|swatches| swatches.iter().find(|(name, _)| *name == colour))
        {
            swatch.set_active(true);
        }
    }

    fn colour(&self) -> String {
        self.imp()
            .swatches
            .get()
            .and_then(|swatches| swatches.iter().find(|(_, swatch)| swatch.is_active()))
            .map_or_else(|| ACCENTS[0].name, |(name, _)| name)
            .to_owned()
    }

    /// Marks what is wrong and only lets the primary button through once nothing
    /// is.
    fn validate(&self) {
        let imp = self.imp();

        let name_ok = name_is_valid(&imp.name_row.text());
        let cwd_ok = cwd_is_valid(&imp.cwd_row.text(), &glib::home_dir());

        set_error(&imp.name_row, !name_ok);
        set_error(&imp.cwd_row, !cwd_ok);
        imp.save_button.set_sensitive(name_ok && cwd_ok);
    }

    fn save(&self) {
        let imp = self.imp();
        let cwd = imp.cwd_row.text();
        let cwd = cwd.trim();

        if !name_is_valid(&imp.name_row.text()) || !cwd_is_valid(cwd, &glib::home_dir()) {
            return;
        }

        let cwd = if cwd.is_empty() {
            String::new()
        } else {
            expand_tilde(cwd, &glib::home_dir())
                .to_string_lossy()
                .into_owned()
        };

        let draft = WorkspaceDraft {
            name: imp.name_row.text().trim().to_owned(),
            description: imp.description_row.text().trim().to_owned(),
            cwd,
            colour: self.colour(),
        };

        if let Some(on_save) = imp.on_save.borrow().as_ref() {
            on_save(draft);
        }
        self.close();
    }

    fn browse(&self) {
        let current = self.imp().cwd_row.text();
        let home = glib::home_dir();
        let start = expand_tilde(current.trim(), &home);
        let start = if current.trim().is_empty() || !start.is_dir() {
            home
        } else {
            start
        };

        let chooser = gtk::FileDialog::builder()
            .title("Choose a Directory")
            .initial_folder(&gio::File::for_path(start))
            .build();

        let parent = self.root().and_downcast::<gtk::Window>();
        chooser.select_folder(
            parent.as_ref(),
            None::<&gio::Cancellable>,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |result| {
                    // Dismissing the chooser is not an error worth showing.
                    if let Some(path) = result.ok().and_then(|folder| folder.path()) {
                        dialog.imp().cwd_row.set_text(&path.to_string_lossy());
                    }
                }
            ),
        );
    }
}

fn set_error(row: &adw::EntryRow, error: bool) {
    if error {
        row.add_css_class("error");
    } else {
        row.remove_css_class("error");
    }
}

fn capitalise(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn name_is_valid(name: &str) -> bool {
    !name.trim().is_empty()
}

/// Empty means home. Anything else has to be an existing directory once a
/// leading `~` is expanded, and an absolute one: a relative path would mean
/// whatever directory Terminalko was started from.
fn cwd_is_valid(cwd: &str, home: &Path) -> bool {
    let cwd = cwd.trim();
    if cwd.is_empty() {
        return true;
    }
    let expanded: PathBuf = expand_tilde(cwd, home);
    expanded.is_absolute() && expanded.is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_needs_something_besides_spaces() {
        assert!(name_is_valid("Home"));
        assert!(!name_is_valid(""));
        assert!(!name_is_valid("  \t"));
    }

    #[test]
    fn an_empty_directory_is_valid() {
        assert!(cwd_is_valid("", Path::new("/")));
        assert!(cwd_is_valid("   ", Path::new("/")));
    }

    #[test]
    fn a_directory_must_exist_and_be_absolute() {
        let home = Path::new("/");
        assert!(cwd_is_valid("/tmp", home));
        assert!(cwd_is_valid("~", home));
        assert!(!cwd_is_valid("/no/such/terminalko/dir", home));
        assert!(!cwd_is_valid("tmp", home));
    }

    #[test]
    fn colour_names_are_capitalised() {
        assert_eq!(capitalise("blue"), "Blue");
        assert_eq!(capitalise(""), "");
    }
}
