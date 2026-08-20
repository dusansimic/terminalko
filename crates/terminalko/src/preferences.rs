//! Application preferences.
//!
//! Like the session editor, changes apply as they are made: GSettings is the
//! truth and every open terminal is already watching it, so a confirmation step
//! would only delay what the user can already see happening.

use std::cell::Cell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use terminalko_config::{CursorBlink, CursorShape, Settings, Theme};

use crate::palette;

/// Seconds in a minute, since the agent is configured in seconds and asked about
/// in minutes.
const MINUTE: u32 = 60;

/// What the *Surviving Logout* row offers to copy. `loginctl` defaults to the
/// calling user, so no name belongs in it.
const LINGER_COMMAND: &str = "loginctl enable-linger";

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/me/dusansimic/terminalko/preferences.ui")]
    pub struct TkPreferences {
        #[template_child]
        pub system_font_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub font_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub font_button: TemplateChild<gtk::FontDialogButton>,
        #[template_child]
        pub palette_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub theme_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub transparency_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub cursor_shape_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub cursor_blink_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub unlimited_scrollback_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub scrollback_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub audible_bell_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub visual_bell_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub paste_guard_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub idle_timeout_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub linger_copy_button: TemplateChild<gtk::Button>,

        pub settings: Settings,
        /// Set while filling the dialog in, so that showing a value does not
        /// write it back.
        pub loading: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TkPreferences {
        const NAME: &'static str = "TkPreferences";
        type Type = super::TkPreferences;
        type ParentType = adw::PreferencesDialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TkPreferences {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup();
            obj.load();
            obj.connect_rows();
        }
    }

    impl WidgetImpl for TkPreferences {}
    impl AdwDialogImpl for TkPreferences {}
    impl PreferencesDialogImpl for TkPreferences {}
}

glib::wrapper! {
    pub struct TkPreferences(ObjectSubclass<imp::TkPreferences>)
        @extends adw::PreferencesDialog, adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for TkPreferences {
    fn default() -> Self {
        Self::new()
    }
}

impl TkPreferences {
    #[must_use]
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Fills in the choices that come from code rather than the template.
    fn setup(&self) {
        let palettes = gtk::StringList::new(&[]);
        for entry in palette::all() {
            palettes.append(entry.name);
        }
        self.imp().palette_row.set_model(Some(&palettes));
    }

    fn load(&self) {
        let imp = self.imp();
        let settings = &imp.settings;
        imp.loading.set(true);

        imp.system_font_row.set_active(settings.use_system_font());
        imp.font_row.set_sensitive(!settings.use_system_font());
        imp.font_button
            .set_font_desc(&gtk::pango::FontDescription::from_string(&settings.font()));

        imp.palette_row
            .set_selected(palette_position(&settings.palette()));
        imp.theme_row.set_selected(theme_position(settings.theme()));

        imp.transparency_row
            .set_value((settings.transparency() * 100.0).round());

        imp.cursor_shape_row
            .set_selected(cursor_shape_position(settings.cursor_shape()));
        imp.cursor_blink_row
            .set_selected(cursor_blink_position(settings.cursor_blink()));

        let unlimited = settings.scrollback_lines() < 0;
        imp.unlimited_scrollback_row.set_active(unlimited);
        imp.scrollback_row.set_sensitive(!unlimited);
        #[expect(clippy::cast_precision_loss, reason = "a line count is small enough")]
        imp.scrollback_row.set_value(if unlimited {
            10_000.0
        } else {
            settings.scrollback_lines() as f64
        });

        imp.audible_bell_row.set_active(settings.audible_bell());
        imp.visual_bell_row.set_active(settings.visual_bell());
        imp.paste_guard_row.set_active(settings.paste_guard());

        imp.idle_timeout_row.set_value(f64::from(
            settings.agent_idle_timeout().max(MINUTE) / MINUTE,
        ));

        imp.loading.set(false);
    }

    fn apply(&self, change: impl Fn(&Settings)) {
        if self.imp().loading.get() {
            return;
        }
        change(&self.imp().settings);
    }

    fn connect_rows(&self) {
        let imp = self.imp();

        imp.system_font_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let active = row.is_active();
                dialog.apply(|settings| settings.set_use_system_font(active));
                dialog.imp().font_row.set_sensitive(!active);
            }
        ));

        imp.font_button.connect_font_desc_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |button| {
                let Some(description) = button.font_desc() else {
                    return;
                };
                let font = description.to_string();
                dialog.apply(|settings| settings.set_font(&font));
            }
        ));

        imp.palette_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let chosen = palette::all()
                    .get(usize::try_from(row.selected()).unwrap_or(0))
                    .map_or(palette::DEFAULT_ID, |entry| entry.id);
                dialog.apply(|settings| settings.set_palette(chosen));
            }
        ));

        imp.theme_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let theme = theme_at(row.selected());
                dialog.apply(|settings| settings.set_theme(theme));
            }
        ));

        imp.transparency_row.connect_value_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let fraction = row.value() / 100.0;
                dialog.apply(|settings| settings.set_transparency(fraction));
            }
        ));

        imp.cursor_shape_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let shape = cursor_shape_at(row.selected());
                dialog.apply(|settings| settings.set_cursor_shape(shape));
            }
        ));

        imp.cursor_blink_row.connect_selected_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let blink = cursor_blink_at(row.selected());
                dialog.apply(|settings| settings.set_cursor_blink(blink));
            }
        ));

        imp.unlimited_scrollback_row
            .connect_active_notify(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |row| {
                    let unlimited = row.is_active();
                    let lines = lines_from(&dialog.imp().scrollback_row);

                    dialog.apply(|settings| {
                        settings.set_scrollback_lines(if unlimited { -1 } else { lines });
                    });
                    dialog.imp().scrollback_row.set_sensitive(!unlimited);
                }
            ));

        imp.scrollback_row.connect_value_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                if dialog.imp().unlimited_scrollback_row.is_active() {
                    return;
                }
                let lines = lines_from(row);
                dialog.apply(|settings| settings.set_scrollback_lines(lines));
            }
        ));

        imp.audible_bell_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let active = row.is_active();
                dialog.apply(|settings| settings.set_audible_bell(active));
            }
        ));

        imp.visual_bell_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let active = row.is_active();
                dialog.apply(|settings| settings.set_visual_bell(active));
            }
        ));

        imp.paste_guard_row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let active = row.is_active();
                dialog.apply(|settings| settings.set_paste_guard(active));
            }
        ));

        imp.idle_timeout_row.connect_value_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the adjustment is bounded to 1..=1440"
                )]
                let minutes = row.value() as u32;
                dialog.apply(|settings| settings.set_agent_idle_timeout(minutes * MINUTE));
            }
        ));

        // Copied, never run: lingering is a change to the login manager's
        // policy behind polkit, and a terminal that made it silently would be
        // doing something the user did not ask for.
        imp.linger_copy_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |button| {
                button.clipboard().set_text(LINGER_COMMAND);
                dialog.add_toast(adw::Toast::new("Copied"));
            }
        ));
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the adjustment is bounded to 0..=1000000"
)]
fn lines_from(row: &adw::SpinRow) -> i32 {
    row.value() as i32
}

fn palette_position(id: &str) -> u32 {
    let position = palette::all().iter().position(|entry| entry.id == id);
    u32::try_from(position.unwrap_or(0)).unwrap_or(0)
}

fn theme_position(theme: Theme) -> u32 {
    match theme {
        Theme::Auto => 0,
        Theme::Day => 1,
        Theme::Night => 2,
    }
}

fn theme_at(position: u32) -> Theme {
    match position {
        1 => Theme::Day,
        2 => Theme::Night,
        _ => Theme::Auto,
    }
}

fn cursor_shape_position(shape: CursorShape) -> u32 {
    match shape {
        CursorShape::Block => 0,
        CursorShape::IBeam => 1,
        CursorShape::Underline => 2,
    }
}

fn cursor_shape_at(position: u32) -> CursorShape {
    match position {
        1 => CursorShape::IBeam,
        2 => CursorShape::Underline,
        _ => CursorShape::Block,
    }
}

fn cursor_blink_position(blink: CursorBlink) -> u32 {
    match blink {
        CursorBlink::System => 0,
        CursorBlink::On => 1,
        CursorBlink::Off => 2,
    }
}

fn cursor_blink_at(position: u32) -> CursorBlink {
    match position {
        1 => CursorBlink::On,
        2 => CursorBlink::Off,
        _ => CursorBlink::System,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_maps_both_ways() {
        for theme in [Theme::Auto, Theme::Day, Theme::Night] {
            assert_eq!(theme_at(theme_position(theme)), theme);
        }

        for shape in [
            CursorShape::Block,
            CursorShape::IBeam,
            CursorShape::Underline,
        ] {
            assert_eq!(cursor_shape_at(cursor_shape_position(shape)), shape);
        }

        for blink in [CursorBlink::System, CursorBlink::On, CursorBlink::Off] {
            assert_eq!(cursor_blink_at(cursor_blink_position(blink)), blink);
        }
    }

    #[test]
    fn a_position_out_of_range_falls_back() {
        assert_eq!(theme_at(99), Theme::Auto);
        assert_eq!(cursor_shape_at(99), CursorShape::Block);
        assert_eq!(cursor_blink_at(99), CursorBlink::System);
        assert_eq!(palette_position("no-such-palette"), 0);
    }

    #[test]
    fn every_palette_can_be_chosen() {
        for (index, entry) in palette::all().iter().enumerate() {
            assert_eq!(
                palette_position(entry.id),
                u32::try_from(index).expect("a small index")
            );
        }
    }
}
