//! A JSON value that keeps what Python's `json` module keeps.
//!
//! `serde_json::Value` cannot hold integers beyond 64 bits, NaN or infinity,
//! and it forgets whether `1.0` was written as a float. 1.1.1 data can hold
//! all of these, and the canonical form depends on them, so this type does:
//!
//! - integers are exact decimal text of any length ([`Int`]);
//! - floats are `f64`, including NaN and the infinities Python writes as
//!   `NaN`, `Infinity` and `-Infinity` (canonical JSON refuses them later,
//!   as 1.1.1 does);
//! - objects keep insertion order, as a Python `dict` does, so a file can be
//!   written back in the same order.

use std::fmt;

/// An exact integer of any size, stored as normalised decimal text:
/// an optional `-`, then digits without leading zeros. Zero is `0`, never `-0`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Int(String);

impl Int {
    /// Parses decimal digits with an optional leading `-` (no `+`, no spaces,
    /// no underscores). Leading zeros are dropped and `-0` becomes `0`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let trimmed = digits.trim_start_matches('0');
        if trimmed.is_empty() {
            return Some(Self("0".to_owned()));
        }
        Some(Self(if negative {
            format!("-{trimmed}")
        } else {
            trimmed.to_owned()
        }))
    }

    /// The decimal text, for example `-12` or `18446744073709551616`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_negative(&self) -> bool {
        self.0.starts_with('-')
    }

    #[must_use]
    pub fn to_i64(&self) -> Option<i64> {
        self.0.parse().ok()
    }

    #[must_use]
    pub fn to_u64(&self) -> Option<u64> {
        self.0.parse().ok()
    }

    #[must_use]
    pub fn to_i128(&self) -> Option<i128> {
        self.0.parse().ok()
    }

    /// The nearest `f64`, as Python's `float(int)` gives; infinite when too
    /// large (where Python raises).
    #[must_use]
    pub fn to_f64(&self) -> f64 {
        self.0.parse().unwrap_or(f64::NAN)
    }
}

impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

macro_rules! int_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Int {
            fn from(value: $t) -> Self {
                Self(value.to_string())
            }
        }
    )*};
}
int_from!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

/// A JSON value with Python `json` semantics. See the module notes.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(Int),
    Float(f64),
    String(String),
    Array(Vec<Value>),
    Object(Object),
}

impl Value {
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// An integer or float as `f64` (Python `float(x)`). Booleans are not
    /// numbers here.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(i.to_f64()),
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// An integer that fits in `i64`. Floats are not converted.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(i) => i.to_i64(),
            _ => None,
        }
    }

    /// An integer that fits in `u64`. Floats are not converted.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(i) => i.to_u64(),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&Vec<Value>> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Value>> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }

    pub fn as_object_mut(&mut self) -> Option<&mut Object> {
        match self {
            Self::Object(o) => Some(o),
            _ => None,
        }
    }

    /// The member `key` of an object; `None` for other values.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object().and_then(|o| o.get(key))
    }

    /// Python truthiness: `None`, `False`, zero, and empty strings, lists and
    /// objects are false. 1.1.1 uses `x or default` in many readers.
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Int(i) => i.as_str() != "0",
            Self::Float(f) => *f != 0.0,
            Self::String(s) => !s.is_empty(),
            Self::Array(a) => !a.is_empty(),
            Self::Object(o) => !o.is_empty(),
        }
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<Int> for Value {
    fn from(value: Int) -> Self {
        Self::Int(value)
    }
}

macro_rules! value_from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(value: $t) -> Self {
                Self::Int(Int::from(value))
            }
        }
    )*};
}
value_from_int!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Self::Array(value)
    }
}

impl From<Object> for Value {
    fn from(value: Object) -> Self {
        Self::Object(value)
    }
}

/// Object members in insertion order with unique keys, like a Python `dict`.
///
/// Lookups are linear; 1.1.1 objects are small. Inserting a key that is
/// already present replaces its value and keeps its position, as a `dict` does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Object {
    entries: Vec<(String, Value)>,
}

impl Object {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds an object from members that may repeat a key: the last value
    /// wins and the first position is kept (what `json.loads` does).
    #[must_use]
    pub fn from_pairs(pairs: Vec<(String, Value)>) -> Self {
        use std::collections::HashMap;
        let mut index: HashMap<String, usize> = HashMap::with_capacity(pairs.len());
        let mut entries: Vec<(String, Value)> = Vec::with_capacity(pairs.len());
        for (key, value) in pairs {
            if let Some(&at) = index.get(&key) {
                if let Some(slot) = entries.get_mut(at) {
                    slot.1 = value;
                }
            } else {
                index.insert(key.clone(), entries.len());
                entries.push((key, value));
            }
        }
        Self { entries }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.entries
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    #[must_use]
    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Sets `key`, returning the old value. A new key goes at the end.
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<Value>) -> Option<Value> {
        let key = key.into();
        let value = value.into();
        if let Some(slot) = self.get_mut(&key) {
            return Some(std::mem::replace(slot, value));
        }
        self.entries.push((key, value));
        None
    }

    /// Removes `key`, keeping the order of the rest.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(at).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut Value)> {
        self.entries.iter_mut().map(|(k, v)| (k.as_str(), v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }
}

impl<K: Into<String>, V: Into<Value>> FromIterator<(K, V)> for Object {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self::from_pairs(
            iter.into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }
}

impl IntoIterator for Object {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<(String, Value)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_normalises() {
        assert_eq!(Int::parse("-0").unwrap().as_str(), "0");
        assert_eq!(Int::parse("007").unwrap().as_str(), "7");
        assert_eq!(Int::parse("-0012").unwrap().as_str(), "-12");
        assert!(Int::parse("+1").is_none());
        assert!(Int::parse("").is_none());
        assert!(Int::parse("-").is_none());
        assert!(Int::parse("1_0").is_none());
        assert_eq!(Int::parse("18446744073709551616").unwrap().to_u64(), None);
    }

    #[test]
    fn object_keeps_first_position_and_last_value() {
        let object = Object::from_pairs(vec![
            ("a".into(), Value::from(1)),
            ("b".into(), Value::from(2)),
            ("a".into(), Value::from(3)),
        ]);
        let keys: Vec<_> = object.keys().collect();
        assert_eq!(keys, ["a", "b"]);
        assert_eq!(object.get("a"), Some(&Value::from(3)));
    }

    #[test]
    fn insert_replaces_in_place() {
        let mut object = Object::new();
        object.insert("x", 1);
        object.insert("y", 2);
        assert_eq!(object.insert("x", 5), Some(Value::from(1)));
        assert_eq!(object.keys().collect::<Vec<_>>(), ["x", "y"]);
        assert_eq!(object.remove("x"), Some(Value::from(5)));
        assert_eq!(object.len(), 1);
    }

    #[test]
    fn truthiness_follows_python() {
        assert!(!Value::Null.is_truthy());
        assert!(!Value::from(0).is_truthy());
        assert!(!Value::from(-0.0).is_truthy());
        assert!(!Value::from("").is_truthy());
        assert!(Value::from("x").is_truthy());
        assert!(Value::Float(f64::NAN).is_truthy());
    }
}
