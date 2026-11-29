//! Sermon details (1.1.1 `core/models.py` `SermonMetadata`).
//!
//! The field names and their order are those of 1.1.1, so the details
//! fingerprint the same way (`publication_inputs` hashes them) and write
//! into `job_manifest.json` and `metadata.json` unchanged.

use crate::json::{self, Value};

/// Why sermon details were refused. The wording is the 1.1.1 wording, but
/// a long field is named.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetadataError {
    #[error("The {field} must be 200 characters or fewer.")]
    TooLong { field: &'static str },
    #[error("Use a service date in YYYY-MM-DD format, or leave it blank.")]
    BadDate,
}

/// The details a person gives a sermon. Every field may be empty.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SermonMetadata {
    pub title: String,
    pub church: String,
    pub preacher: String,
    /// `YYYY-MM-DD`, or empty.
    pub service_date: String,
    pub passage: String,
    pub series: String,
    pub topics: String,
}

impl SermonMetadata {
    /// The longest a field may be, in characters (code points, as Python
    /// counts them). The date is checked by its format instead.
    pub const MAX_CHARS: usize = 200;

    /// The 1.1.1 field names, in order.
    pub const FIELDS: [&'static str; 7] = [
        "title",
        "church",
        "preacher",
        "service_date",
        "passage",
        "series",
        "topics",
    ];

    /// Reads details the way 1.1.1 `SermonMetadata.from_dict` does: anything
    /// that is not an object gives empty details, a missing or false-like
    /// value (`null`, `""`, `0`, `false`, `[]`, `{}`) gives an empty field,
    /// and other values become text as Python's `str()` writes them
    /// (`5`, `2.5`, `True`). Unknown members are ignored here; the store
    /// keeps the original object.
    #[must_use]
    pub fn from_legacy(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        let field = |name: &str| object.get(name).map(py_str).unwrap_or_default();
        Self {
            title: field("title"),
            church: field("church"),
            preacher: field("preacher"),
            service_date: field("service_date"),
            passage: field("passage"),
            series: field("series"),
            topics: field("topics"),
        }
    }

    /// The details as a JSON object in 1.1.1 field order.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object = json::Object::new();
        for (name, value) in Self::FIELDS.iter().zip(self.values()) {
            object.insert(*name, value);
        }
        Value::Object(object)
    }

    fn values(&self) -> [&str; 7] {
        [
            &self.title,
            &self.church,
            &self.preacher,
            &self.service_date,
            &self.passage,
            &self.series,
            &self.topics,
        ]
    }

    /// Checks the details as 1.1.1 `SermonMetadata.validate` does.
    ///
    /// # Errors
    ///
    /// [`MetadataError::TooLong`] for the first field over 200 characters,
    /// or [`MetadataError::BadDate`] for a date that is not a real
    /// `YYYY-MM-DD` day.
    pub fn validate(&self) -> Result<(), MetadataError> {
        let checked = [
            ("title", &self.title),
            ("church", &self.church),
            ("preacher", &self.preacher),
            ("passage", &self.passage),
            ("series", &self.series),
            ("topics", &self.topics),
        ];
        for (field, value) in checked {
            if value.chars().count() > Self::MAX_CHARS {
                return Err(MetadataError::TooLong { field });
            }
        }
        if !self.service_date.is_empty() && !is_iso_date(&self.service_date) {
            return Err(MetadataError::BadDate);
        }
        Ok(())
    }
}

/// Python's `str()` of a value read from JSON, with false-like values
/// empty (the `or ""` in 1.1.1). Lists and objects, which 1.1.1 never
/// writes here, become their canonical JSON text.
fn py_str(value: &Value) -> String {
    if !value.is_truthy() {
        return String::new();
    }
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(_) => "True".to_owned(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => json::py_float_repr(*f),
        other => json::canonical_json(other).unwrap_or_default(),
    }
}

/// `YYYY-MM-DD` naming a real day from year 1 to 9999 (what
/// `date.fromisoformat(s).isoformat() == s` accepts).
#[must_use]
pub fn is_iso_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = text.get(range)?;
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days_in_month).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        for good in [
            "2026-01-01",
            "2024-02-29",
            "2000-02-29",
            "0001-01-01",
            "9999-12-31",
        ] {
            assert!(is_iso_date(good), "{good}");
        }
        for bad in [
            "2026-1-01",
            "20260101",
            "2026-02-29",
            "1900-02-29",
            "0000-01-01",
            "2026-13-01",
            "2026-00-10",
            "2026-04-31",
            "２０２６-01-01",
            "2026-01-01 ",
            "2026/01/01",
            "+026-01-01",
        ] {
            assert!(!is_iso_date(bad), "{bad}");
        }
    }

    #[test]
    fn validation() {
        let mut details = SermonMetadata {
            title: "é".repeat(200),
            service_date: "2026-03-15".into(),
            ..SermonMetadata::default()
        };
        assert_eq!(details.validate(), Ok(()));
        details.passage = "x".repeat(201);
        assert_eq!(
            details.validate(),
            Err(MetadataError::TooLong { field: "passage" })
        );
        details.passage.clear();
        details.service_date = "15/03/2026".into();
        assert_eq!(details.validate(), Err(MetadataError::BadDate));
        assert_eq!(
            MetadataError::BadDate.to_string(),
            "Use a service date in YYYY-MM-DD format, or leave it blank."
        );
    }

    #[test]
    fn legacy_values_become_text() {
        let value = json::parse(
            r#"{"title": "Hope", "church": null, "preacher": 0, "service_date": "2026-03-15",
                "passage": 5, "series": true, "topics": 2.5, "extra": "kept elsewhere"}"#,
        )
        .unwrap();
        let details = SermonMetadata::from_legacy(&value);
        assert_eq!(details.title, "Hope");
        assert_eq!(details.church, "");
        assert_eq!(details.preacher, "");
        assert_eq!(details.passage, "5");
        assert_eq!(details.series, "True");
        assert_eq!(details.topics, "2.5");
        assert_eq!(
            SermonMetadata::from_legacy(&Value::Null),
            SermonMetadata::default()
        );
    }

    #[test]
    fn field_order_and_fingerprint_match_serde() {
        let details = SermonMetadata {
            title: "Renée’s sermon".into(),
            ..SermonMetadata::default()
        };
        let keys: Vec<String> = details
            .to_value()
            .as_object()
            .unwrap()
            .keys()
            .map(str::to_owned)
            .collect();
        assert_eq!(keys, SermonMetadata::FIELDS);
        assert_eq!(json::to_value(&details).unwrap(), details.to_value());
    }
}
