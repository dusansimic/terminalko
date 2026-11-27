//! One workspace in the sidebar: a colour stripe and three lines of text.
//!
//! All three lines are always shown, with a stand-in when one is empty, so that
//! every row is the same height and the list does not jump as workspaces are
//! edited.

use std::cell::{OnceCell, RefCell};

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use terminalko_config::Workspace;

use crate::accent;
use crate::cwd::abbreviate_home;

/// What the sidebar and the title bar call a workspace whose name is empty.
pub const UNNAMED_WORKSPACE: &str = "Untitled";

const NO_DESCRIPTION: &str = "No description";

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/workspace_row.ui")]
    pub struct TkWorkspaceRow {
        #[template_child]
        pub stripe: TemplateChild<gtk::Box>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub attention_dot: TemplateChild<gtk::Box>,
        #[template_child]
        pub description_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub cwd_label: TemplateChild<gtk::Label>,

        pub workspace: OnceCell<Workspace>,
        /// The watch on the workspace's settings. The settings object is shared
        /// with the window, so the watch has to be removed here or it would keep
        /// calling into a row that is gone.
        pub handler: RefCell<Option<glib::SignalHandlerId>>,
        /// The accent class on the stripe, so the next one can replace it.
        pub accent_class: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkWorkspaceRow {
        const NAME: &'static str = "TkWorkspaceRow";
        type Type = super::TkWorkspaceRow;
        type ParentType = gtk::ListBoxRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TkWorkspaceRow {
        fn dispose(&self) {
            if let (Some(workspace), Some(handler)) = (self.workspace.get(), self.handler.take()) {
                workspace.settings().disconnect(handler);
            }
        }
    }

    impl WidgetImpl for TkWorkspaceRow {}
    impl ListBoxRowImpl for TkWorkspaceRow {}
}

glib::wrapper! {
    pub struct TkWorkspaceRow(ObjectSubclass<imp::TkWorkspaceRow>)
        @extends gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl TkWorkspaceRow {
    #[must_use]
    pub fn new(workspace: &Workspace) -> Self {
        let row: Self = glib::Object::new();
        let imp = row.imp();

        imp.workspace
            .set(workspace.clone())
            .expect("a row is built once");

        let handler = workspace.settings().connect_changed(
            None,
            glib::clone!(
                #[weak]
                row,
                move |_, _| row.refresh()
            ),
        );
        imp.handler.replace(Some(handler));

        row.refresh();
        row
    }

    fn workspace(&self) -> &Workspace {
        self.imp()
            .workspace
            .get()
            .expect("the workspace is set on construction")
    }

    #[must_use]
    pub fn workspace_id(&self) -> String {
        self.workspace().id().to_owned()
    }

    /// Shows or hides the mark for a tab that rang while the workspace was not
    /// being looked at.
    pub fn set_attention(&self, attention: bool) {
        self.imp().attention_dot.set_visible(attention);
    }

    /// Brings every label and the stripe in line with the stored values.
    fn refresh(&self) {
        let imp = self.imp();
        let workspace = self.workspace();

        let name = workspace.name();
        let name = if name.is_empty() {
            UNNAMED_WORKSPACE
        } else {
            &name
        };
        imp.name_label.set_label(name);

        let description = workspace.description();
        if description.is_empty() {
            imp.description_label.set_label(NO_DESCRIPTION);
            imp.description_label.add_css_class("dim-label");
            imp.description_label.add_css_class("tk-empty-description");
        } else {
            imp.description_label.set_label(&description);
            imp.description_label.remove_css_class("dim-label");
            imp.description_label
                .remove_css_class("tk-empty-description");
        }

        let cwd = workspace.cwd();
        let cwd = if cwd.is_empty() { "~" } else { &cwd };
        imp.cwd_label.set_label(&abbreviate_home(cwd));

        // The labels cut long text short; the tooltip is where all of it is.
        let description = if description.is_empty() {
            NO_DESCRIPTION
        } else {
            &description
        };
        self.set_tooltip_text(Some(&format!("{description}\n{cwd}")));

        self.set_accent(&workspace.colour());
    }

    fn set_accent(&self, colour: &str) {
        let imp = self.imp();
        let mut held = imp.accent_class.borrow_mut();

        if let Some(old) = held.take() {
            imp.stripe.remove_css_class(&old);
        }
        if let Some(class) = accent::css_class(Some(colour)) {
            imp.stripe.add_css_class(&class);
            *held = Some(class);
        }
    }
}
