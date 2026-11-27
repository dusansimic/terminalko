//! Quoting text that Terminalko hands to a shell on the user's behalf.
//!
//! Dropped files are typed at a prompt as paths, so they must survive word
//! splitting, globbing and expansion in any POSIX shell.

/// Characters safe to leave unquoted in every POSIX shell.
fn is_safe(character: char) -> bool {
    character.is_ascii_alphanumeric() || "-_./:=@%+,".contains(character)
}

/// Quotes text so a POSIX shell reads it as exactly one word.
///
/// Single quotes are used because inside them no character is special. A
/// literal single quote is spliced in as `'\''`, the portable idiom.
#[must_use]
pub fn quote(text: &str) -> String {
    if !text.is_empty() && text.chars().all(is_safe) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_are_left_alone() {
        assert_eq!(quote("/home/dusan/file.txt"), "/home/dusan/file.txt");
    }

    #[test]
    fn spaces_are_quoted() {
        assert_eq!(quote("my file.txt"), "'my file.txt'");
    }

    #[test]
    fn single_quotes_are_spliced() {
        assert_eq!(quote("it's here"), r"'it'\''s here'");
    }

    #[test]
    fn shell_metacharacters_are_neutralised() {
        assert_eq!(quote("$(rm -rf /)"), "'$(rm -rf /)'");
        assert_eq!(quote("a;b|c&d"), "'a;b|c&d'");
        assert_eq!(quote("*"), "'*'");
    }

    #[test]
    fn empty_text_becomes_an_empty_word() {
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn non_ascii_is_quoted_but_intact() {
        assert_eq!(quote("Dušan.txt"), "'Dušan.txt'");
    }
}
