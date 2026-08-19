//! Recognising links in terminal output.
//!
//! Patterns are Terminalko's own; see `docs/spec/hyperlinks.md` for the
//! reasoning behind the delimiter and trailing-punctuation rules.

use gtk::glib;
use vte4::Regex;

// PCRE2 compile flags. VTE takes raw PCRE2 flags and the bindings do not
// re-export the constants, so they are spelled out from pcre2.h.
const PCRE2_CASELESS: u32 = 0x0000_0008;
const PCRE2_MULTILINE: u32 = 0x0000_0400;
const PCRE2_UTF: u32 = 0x0008_0000;
const PCRE2_NO_UTF_CHECK: u32 = 0x4000_0000;

/// Terminal contents are known-good UTF-8 coming from VTE, so the UTF check is
/// skipped. Matching is case-insensitive because schemes and hostnames are.
const COMPILE_FLAGS: u32 = PCRE2_UTF | PCRE2_NO_UTF_CHECK | PCRE2_MULTILINE | PCRE2_CASELESS;

/// VTE requires no special flags when adding a match regex.
pub const MATCH_FLAGS: u32 = 0;

/// Characters that cannot appear inside a link. Whitespace ends a link;
/// quotes, brackets and shell metacharacters are excluded because links are
/// so often printed inside them.
const NOT_IN_LINK: &str = r#"\s<>"'`{}|\\^\[\]"#;

/// Characters that may appear inside a link but not at its end, because in
/// running prose they belong to the sentence rather than the URL.
const NOT_AT_END: &str = r#"\s<>"'`{}|\\^\[\].,;:!?)"#;

/// What kind of thing was matched, which decides how it becomes a URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    /// Already a URI, scheme included.
    Uri,
    /// A hostname with no scheme, such as `www.example.com/page`.
    BareHost,
    /// An email address.
    Email,
}

impl MatchKind {
    /// Turns matched text into something openable.
    #[must_use]
    pub fn to_uri(self, text: &str) -> String {
        match self {
            Self::Uri => text.to_owned(),
            Self::BareHost => format!("https://{text}"),
            Self::Email => format!("mailto:{text}"),
        }
    }
}

/// Every pattern Terminalko matches, with the kind it produces.
#[must_use]
pub fn patterns() -> Vec<(MatchKind, String)> {
    let schemes = "https?|ftps?|file|ssh|sftp|git|news|nntp|telnet|ircs?|gopher|gemini|magnet";

    vec![
        (
            MatchKind::Uri,
            format!(r"\b(?:{schemes}):(?://)?[^{NOT_IN_LINK}]*[^{NOT_AT_END}]"),
        ),
        (
            MatchKind::BareHost,
            format!(
                r"\b(?:www|ftp)\.[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:/[^{NOT_IN_LINK}]*[^{NOT_AT_END}])?"
            ),
        ),
        (
            MatchKind::Email,
            r"\b[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)+\b".to_owned(),
        ),
    ]
}

/// Compiles every pattern.
///
/// # Errors
///
/// Propagates a PCRE2 compile failure, which can only mean a bug in the
/// patterns above; `patterns_compile` covers that at test time.
pub fn compile() -> Result<Vec<(MatchKind, Regex)>, glib::Error> {
    patterns()
        .into_iter()
        .map(|(kind, pattern)| Regex::for_match(&pattern, COMPILE_FLAGS).map(|regex| (kind, regex)))
        .collect()
}

/// Compiles a search term.
///
/// The term is escaped, so a user searching for `a.b` or `$PATH` finds that
/// text rather than accidentally writing a regular expression. Matching is
/// case-insensitive, as `COMPILE_FLAGS` includes `PCRE2_CASELESS`.
///
/// # Errors
///
/// Propagates a PCRE2 compile failure.
pub fn compile_search(text: &str) -> Result<Regex, glib::Error> {
    let pattern = glib::Regex::escape_string(text);
    Regex::for_search(&pattern, COMPILE_FLAGS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_compile() {
        assert!(compile().is_ok(), "link patterns should compile");
    }

    #[test]
    fn search_terms_are_literal() {
        assert!(compile_search("a.b*c$").is_ok());
    }

    #[test]
    fn empty_search_term_still_compiles() {
        assert!(compile_search("").is_ok());
    }

    #[test]
    fn bare_host_gets_a_scheme() {
        assert_eq!(
            MatchKind::BareHost.to_uri("www.example.com/a"),
            "https://www.example.com/a"
        );
    }

    #[test]
    fn email_becomes_mailto() {
        assert_eq!(
            MatchKind::Email.to_uri("dusan@example.com"),
            "mailto:dusan@example.com"
        );
    }

    #[test]
    fn uri_is_passed_through() {
        assert_eq!(
            MatchKind::Uri.to_uri("https://example.com"),
            "https://example.com"
        );
    }
}
