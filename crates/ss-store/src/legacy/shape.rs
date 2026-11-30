//! Keeping a 1.1.1 JSON object exact while its fields move into columns.
//!
//! A [`Splitter`] takes fields out of an object into typed column values.
//! What it cannot take (unknown keys, or a known key with an unexpected
//! type) stays in the object's [`Shape`] verbatim, with the original value
//! of every time column and the list of known keys that were absent. A
//! [`Joiner`] puts the object back together from the columns and the
//! shape, so writing it out again gives the same canonical fingerprint.
//!
//! A column written later by the new app wins over the kept original: a
//! time is written from its original value only while the milliseconds
//! still match it.

use ss_core::Millis;
use ss_core::json::{self, Object, Value};

use crate::error::Result;

/// What an object had beyond its columns.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    /// Members with no column, or whose value did not fit the column.
    pub rest: Object,
    /// The original value of each time column, by key.
    pub exact: Object,
    /// Known keys the object did not have.
    pub absent: Vec<String>,
    /// Shapes of nested objects whose fields also became columns.
    pub nested: Vec<(String, Shape)>,
}

impl Shape {
    fn is_empty(&self) -> bool {
        self.rest.is_empty()
            && self.exact.is_empty()
            && self.absent.is_empty()
            && self.nested.is_empty()
    }

    pub(crate) fn to_value(&self) -> Value {
        let mut out = Object::new();
        if !self.rest.is_empty() {
            out.insert("rest", Value::Object(self.rest.clone()));
        }
        if !self.exact.is_empty() {
            out.insert("exact", Value::Object(self.exact.clone()));
        }
        if !self.absent.is_empty() {
            out.insert(
                "absent",
                Value::Array(
                    self.absent
                        .iter()
                        .map(|k| Value::from(k.as_str()))
                        .collect(),
                ),
            );
        }
        if !self.nested.is_empty() {
            let nested: Object = self
                .nested
                .iter()
                .map(|(k, s)| (k.clone(), s.to_value()))
                .collect();
            out.insert("nested", Value::Object(nested));
        }
        Value::Object(out)
    }

    pub(crate) fn from_value(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        let take_object = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        Self {
            rest: take_object("rest"),
            exact: take_object("exact"),
            absent: object
                .get("absent")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            nested: object
                .get("nested")
                .and_then(Value::as_object)
                .map(|n| {
                    n.iter()
                        .map(|(k, v)| (k.to_owned(), Self::from_value(v)))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// The shape as stored in an `extra` column: `None` when there is
    /// nothing to keep. The text keeps member order and exact numbers.
    #[must_use]
    pub fn to_extra(&self) -> Option<String> {
        (!self.is_empty()).then(|| json::python_indented_json(&self.to_value(), 0))
    }

    /// Reads an `extra` column back.
    ///
    /// # Errors
    ///
    /// The stored text is not JSON (the column was damaged).
    pub fn from_extra(text: Option<&str>) -> Result<Self> {
        match text {
            None => Ok(Self::default()),
            Some(text) => Ok(Self::from_value(&json::parse(text)?)),
        }
    }

    /// Takes the shape of a nested object out, leaving an empty default.
    pub fn take_nested(&mut self, key: &str) -> Shape {
        match self.nested.iter().position(|(k, _)| k == key) {
            Some(at) => self.nested.remove(at).1,
            None => Shape::default(),
        }
    }

    /// Forgets anything kept for `key`, after the app writes its column.
    pub fn forget(&mut self, key: &str) {
        self.rest.remove(key);
        self.exact.remove(key);
        self.absent.retain(|k| k != key);
    }
}

/// Converts a legacy number of seconds to milliseconds.
#[must_use]
pub fn seconds_to_ms(value: &Value) -> Option<i64> {
    let secs = match value {
        Value::Int(i) => i.to_f64(),
        Value::Float(f) => *f,
        _ => return None,
    };
    Millis::from_secs_f64(secs).ok().map(Millis::as_millis)
}

/// Milliseconds as legacy seconds.
#[must_use]
pub fn ms_to_seconds(ms: i64) -> Value {
    Value::Float(Millis::from_millis(ms).as_secs_f64())
}

/// Takes typed fields out of one object.
pub struct Splitter {
    object: Object,
    shape: Shape,
}

impl Splitter {
    #[must_use]
    pub fn new(object: Object) -> Self {
        Self {
            object,
            shape: Shape::default(),
        }
    }

    /// Takes `key` if `convert` accepts its value. Absent keys are recorded;
    /// refused values stay in the shape.
    fn take<T>(&mut self, key: &str, convert: impl FnOnce(&Value) -> Option<T>) -> Option<T> {
        let Some(value) = self.object.get(key) else {
            self.shape.absent.push(key.to_owned());
            return None;
        };
        let taken = convert(value)?;
        self.object.remove(key);
        Some(taken)
    }

    pub fn string(&mut self, key: &str) -> Option<String> {
        self.take(key, |v| v.as_str().map(str::to_owned))
    }

    /// A string or `null`.
    pub fn opt_string(&mut self, key: &str) -> Option<Option<String>> {
        self.take(key, |v| match v {
            Value::Null => Some(None),
            Value::String(s) => Some(Some(s.clone())),
            _ => None,
        })
    }

    pub fn bool(&mut self, key: &str) -> Option<bool> {
        self.take(key, |v| match v {
            Value::Bool(b) => Some(*b),
            _ => None,
        })
    }

    pub fn int(&mut self, key: &str) -> Option<i64> {
        self.take(key, |v| match v {
            Value::Int(i) => i.to_i64(),
            _ => None,
        })
    }

    /// A time in seconds, as milliseconds; the original value is kept.
    pub fn time(&mut self, key: &str) -> Option<i64> {
        let original = self.object.get(key).cloned();
        let ms = self.take(key, seconds_to_ms)?;
        if let Some(original) = original {
            self.shape.exact.insert(key, original);
        }
        Some(ms)
    }

    /// A time or `null`.
    pub fn opt_time(&mut self, key: &str) -> Option<Option<i64>> {
        let original = self.object.get(key).cloned();
        let ms = self.take(key, |v| match v {
            Value::Null => Some(None),
            other => seconds_to_ms(other).map(Some),
        })?;
        if let (Some(original), Some(_)) = (original, ms) {
            self.shape.exact.insert(key, original);
        }
        Some(ms)
    }

    /// `[start, end]` in seconds or `null`; the original array is kept.
    pub fn opt_bounds(&mut self, key: &str) -> Option<Option<(i64, i64)>> {
        let original = self.object.get(key).cloned();
        let bounds = self.take(key, |v| match v {
            Value::Null => Some(None),
            Value::Array(items) if items.len() == 2 => {
                Some(Some((seconds_to_ms(&items[0])?, seconds_to_ms(&items[1])?)))
            }
            _ => None,
        })?;
        if let (Some(original), Some(_)) = (original, bounds) {
            self.shape.exact.insert(key, original);
        }
        Some(bounds)
    }

    /// An array whose every item `convert` accepts.
    pub fn array<T>(
        &mut self,
        key: &str,
        mut convert: impl FnMut(&Value) -> Option<T>,
    ) -> Option<Vec<T>> {
        self.take(key, |v| v.as_array()?.iter().map(&mut convert).collect())
    }

    /// An array of objects, each split by `split`.
    pub fn objects<T>(
        &mut self,
        key: &str,
        mut split: impl FnMut(Splitter) -> T,
    ) -> Option<Vec<T>> {
        self.take(key, |v| {
            let items = v.as_array()?;
            if !items.iter().all(|i| i.as_object().is_some()) {
                return None;
            }
            Some(
                items
                    .iter()
                    .filter_map(Value::as_object)
                    .map(|o| split(Splitter::new(o.clone())))
                    .collect(),
            )
        })
    }

    /// A nested object whose fields become columns too.
    pub fn nested<T>(&mut self, key: &str, split: impl FnOnce(&mut Splitter) -> T) -> Option<T> {
        let object = self.take(key, |v| v.as_object().cloned())?;
        let mut inner = Splitter::new(object);
        let taken = split(&mut inner);
        let shape = inner.finish();
        self.shape.nested.push((key.to_owned(), shape));
        Some(taken)
    }

    /// An object of objects, in order.
    pub fn object_map(&mut self, key: &str) -> Option<Vec<(String, Object)>> {
        self.take(key, |v| {
            v.as_object()?
                .iter()
                .map(|(k, v)| Some((k.to_owned(), v.as_object()?.clone())))
                .collect()
        })
    }

    /// An object of strings, in order.
    pub fn string_map(&mut self, key: &str) -> Option<Vec<(String, String)>> {
        self.take(key, |v| {
            v.as_object()?
                .iter()
                .map(|(k, v)| Some((k.to_owned(), v.as_str()?.to_owned())))
                .collect()
        })
    }

    /// Ends the split: everything not taken is kept.
    #[must_use]
    pub fn finish(mut self) -> Shape {
        self.shape.rest = self.object;
        self.shape
    }
}

/// Puts one object back together, in the given key order.
pub struct Joiner {
    shape: Shape,
    out: Object,
}

impl Joiner {
    #[must_use]
    pub fn new(shape: Shape) -> Self {
        Self {
            shape,
            out: Object::new(),
        }
    }

    /// Emits `key`: the kept value if there is one, nothing if the key was
    /// absent, else the column's value.
    pub fn put(&mut self, key: &str, column: impl FnOnce() -> Value) {
        if let Some(kept) = self.shape.rest.remove(key) {
            self.out.insert(key, kept);
        } else if !self.shape.absent.iter().any(|k| k == key) {
            self.out.insert(key, column());
        }
    }

    /// Emits `key` only if it was kept (a member with no column), so kept
    /// members come out in their original place.
    pub fn keep(&mut self, key: &str) {
        if let Some(kept) = self.shape.rest.remove(key) {
            self.out.insert(key, kept);
        }
    }

    /// Emits a time column, as its original value while that still matches.
    pub fn put_time(&mut self, key: &str, ms: i64) {
        let exact = self.shape.exact.get(key).cloned();
        self.put(key, || match exact {
            Some(v) if seconds_to_ms(&v) == Some(ms) => v,
            _ => ms_to_seconds(ms),
        });
    }

    pub fn put_opt_time(&mut self, key: &str, ms: Option<i64>) {
        match ms {
            Some(ms) => self.put_time(key, ms),
            None => self.put(key, || Value::Null),
        }
    }

    pub fn put_opt_bounds(&mut self, key: &str, bounds: Option<(i64, i64)>) {
        let exact = self.shape.exact.get(key).cloned();
        self.put(key, || match bounds {
            None => Value::Null,
            Some((a, b)) => match exact {
                Some(Value::Array(items))
                    if items.len() == 2
                        && seconds_to_ms(&items[0]) == Some(a)
                        && seconds_to_ms(&items[1]) == Some(b) =>
                {
                    Value::Array(items)
                }
                _ => Value::Array(vec![ms_to_seconds(a), ms_to_seconds(b)]),
            },
        });
    }

    /// Emits a nested object built by `join` from its own shape.
    pub fn put_nested(&mut self, key: &str, join: impl FnOnce(&mut Joiner)) {
        let inner_shape = self.shape.take_nested(key);
        self.put(key, || {
            let mut inner = Joiner::new(inner_shape);
            join(&mut inner);
            Value::Object(inner.finish())
        });
    }

    /// Ends the join: kept members not emitted yet follow, in their order.
    #[must_use]
    pub fn finish(mut self) -> Object {
        for (key, value) in self.shape.rest {
            self.out.insert(key, value);
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(text: &str) -> Object {
        json::parse(text).unwrap().as_object().unwrap().clone()
    }

    #[test]
    fn splits_and_joins_exactly() {
        let text =
            r#"{"start": 371.40999999999997, "end": 2, "text": 5, "flag": true, "more": [1]}"#;
        let mut s = Splitter::new(object(text));
        let start = s.time("start");
        let end = s.time("end");
        let words = s.string("text");
        let flag = s.bool("flag");
        let missing = s.bool("missing");
        let shape = s.finish();
        assert_eq!(
            (start, end, words, flag, missing),
            (Some(371_410), Some(2000), None, Some(true), None)
        );
        let stored = shape.to_extra().unwrap();
        let shape = Shape::from_extra(Some(&stored)).unwrap();
        let mut j = Joiner::new(shape);
        j.put_time("start", 371_410);
        j.put_time("end", 2000);
        j.put("text", || Value::from("unused"));
        j.put("flag", || Value::Bool(true));
        j.put("missing", || Value::Bool(false));
        let back = Value::Object(j.finish());
        assert_eq!(
            json::fingerprint(&back).unwrap(),
            json::fingerprint(&json::parse(text).unwrap()).unwrap()
        );
        assert_eq!(
            json::canonical_json(&back).unwrap(),
            r#"{"end":2,"flag":true,"more":[1],"start":371.40999999999997,"text":5}"#
        );
    }

    #[test]
    fn a_changed_time_is_written_from_its_column() {
        let mut s = Splitter::new(object(r#"{"start": 1.2346}"#));
        assert_eq!(s.time("start"), Some(1235));
        let mut j = Joiner::new(s.finish());
        j.put_time("start", 1500);
        assert_eq!(
            json::canonical_json(&Value::Object(j.finish())).unwrap(),
            r#"{"start":1.5}"#
        );
    }
}
