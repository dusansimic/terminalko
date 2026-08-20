//! Naming a session that nobody was asked to name.
//!
//! `Ctrl+Shift+T` creates a session without a dialog, so the name has to come
//! from somewhere. It comes from the directory the session will start in, which
//! is what the sidebar row is most useful saying — `terminalko`, `Downloads` —
//! and it falls back to a plain counted name when there is no directory worth
//! using.
//!
//! This is deliberately pure: the caller supplies the home directory and the
//! names already in use, so the rule can be tested without GSettings, a
//! display, or an environment.

use std::path::Path;

/// Name used when there is no directory to name a session after.
const FALLBACK: &str = "Terminal";

/// Names a new session after where it will start.
///
/// `cwd` is the directory the session will run in, when it is known. `home` is
/// the user's home directory, which is never used as a name: its last component
/// is only the login name, and a sidebar full of `dusan` rows says nothing.
/// `taken` is every session name that already exists.
#[must_use]
pub fn default_session_name(cwd: Option<&str>, home: Option<&str>, taken: &[String]) -> String {
    let candidate = cwd
        .and_then(|cwd| directory_name(cwd, home))
        .unwrap_or_else(|| FALLBACK.to_owned());

    unique(&candidate, taken)
}

/// The part of a path worth using as a name, or `None` when there is none: the
/// root has no last component, and the home directory is excluded on purpose.
fn directory_name(cwd: &str, home: Option<&str>) -> Option<String> {
    let cwd = trimmed(cwd);
    if cwd.is_empty() {
        return None;
    }

    if home.map(trimmed) == Some(cwd) {
        return None;
    }

    Path::new(cwd)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// A path without its trailing separators, so `/srv/www/` and `/srv/www` are the
/// same directory. `/` keeps its slash and therefore has no file name, which is
/// exactly the answer wanted for it.
fn trimmed(path: &str) -> &str {
    let stripped = path.trim_end_matches('/');
    if stripped.is_empty() { path } else { stripped }
}

/// `candidate`, or the lowest free `candidate N` counting from two.
///
/// Counting to the lowest free number rather than from the number of sessions
/// means deleting one from the middle refills the gap instead of handing out a
/// name that is already in use.
fn unique(candidate: &str, taken: &[String]) -> String {
    let is_free = |name: &str| !taken.iter().any(|existing| existing.trim() == name);

    if is_free(candidate) {
        return candidate.to_owned();
    }

    (2..)
        .map(|n| format!("{candidate} {n}"))
        .find(|name| is_free(name))
        .unwrap_or_else(|| candidate.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/dusan";

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_session_is_named_after_its_directory() {
        assert_eq!(
            default_session_name(Some("/home/dusan/Projects/terminalko"), Some(HOME), &[]),
            "terminalko"
        );
    }

    #[test]
    fn home_and_the_root_are_not_names() {
        assert_eq!(
            default_session_name(Some(HOME), Some(HOME), &[]),
            "Terminal"
        );
        assert_eq!(
            default_session_name(Some("/home/dusan/"), Some(HOME), &[]),
            "Terminal",
            "a trailing slash does not make home a different directory"
        );
        assert_eq!(default_session_name(Some("/"), Some(HOME), &[]), "Terminal");
        assert_eq!(default_session_name(Some(""), Some(HOME), &[]), "Terminal");
    }

    #[test]
    fn without_a_directory_it_is_just_terminal() {
        assert_eq!(default_session_name(None, Some(HOME), &[]), "Terminal");
        assert_eq!(
            default_session_name(None, None, &[]),
            "Terminal",
            "not knowing where home is changes nothing"
        );
    }

    #[test]
    fn a_trailing_slash_is_ignored() {
        assert_eq!(
            default_session_name(Some("/srv/www/"), Some(HOME), &[]),
            "www"
        );
    }

    #[test]
    fn a_taken_name_is_counted_up() {
        let taken = names(&["terminalko"]);
        assert_eq!(
            default_session_name(Some("/home/dusan/src/terminalko"), Some(HOME), &taken),
            "terminalko 2"
        );

        let taken = names(&["terminalko", "terminalko 2"]);
        assert_eq!(
            default_session_name(Some("/home/dusan/src/terminalko"), Some(HOME), &taken),
            "terminalko 3"
        );
    }

    #[test]
    fn a_gap_in_the_numbering_is_filled() {
        let taken = names(&["terminalko", "terminalko 3"]);
        assert_eq!(
            default_session_name(Some("/home/dusan/src/terminalko"), Some(HOME), &taken),
            "terminalko 2"
        );
    }

    #[test]
    fn the_fallback_is_counted_the_same_way() {
        assert_eq!(
            default_session_name(None, Some(HOME), &names(&["Terminal"])),
            "Terminal 2"
        );
    }

    #[test]
    fn a_typed_name_is_a_name_like_any_other() {
        let taken = names(&["  terminalko  "]);
        assert_eq!(
            default_session_name(Some("/srv/terminalko"), Some(HOME), &taken),
            "terminalko 2",
            "surrounding space does not hide a collision"
        );
    }

    #[test]
    fn a_path_is_not_assumed_to_be_ascii() {
        assert_eq!(
            default_session_name(Some("/home/dusan/Моји пројекти"), Some(HOME), &[]),
            "Моји пројекти"
        );
        assert_eq!(
            default_session_name(Some("/home/dusan/two words"), Some(HOME), &[]),
            "two words"
        );
    }
}
