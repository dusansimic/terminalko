//! The keyboard shortcuts window.
//!
//! Built in code rather than a template: the list is the same list the
//! application installs accelerators from, so writing it twice would let the two
//! drift apart. `adw::ShortcutsDialog` (libadwaita 1.8) replaces the deprecated
//! `GtkShortcutsWindow`.

/// One line of the window: what it does, and the accelerator that does it.
///
/// Accelerators are in GTK's own syntax, the same strings passed to
/// `set_accels_for_action`, so a shortcut cannot be described here differently
/// from how it is bound.
///
/// Only keyboard shortcuts belong here: `GtkShortcutLabel`, which renders these,
/// cannot express a pointer gesture, and giving it something like
/// `<Control>Button1` makes it complain — fatally, under
/// `G_DEBUG=fatal-warnings`. Ctrl-clicking a link is documented in the README
/// instead.
type Shortcut = (&'static str, &'static str);

const WORKSPACES: &[Shortcut] = &[
    ("New workspace", "<Control><Shift>n"),
    ("Workspace settings", "<Control><Shift>comma"),
    ("Next workspace", "<Alt>Down"),
    ("Previous workspace", "<Alt>Up"),
    ("Nth workspace", "<Control>1...<Control>9"),
];

/// The last six are libadwaita's own `AdwTabView` shortcuts, which Terminalko
/// leaves enabled; they are listed so they can be found, not bound here.
const TABS: &[Shortcut] = &[
    ("New tab", "<Control><Shift>t"),
    ("Close tab", "<Control><Shift>w"),
    ("Show all tabs", "<Control><Shift>o"),
    ("Cycle through tabs", "<Control>Tab"),
    ("Next tab", "<Control>Page_Down"),
    ("Previous tab", "<Control>Page_Up"),
    ("Move tab right", "<Control><Shift>Page_Down"),
    ("Move tab left", "<Control><Shift>Page_Up"),
    ("Nth tab", "<Alt>1...<Alt>9"),
];

const TERMINAL: &[Shortcut] = &[
    ("Copy", "<Control><Shift>c"),
    ("Paste", "<Control><Shift>v"),
    ("Select all", "<Control><Shift>a"),
    ("Find in output", "<Control><Shift>f"),
    ("Find next", "<Control><Shift>g"),
    ("Find previous", "<Control><Shift>h"),
];

const VIEW: &[Shortcut] = &[
    ("Zoom in", "<Control>plus"),
    ("Zoom out", "<Control>minus"),
    ("Normal size", "<Control>0"),
    ("Show or hide the sidebar", "F9"),
    ("Fullscreen", "F11"),
];

const APPLICATION: &[Shortcut] = &[
    ("Preferences", "<Control>comma"),
    ("Quit", "<Control><Shift>q"),
];

/// Builds the shortcuts window.
#[must_use]
pub fn dialog() -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();

    for (title, shortcuts) in [
        ("Workspaces", WORKSPACES),
        ("Tabs", TABS),
        ("Terminal", TERMINAL),
        ("View", VIEW),
        ("Application", APPLICATION),
    ] {
        let section = adw::ShortcutsSection::new(Some(title));
        for (description, accelerator) in shortcuts {
            section.add(adw::ShortcutsItem::new(description, accelerator));
        }
        dialog.add(section);
    }

    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether GTK can parse an accelerator.
    ///
    /// The safe wrapper asserts that GTK has been initialised, which needs a
    /// display and would keep this out of CI. Parsing an accelerator is a pure
    /// key-name lookup with no display involved, so the C function is called
    /// directly.
    fn parses(accelerator: &str) -> bool {
        use gtk::glib::translate::ToGlibPtr;

        let mut key = 0_u32;
        let mut modifiers = 0_u32;

        // SAFETY: gtk_accelerator_parse only reads the string and writes the two
        // out parameters.
        unsafe {
            gtk::ffi::gtk_accelerator_parse(accelerator.to_glib_none().0, &mut key, &mut modifiers)
                != 0
        }
    }

    fn all() -> Vec<Shortcut> {
        [WORKSPACES, TABS, TERMINAL, VIEW, APPLICATION].concat()
    }

    #[test]
    fn nothing_is_described_twice() {
        let mut descriptions: Vec<&str> = all().iter().map(|(text, _)| *text).collect();
        let count = descriptions.len();
        descriptions.sort_unstable();
        descriptions.dedup();

        assert_eq!(descriptions.len(), count, "a shortcut is listed twice");
    }

    #[test]
    fn every_line_says_something() {
        for (description, accelerator) in all() {
            assert!(!description.is_empty());
            assert!(!accelerator.is_empty(), "{description} has no accelerator");
        }
    }

    /// Every accelerator must be one GTK can parse. This is the test that would
    /// have caught `<Control>Button1`, which looks reasonable and is not.
    #[test]
    fn every_accelerator_parses() {
        for (description, accelerator) in all() {
            // A range like "<Control>1...<Control>9" is prose for the window, not
            // one accelerator; check both ends of it instead.
            let parts: Vec<&str> = accelerator.split("...").collect();

            for part in parts {
                assert!(parses(part), "{description}: GTK cannot parse {part:?}");
            }
        }
    }

    #[test]
    fn accelerators_look_like_gtk_wrote_them() {
        for (description, accelerator) in all() {
            // A modifier is spelled <Modifier>; a bare key is a name. Anything
            // with a stray bracket would silently fail to parse in GTK.
            let brackets = accelerator.matches('<').count() == accelerator.matches('>').count();
            assert!(
                brackets,
                "{description}: {accelerator} has unbalanced brackets"
            );
            assert!(
                !accelerator.contains(' ') || accelerator.contains("..."),
                "{description}: {accelerator} should be one accelerator"
            );
        }
    }
}
