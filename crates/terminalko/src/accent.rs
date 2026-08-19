//! Session accent colours.
//!
//! Accents are stored as names, never as hex, so that a session keeps its
//! identity across light and dark themes while the colour that is actually
//! drawn can differ. The CSS is generated once per theme change; see
//! `docs/spec/session-sidebar.md`.

use std::cell::RefCell;

use adw::prelude::*;
use gtk::gdk;

/// One named accent with its light and dark renderings.
#[derive(Debug, Clone, Copy)]
pub struct Accent {
    pub name: &'static str,
    /// Shown against a dark background.
    pub night: &'static str,
    /// Shown against a light background, darkened for contrast.
    pub day: &'static str,
}

impl Accent {
    #[must_use]
    pub fn hex(&self, dark: bool) -> &'static str {
        if dark { self.night } else { self.day }
    }

    /// The CSS class that carries this accent.
    #[must_use]
    pub fn css_class(&self) -> String {
        format!("tk-accent-{}", self.name)
    }
}

/// Every accent a session may use, in picker order.
pub const ACCENTS: &[Accent] = &[
    Accent {
        name: "red",
        night: "#ff6b6b",
        day: "#c93b3b",
    },
    Accent {
        name: "orange",
        night: "#ff9f5a",
        day: "#c2622a",
    },
    Accent {
        name: "amber",
        night: "#ffb703",
        day: "#a86a00",
    },
    Accent {
        name: "green",
        night: "#52d273",
        day: "#2e8b4a",
    },
    Accent {
        name: "teal",
        night: "#3ecfb2",
        day: "#00857f",
    },
    Accent {
        name: "cyan",
        night: "#4cc9f0",
        day: "#0a7ea4",
    },
    Accent {
        name: "blue",
        night: "#7aa2f7",
        day: "#2f5fd0",
    },
    Accent {
        name: "purple",
        night: "#b388ff",
        day: "#6b3fc4",
    },
    Accent {
        name: "pink",
        night: "#ff7ab6",
        day: "#c2447d",
    },
];

/// Looks an accent up by name. Unknown names resolve to `None` so that a value
/// from a newer version, or a hand-edited one, simply shows no accent.
#[must_use]
pub fn by_name(name: &str) -> Option<&'static Accent> {
    ACCENTS.iter().find(|accent| accent.name == name)
}

/// The CSS class for a name, if it is a known accent.
#[must_use]
pub fn css_class(name: Option<&str>) -> Option<String> {
    by_name(name?).map(Accent::css_class)
}

/// Builds the stylesheet for the current theme.
#[must_use]
pub fn stylesheet(dark: bool) -> String {
    let mut css = String::from(
        "\
.tk-state-dot {
  min-width: 10px;
  min-height: 10px;
  border-radius: 9999px;
  background: alpha(currentColor, 0.25);
}

.tk-state-dot.tk-running {
  background: alpha(currentColor, 0.7);
}
",
    );

    for accent in ACCENTS {
        let hex = accent.hex(dark);
        let class = accent.css_class();
        css.push_str(&format!(
            "
.{class}.tk-state-dot.tk-running {{
  background: {hex};
}}

.{class}.tk-page {{
  box-shadow: inset 4px 0 0 {hex};
}}
"
        ));
    }

    css
}

/// Installs the generated stylesheet and keeps it in step with the desktop
/// light/dark preference.
pub fn install(display: &gdk::Display) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&stylesheet(adw::StyleManager::default().is_dark()));

    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    // Keep one provider and reload it, rather than stacking a new provider on
    // every theme change.
    PROVIDER.with_borrow_mut(|held| *held = Some(provider));

    adw::StyleManager::default().connect_dark_notify(|manager| {
        PROVIDER.with_borrow(|provider| {
            if let Some(provider) = provider {
                provider.load_from_string(&stylesheet(manager.is_dark()));
            }
        });
    });
}

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// The suffix shown at the end of a sidebar row: a bell when the session rang
/// while you were elsewhere, and a dot for whether it is running.
#[must_use]
pub fn row_suffix(accent: Option<&str>, running: bool, rang: bool) -> gtk::Widget {
    if !rang {
        return state_dot(accent, running);
    }

    let box_ = gtk::Box::builder()
        .spacing(6)
        .valign(gtk::Align::Center)
        .build();

    let bell = gtk::Image::from_icon_name("bell-outline-symbolic");
    bell.add_css_class("accent");
    bell.set_tooltip_text(Some("This session rang"));
    box_.append(&bell);
    box_.append(&state_dot(accent, running));

    box_.upcast()
}

/// A small round widget showing whether a session is running, tinted with its
/// accent.
#[must_use]
pub fn state_dot(accent: Option<&str>, running: bool) -> gtk::Widget {
    let dot = gtk::Box::builder()
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .build();

    dot.add_css_class("tk-state-dot");
    if running {
        dot.add_css_class("tk-running");
    }
    if let Some(class) = css_class(accent) {
        dot.add_css_class(&class);
    }

    dot.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_accents_resolve() {
        assert_eq!(by_name("cyan").map(|accent| accent.name), Some("cyan"));
        assert_eq!(css_class(Some("cyan")).as_deref(), Some("tk-accent-cyan"));
    }

    #[test]
    fn unknown_and_absent_accents_resolve_to_nothing() {
        assert!(by_name("chartreuse").is_none());
        assert!(css_class(Some("chartreuse")).is_none());
        assert!(css_class(None).is_none());
    }

    #[test]
    fn accent_names_are_unique() {
        let mut names: Vec<&str> = ACCENTS.iter().map(|accent| accent.name).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "accent names must be unique");
    }

    #[test]
    fn every_accent_appears_in_both_stylesheets() {
        for dark in [true, false] {
            let css = stylesheet(dark);
            for accent in ACCENTS {
                assert!(
                    css.contains(&accent.css_class()),
                    "{} missing from stylesheet",
                    accent.name
                );
                assert!(
                    css.contains(accent.hex(dark)),
                    "{} has no colour for dark={dark}",
                    accent.name
                );
            }
        }
    }

    #[test]
    fn day_and_night_renderings_differ() {
        for accent in ACCENTS {
            assert_ne!(
                accent.day, accent.night,
                "{} would look the same in both themes",
                accent.name
            );
        }
    }

    #[test]
    fn every_colour_is_a_six_digit_hex() {
        for accent in ACCENTS {
            for hex in [accent.day, accent.night] {
                assert!(
                    hex.len() == 7 && hex.starts_with('#'),
                    "{hex} is not #rrggbb"
                );
                assert!(hex[1..].chars().all(|c| c.is_ascii_hexdigit()));
            }
        }
    }
}
