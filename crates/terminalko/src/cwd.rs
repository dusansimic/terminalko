//! Directory paths as the user writes them and as a shell needs them.

use std::path::{Path, PathBuf};

/// Expands a leading `~` against `home`. The shell would do this on its own, but
/// a directory is checked and stored long before any shell sees it.
pub fn expand_tilde(path: &str, home: &Path) -> PathBuf {
    if path == "~" {
        home.to_path_buf()
    } else if let Some(rest) = path.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(path)
    }
}

/// Where a new tab in a workspace starts, and whether that is a fallback.
///
/// An empty directory means home and is not a fallback; one that is set but is
/// not a directory any more (a drive that is not mounted, a folder that was
/// deleted) also means home, and says so.
pub fn resolve_cwd(cwd: &str, home: &Path) -> (PathBuf, bool) {
    if cwd.is_empty() {
        return (home.to_path_buf(), false);
    }

    let expanded = expand_tilde(cwd, home);
    if expanded.is_dir() {
        (expanded, false)
    } else {
        (home.to_path_buf(), true)
    }
}

/// Shortens a path under the home directory to `~/…`, which is how anyone
/// reading a title bar thinks of it.
pub fn abbreviate_home(path: &str) -> String {
    let Some(home) = std::env::var_os("HOME") else {
        return path.to_owned();
    };

    let home = home.to_string_lossy();
    if home.is_empty() {
        return path.to_owned();
    }

    if path == home {
        return "~".to_owned();
    }

    match path.strip_prefix(&format!("{home}/")) {
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_in_the_home_directory_is_shortened() {
        let home = std::env::var("HOME").expect("a home directory");

        assert_eq!(abbreviate_home(&home), "~");
        assert_eq!(abbreviate_home(&format!("{home}/Projects")), "~/Projects");
        assert_eq!(abbreviate_home("/srv/www"), "/srv/www");
        // A directory that merely starts with the same letters is not inside it.
        assert_eq!(
            abbreviate_home(&format!("{home}-backup")),
            format!("{home}-backup")
        );
    }

    /// A scratch directory tree that removes itself.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("terminalko-{name}-{}", std::process::id()));
            std::fs::create_dir_all(root.join("project")).expect("a scratch directory");
            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_empty_directory_means_home() {
        let home = Path::new("/home/someone");
        assert_eq!(resolve_cwd("", home), (home.to_path_buf(), false));
    }

    #[test]
    fn a_tilde_is_expanded() {
        let scratch = Scratch::new("tilde");
        let home = scratch.0.as_path();

        assert_eq!(resolve_cwd("~", home), (home.to_path_buf(), false));
        assert_eq!(
            resolve_cwd("~/project", home),
            (home.join("project"), false)
        );
    }

    #[test]
    fn an_existing_directory_is_used_as_it_is() {
        let scratch = Scratch::new("existing");
        let project = scratch.0.join("project");

        assert_eq!(
            resolve_cwd(&project.to_string_lossy(), Path::new("/home/someone")),
            (project, false)
        );
    }

    #[test]
    fn a_missing_directory_falls_back_to_home_and_says_so() {
        let scratch = Scratch::new("missing");
        let home = scratch.0.as_path();

        assert_eq!(resolve_cwd("~/gone", home), (home.to_path_buf(), true));
        assert_eq!(
            resolve_cwd("/no/such/terminalko/dir", home),
            (home.to_path_buf(), true)
        );
    }

    #[test]
    fn a_file_is_not_a_directory() {
        let scratch = Scratch::new("file");
        let file = scratch.0.join("note.txt");
        std::fs::write(&file, "x").expect("a scratch file");

        assert_eq!(
            resolve_cwd(&file.to_string_lossy(), &scratch.0),
            (scratch.0.clone(), true)
        );
    }
}
