//! Identifiers for projects, cuts and other records.
//!
//! 1.1.1 makes project ids as `job_` and 32 hex digits
//! (`core/pipeline.py`), cut ids as `cut_1`, `cut_2`, ... and record ids
//! (wording suggestions, vocabulary rules) as 32 hex digits. The rebuild
//! makes the same shapes, and reads any 1.1.1 id that is usable.

use std::fmt;

/// Why an id was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("This {kind} has no id.")]
    Empty { kind: &'static str },
    #[error("This {kind} has an id Sermon Studio cannot use: {reason}.")]
    Invalid {
        kind: &'static str,
        reason: &'static str,
    },
}

/// 32 lowercase hex digits from a random (version 4) UUID, as Python's
/// `uuid.uuid4().hex`.
#[must_use]
pub fn new_hex_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn is_hex_id(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A project (1.1.1 "job") id.
///
/// Any non-empty id without control characters is accepted, so every 1.1.1
/// project can be read; new ones are `job_` and 32 hex digits.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectId(String);

impl ProjectId {
    const KIND: &'static str = "project";

    /// A new random id, `job_` and 32 hex digits.
    #[must_use]
    pub fn generate() -> Self {
        Self(format!("job_{}", new_hex_id()))
    }

    /// Accepts an id read from 1.1.1 data.
    ///
    /// # Errors
    ///
    /// [`IdError`] for an empty id or one with control characters.
    pub fn parse(text: &str) -> Result<Self, IdError> {
        if text.is_empty() {
            return Err(IdError::Empty { kind: Self::KIND });
        }
        if text.chars().any(char::is_control) {
            return Err(IdError::Invalid {
                kind: Self::KIND,
                reason: "it holds control characters",
            });
        }
        Ok(Self(text.to_owned()))
    }

    /// Whether the id has the shape 1.1.1 and the rebuild make.
    #[must_use]
    pub fn is_standard(&self) -> bool {
        self.0.strip_prefix("job_").is_some_and(is_hex_id)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A cut id, such as `cut_1`.
///
/// Every cut but `cut_1` keeps its files in a folder named after its id, so
/// an id must be a safe folder name: no separators or other characters
/// Windows refuses, no `.` or `..`, no device name, no trailing dot or
/// space, at most 80 characters.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct CutId(String);

impl CutId {
    const KIND: &'static str = "cut";

    /// The id 1.1.1 gives the first cut. Its files live in the project
    /// folder itself.
    pub const FIRST: &'static str = "cut_1";

    /// `cut_<n>`.
    #[must_use]
    pub fn numbered(n: u32) -> Self {
        Self(format!("cut_{n}"))
    }

    /// The first cut, `cut_1`.
    #[must_use]
    pub fn first() -> Self {
        Self(Self::FIRST.to_owned())
    }

    /// Accepts a cut id read from 1.1.1 data.
    ///
    /// # Errors
    ///
    /// [`IdError`] when the id cannot be a folder name.
    pub fn parse(text: &str) -> Result<Self, IdError> {
        let invalid = |reason| IdError::Invalid {
            kind: Self::KIND,
            reason,
        };
        if text.is_empty() {
            return Err(IdError::Empty { kind: Self::KIND });
        }
        if text.chars().count() > crate::names::DEFAULT_MAX_LENGTH {
            return Err(invalid("it is too long"));
        }
        if text == "." || text == ".." {
            return Err(invalid("it is not a folder name"));
        }
        if crate::names::safe_name(text, crate::names::DEFAULT_MAX_LENGTH) != text {
            return Err(invalid("it cannot be a folder name on Windows"));
        }
        Ok(Self(text.to_owned()))
    }

    /// Whether this is `cut_1`, whose files live in the project folder.
    #[must_use]
    pub fn is_first(&self) -> bool {
        self.0 == Self::FIRST
    }

    /// The folder for this cut's files inside the project folder: none for
    /// `cut_1`, otherwise the id (1.1.1 `SermonCut.artifact_folder`).
    #[must_use]
    pub fn folder_name(&self) -> Option<&str> {
        if self.is_first() { None } else { Some(&self.0) }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! string_id_impls {
    ($t:ty) => {
        impl TryFrom<String> for $t {
            type Error = IdError;
            fn try_from(value: String) -> Result<Self, IdError> {
                Self::parse(&value)
            }
        }

        impl From<$t> for String {
            fn from(value: $t) -> String {
                value.0
            }
        }

        impl fmt::Display for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl std::str::FromStr for $t {
            type Err = IdError;
            fn from_str(s: &str) -> Result<Self, IdError> {
                Self::parse(s)
            }
        }

        impl AsRef<str> for $t {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

string_id_impls!(ProjectId);
string_id_impls!(CutId);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_ids_have_the_legacy_shape() {
        let id = ProjectId::generate();
        assert!(id.is_standard(), "{id}");
        assert_eq!(id.as_str().len(), 36);
        assert_ne!(ProjectId::generate(), id);
        assert!(is_hex_id(&new_hex_id()));
    }

    #[test]
    fn legacy_project_ids_are_read() {
        assert!(
            ProjectId::parse("job_0123456789abcdef0123456789abcdef")
                .unwrap()
                .is_standard()
        );
        assert!(!ProjectId::parse("job_ABC").unwrap().is_standard());
        assert!(ProjectId::parse("").is_err());
        assert!(ProjectId::parse("job\n1").is_err());
    }

    #[test]
    fn cut_ids_must_be_folder_names() {
        assert!(CutId::first().is_first());
        assert_eq!(CutId::first().folder_name(), None);
        assert_eq!(CutId::numbered(2).folder_name(), Some("cut_2"));
        for good in ["cut_1", "cut_12", "Sermon part 2", "é"] {
            assert!(CutId::parse(good).is_ok(), "{good}");
        }
        for bad in [
            "", ".", "..", "a/b", "a\\b", "CON", "nul.txt", "cut.", "cut ", " cut", "a:b", "x\ty",
        ] {
            assert!(CutId::parse(bad).is_err(), "{bad:?}");
        }
        assert!(CutId::parse(&"x".repeat(81)).is_err());
    }

    #[test]
    fn serde_checks_ids() {
        let id: CutId = serde_json::from_str("\"cut_2\"").unwrap();
        assert_eq!(id, CutId::numbered(2));
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"cut_2\"");
        assert!(serde_json::from_str::<CutId>("\"../x\"").is_err());
        assert!(serde_json::from_str::<ProjectId>("\"\"").is_err());
    }
}
