//! Quoting text that Terminalko hands to a shell on the user's behalf.
//!
//! Two callers, one rule: dropped files are typed at a prompt as paths, and an
//! ssh session's working directory is sent as a remote `cd`. Both must survive
//! word splitting, globbing and expansion in any POSIX shell.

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

/// Quotes several items into one space-separated fragment.
#[must_use]
pub fn quote_all<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    items
        .into_iter()
        .map(quote)
        .collect::<Vec<String>>()
        .join(" ")
}

/// Why a command line could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitError {
    /// A quote was opened and never closed.
    UnclosedQuote(char),
    /// A backslash at the very end, escaping nothing.
    TrailingBackslash,
}

impl std::fmt::Display for SplitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnclosedQuote(quote) => write!(formatter, "a {quote} quote is not closed"),
            Self::TrailingBackslash => write!(formatter, "the line ends with a backslash"),
        }
    }
}

impl std::error::Error for SplitError {}

/// Splits a command line into arguments the way a shell would.
///
/// This is the counterpart to [`quote`]: what the user types in the session
/// editor is one line, and what a session stores is a list. Splitting on
/// whitespace would be simpler and would make an argument containing a space
/// impossible to express — `git commit -m "two words"` being the obvious case.
///
/// Understands single quotes (everything literal), double quotes (a backslash
/// still escapes) and backslash escapes outside quotes. It does **not** expand
/// anything: no variables, no globs, no command substitution. A session's command
/// is executed directly, not through a shell, so pretending otherwise would
/// mislead.
///
/// # Errors
///
/// If a quote is left open or the line ends in a backslash.
pub fn split(line: &str) -> Result<Vec<String>, SplitError> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut characters = line.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            character if character.is_whitespace() => {
                if started {
                    arguments.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                loop {
                    match characters.next() {
                        Some('\'') => break,
                        Some(inner) => current.push(inner),
                        None => return Err(SplitError::UnclosedQuote('\'')),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match characters.next() {
                        Some('"') => break,
                        Some('\\') => match characters.next() {
                            // Inside double quotes a backslash only escapes these.
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => current.push(escaped),
                            Some(other) => {
                                current.push('\\');
                                current.push(other);
                            }
                            None => return Err(SplitError::TrailingBackslash),
                        },
                        Some(inner) => current.push(inner),
                        None => return Err(SplitError::UnclosedQuote('"')),
                    }
                }
            }
            '\\' => {
                started = true;
                match characters.next() {
                    Some(escaped) => current.push(escaped),
                    None => return Err(SplitError::TrailingBackslash),
                }
            }
            other => {
                started = true;
                current.push(other);
            }
        }
    }

    if started {
        arguments.push(current);
    }

    Ok(arguments)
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

    #[test]
    fn a_plain_line_splits_on_spaces() {
        assert_eq!(
            split("cargo build --release").expect("splits"),
            ["cargo", "build", "--release"]
        );
        assert_eq!(
            split("   spaced   out  ").expect("splits"),
            ["spaced", "out"]
        );
        assert_eq!(split("").expect("splits"), Vec::<String>::new());
    }

    #[test]
    fn quotes_keep_an_argument_together() {
        assert_eq!(
            split(r#"git commit -m "two words""#).expect("splits"),
            ["git", "commit", "-m", "two words"]
        );
        assert_eq!(
            split("sh -c 'echo a b'").expect("splits"),
            ["sh", "-c", "echo a b"]
        );
    }

    #[test]
    fn an_empty_quoted_argument_survives() {
        assert_eq!(split("prog '' end").expect("splits"), ["prog", "", "end"]);
    }

    #[test]
    fn a_backslash_escapes_a_space() {
        assert_eq!(
            split(r"vim my\ file.txt").expect("splits"),
            ["vim", "my file.txt"]
        );
    }

    #[test]
    fn single_quotes_are_literal() {
        // Nothing inside single quotes is special, backslashes included.
        assert_eq!(split(r"echo 'a\b'").expect("splits"), ["echo", r"a\b"]);
    }

    #[test]
    fn a_dollar_is_not_expanded() {
        // The command is executed directly, not through a shell.
        assert_eq!(split("echo $HOME").expect("splits"), ["echo", "$HOME"]);
    }

    #[test]
    fn an_unclosed_quote_is_refused() {
        assert_eq!(
            split("echo 'unfinished"),
            Err(SplitError::UnclosedQuote('\''))
        );
        assert_eq!(
            split(r#"echo "unfinished"#),
            Err(SplitError::UnclosedQuote('"'))
        );
        assert_eq!(split(r"echo trailing\"), Err(SplitError::TrailingBackslash));
    }

    #[test]
    fn quoting_and_splitting_are_inverses() {
        for original in [
            vec!["simple"],
            vec!["two", "words"],
            vec!["with space"],
            vec!["it's"],
            vec!["$(danger)", "*", "a;b"],
            vec![""],
        ] {
            let line = quote_all(original.iter().copied());
            let round_tripped = split(&line).expect("what quote_all writes must split");

            assert_eq!(round_tripped, original, "line was {line:?}");
        }
    }

    #[test]
    fn several_items_are_joined() {
        assert_eq!(quote_all(["/a/b", "c d"].into_iter()), "/a/b 'c d'");
    }
}
