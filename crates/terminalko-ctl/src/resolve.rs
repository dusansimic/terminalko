//! Turning what a user typed into a session id.
//!
//! Ids are UUIDs, which nobody types, so a session may be named instead. Kept
//! separate from the command line handling so the rules can be tested on their
//! own.

/// A session the user could mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing matched.
    NotFound(String),
    /// Several names matched a prefix; the user must be more specific.
    Ambiguous(String, Vec<String>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(query) => write!(formatter, "no session matches {query:?}"),
            Self::Ambiguous(query, names) => write!(
                formatter,
                "{query:?} matches {}; be more specific",
                names.join(", ")
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Finds the session a query means.
///
/// In order: an exact id, an exact name, then a unique name prefix. Case is
/// ignored for names, because a session called "API server" should not need
/// shift held down to reach it.
///
/// # Errors
///
/// If nothing matches, or a prefix matches more than one session.
pub fn resolve(candidates: &[Candidate], query: &str) -> Result<String, Error> {
    if let Some(found) = candidates.iter().find(|candidate| candidate.id == query) {
        return Ok(found.id.clone());
    }

    let folded = query.to_lowercase();

    let exact: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.name.to_lowercase() == folded)
        .collect();

    if exact.len() == 1 {
        return Ok(exact[0].id.clone());
    }
    if exact.len() > 1 {
        return Err(Error::Ambiguous(
            query.to_owned(),
            exact
                .iter()
                .map(|candidate| candidate.name.clone())
                .collect(),
        ));
    }

    let prefixed: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.name.to_lowercase().starts_with(&folded))
        .collect();

    match prefixed.len() {
        0 => Err(Error::NotFound(query.to_owned())),
        1 => Ok(prefixed[0].id.clone()),
        _ => Err(Error::Ambiguous(
            query.to_owned(),
            prefixed
                .iter()
                .map(|candidate| candidate.name.clone())
                .collect(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidates() -> Vec<Candidate> {
        vec![
            Candidate {
                id: "11111111-1111-1111-1111-111111111111".to_owned(),
                name: "API server".to_owned(),
            },
            Candidate {
                id: "22222222-2222-2222-2222-222222222222".to_owned(),
                name: "api docs".to_owned(),
            },
            Candidate {
                id: "33333333-3333-3333-3333-333333333333".to_owned(),
                name: "worker".to_owned(),
            },
        ]
    }

    #[test]
    fn an_id_matches_itself() {
        let all = candidates();
        assert_eq!(resolve(&all, &all[0].id), Ok(all[0].id.clone()));
    }

    #[test]
    fn a_name_matches_whatever_its_case() {
        let all = candidates();
        assert_eq!(resolve(&all, "worker"), Ok(all[2].id.clone()));
        assert_eq!(resolve(&all, "WORKER"), Ok(all[2].id.clone()));
    }

    #[test]
    fn a_unique_prefix_is_enough() {
        let all = candidates();
        assert_eq!(resolve(&all, "work"), Ok(all[2].id.clone()));
    }

    #[test]
    fn an_exact_name_beats_a_prefix_of_another() {
        // "api docs" starts with "api", but "API server" is not an exact match
        // for "api docs" — and an exact name must win over prefixes.
        let all = candidates();
        assert_eq!(resolve(&all, "api docs"), Ok(all[1].id.clone()));
    }

    #[test]
    fn an_ambiguous_prefix_is_refused_with_the_options() {
        let all = candidates();
        let outcome = resolve(&all, "api");

        match outcome {
            Err(Error::Ambiguous(query, names)) => {
                assert_eq!(query, "api");
                assert_eq!(names.len(), 2, "both API sessions should be listed");
            }
            other => panic!("expected an ambiguity, got {other:?}"),
        }
    }

    #[test]
    fn nothing_matching_says_so() {
        let all = candidates();
        assert_eq!(
            resolve(&all, "database"),
            Err(Error::NotFound("database".to_owned()))
        );
    }

    #[test]
    fn an_empty_list_matches_nothing() {
        assert!(resolve(&[], "anything").is_err());
    }
}
