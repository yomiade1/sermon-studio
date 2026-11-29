//! JSON with Python semantics: reading 1.1.1 files exactly, the canonical
//! form and SHA-256 fingerprint of `core/checkpoints.py`, and the indented
//! form 1.1.1 writes.
//!
//! ```
//! use ss_core::json;
//!
//! let value = json::parse(r#"{"start": 0.0, "end": 2.12, "text": " Hello."}"#)?;
//! assert_eq!(json::canonical_json(&value)?, r#"{"end":2.12,"start":0,"text":" Hello."}"#);
//! assert_eq!(json::fingerprint(&value)?.len(), 64);
//! # Ok::<(), ss_core::json::JsonError>(())
//! ```
//!
//! Differences from Python that cannot reach stored data are listed in
//! `fixtures/golden/DIFFERENCES.md`.

mod number;
mod parse;
mod ser;
mod value;
mod write;

use sha2::{Digest, Sha256};

pub use number::{integral_float_digits, py_float_repr};
pub use parse::{MAX_DEPTH, parse, parse_slice};
pub use ser::to_value;
pub use value::{Int, Object, Value};
pub use write::{canonical_json, python_indented_json};

/// Problems reading, converting or fingerprinting JSON.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum JsonError {
    /// The text is not JSON that 1.1.1 could have written.
    #[error("This file is damaged and could not be read (line {line}, column {column}: {reason}).")]
    Parse {
        line: usize,
        column: usize,
        reason: String,
    },
    /// The bytes are not UTF-8 text.
    #[error("This file is damaged and could not be read: it is not UTF-8 text.")]
    NotUtf8,
    /// A float is NaN or infinite. 1.1.1 refuses these in fingerprints with
    /// "Out of range float values are not JSON compliant".
    #[error(
        "Some data holds a number that is not a real number (NaN or infinity), so it cannot be checked or saved."
    )]
    NotFinite,
    /// An integer does not fit the type it is read into.
    #[error("Some data holds a number that is too large to use.")]
    NumberTooLarge,
    /// A `Serialize` or `Deserialize` implementation reported an error.
    #[error("Some data could not be converted: {0}")]
    Serialize(String),
}

/// The SHA-256 of `bytes` as 64 lowercase hex digits.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// The 1.1.1 fingerprint of `value`: the SHA-256 of its canonical JSON as
/// UTF-8 (`core/checkpoints.py` `fingerprint`). Stored `snapshot_sha256`
/// values, receipt fingerprints and package references depend on it.
///
/// # Errors
///
/// [`JsonError::NotFinite`] if any float is NaN or infinite.
pub fn fingerprint(value: &Value) -> Result<String, JsonError> {
    Ok(sha256_hex(canonical_json(value)?.as_bytes()))
}

/// The canonical JSON of any `Serialize` value. See [`canonical_json`].
///
/// # Errors
///
/// As [`to_value`] and [`canonical_json`].
pub fn canonical_json_of<T: serde::Serialize + ?Sized>(value: &T) -> Result<String, JsonError> {
    canonical_json(&to_value(value)?)
}

/// The fingerprint of any `Serialize` value. See [`fingerprint`].
///
/// # Errors
///
/// As [`to_value`] and [`canonical_json`].
pub fn fingerprint_of<T: serde::Serialize + ?Sized>(value: &T) -> Result<String, JsonError> {
    fingerprint(&to_value(value)?)
}

/// Converts to a `serde_json::Value`, for reading typed structures with
/// `serde`.
///
/// # Errors
///
/// [`JsonError::NotFinite`] for NaN or infinity and
/// [`JsonError::NumberTooLarge`] for an integer outside `i64`/`u64`, since
/// `serde_json` cannot hold them.
pub fn to_serde_json(value: &Value) -> Result<serde_json::Value, JsonError> {
    Ok(match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Int(i) => {
            if let Some(n) = i.to_i64() {
                serde_json::Value::from(n)
            } else if let Some(n) = i.to_u64() {
                serde_json::Value::from(n)
            } else {
                return Err(JsonError::NumberTooLarge);
            }
        }
        Value::Float(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .ok_or(JsonError::NotFinite)?,
        Value::String(s) => serde_json::Value::String(s.clone()),
        Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(to_serde_json).collect::<Result<_, _>>()?)
        }
        Value::Object(object) => {
            let mut map = serde_json::Map::with_capacity(object.len());
            for (key, item) in object.iter() {
                map.insert(key.to_owned(), to_serde_json(item)?);
            }
            serde_json::Value::Object(map)
        }
    })
}

/// Reads a typed value out of a [`Value`] with `serde`.
///
/// # Errors
///
/// As [`to_serde_json`], or [`JsonError::Serialize`] if the shape does not
/// match `T`.
pub fn from_value<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, JsonError> {
    serde_json::from_value(to_serde_json(value)?).map_err(|e| JsonError::Serialize(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_empty_object() {
        assert_eq!(
            fingerprint(&parse("{}").unwrap()).unwrap(),
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn typed_round_trip() {
        #[derive(serde::Deserialize, Debug, PartialEq)]
        struct Cut {
            id: String,
            start: f64,
            approved: bool,
        }
        let value =
            parse(r#"{"id": "cut_1", "start": 12, "approved": true, "extra": [1]}"#).unwrap();
        let cut: Cut = from_value(&value).unwrap();
        assert_eq!(
            cut,
            Cut {
                id: "cut_1".into(),
                start: 12.0,
                approved: true
            }
        );
        assert_eq!(
            to_serde_json(&parse("[18446744073709551616]").unwrap()),
            Err(JsonError::NumberTooLarge)
        );
        assert_eq!(
            to_serde_json(&parse("[NaN]").unwrap()),
            Err(JsonError::NotFinite)
        );
    }
}
