//! Turns any `Serialize` type into a [`Value`] without losing NaN, the
//! infinities or 128-bit integers (`serde_json::to_value` turns a NaN into
//! `null`, which would hide an error the fingerprint must report).
//!
//! The shapes are those `serde_json` uses: structs become objects with their
//! fields in declaration order, `None` and `()` become `null`, unit enum
//! variants become strings, other variants become `{"Variant": ...}`, bytes
//! become arrays of integers.
//!
//! Map keys must be strings, characters, integers, floats or booleans, and
//! become strings as Python's `json.dumps` writes them (`1` → `"1"`,
//! `1.0` → `"1.0"`, `true` → `"true"`, `None` → `"null"`).

use serde::ser::{self, Serialize};

use super::JsonError;
use super::number::py_float_repr;
use super::value::{Int, Object, Value};

/// Converts `value` to a [`Value`].
///
/// # Errors
///
/// [`JsonError::Serialize`] when a type's `Serialize` reports an error or a
/// map key is not a string, number or boolean.
pub fn to_value<T: Serialize + ?Sized>(value: &T) -> Result<Value, JsonError> {
    value.serialize(ValueSerializer)
}

impl ser::Error for JsonError {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Self::Serialize(msg.to_string())
    }
}

struct ValueSerializer;

pub struct SeqBuilder {
    items: Vec<Value>,
}

pub struct VariantSeqBuilder {
    variant: &'static str,
    items: Vec<Value>,
}

pub struct MapBuilder {
    pairs: Vec<(String, Value)>,
    next_key: Option<String>,
}

pub struct VariantMapBuilder {
    variant: &'static str,
    pairs: Vec<(String, Value)>,
}

fn single(key: &str, value: Value) -> Value {
    let mut object = Object::new();
    object.insert(key, value);
    Value::Object(object)
}

impl ser::Serializer for ValueSerializer {
    type Ok = Value;
    type Error = JsonError;
    type SerializeSeq = SeqBuilder;
    type SerializeTuple = SeqBuilder;
    type SerializeTupleStruct = SeqBuilder;
    type SerializeTupleVariant = VariantSeqBuilder;
    type SerializeMap = MapBuilder;
    type SerializeStruct = MapBuilder;
    type SerializeStructVariant = VariantMapBuilder;

    fn serialize_bool(self, v: bool) -> Result<Value, JsonError> {
        Ok(Value::Bool(v))
    }
    fn serialize_i8(self, v: i8) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_i16(self, v: i16) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_i32(self, v: i32) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_i64(self, v: i64) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_i128(self, v: i128) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_u8(self, v: u8) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_u16(self, v: u16) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_u32(self, v: u32) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_u64(self, v: u64) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_u128(self, v: u128) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_f32(self, v: f32) -> Result<Value, JsonError> {
        Ok(Value::Float(f64::from(v)))
    }
    fn serialize_f64(self, v: f64) -> Result<Value, JsonError> {
        Ok(Value::Float(v))
    }
    fn serialize_char(self, v: char) -> Result<Value, JsonError> {
        Ok(Value::String(v.to_string()))
    }
    fn serialize_str(self, v: &str) -> Result<Value, JsonError> {
        Ok(Value::from(v))
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Value, JsonError> {
        Ok(Value::Array(v.iter().map(|b| Value::from(*b)).collect()))
    }
    fn serialize_none(self) -> Result<Value, JsonError> {
        Ok(Value::Null)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Value, JsonError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Value, JsonError> {
        Ok(Value::Null)
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Value, JsonError> {
        Ok(Value::Null)
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Value, JsonError> {
        Ok(Value::from(variant))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Value, JsonError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Value, JsonError> {
        Ok(single(variant, value.serialize(ValueSerializer)?))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<SeqBuilder, JsonError> {
        Ok(SeqBuilder {
            items: Vec::with_capacity(len.unwrap_or(0)),
        })
    }
    fn serialize_tuple(self, len: usize) -> Result<SeqBuilder, JsonError> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<SeqBuilder, JsonError> {
        self.serialize_seq(Some(len))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantSeqBuilder, JsonError> {
        Ok(VariantSeqBuilder {
            variant,
            items: Vec::with_capacity(len),
        })
    }
    fn serialize_map(self, len: Option<usize>) -> Result<MapBuilder, JsonError> {
        Ok(MapBuilder {
            pairs: Vec::with_capacity(len.unwrap_or(0)),
            next_key: None,
        })
    }
    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<MapBuilder, JsonError> {
        self.serialize_map(Some(len))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantMapBuilder, JsonError> {
        Ok(VariantMapBuilder {
            variant,
            pairs: Vec::with_capacity(len),
        })
    }
}

impl ser::SerializeSeq for SeqBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }
    fn end(self) -> Result<Value, JsonError> {
        Ok(Value::Array(self.items))
    }
}

impl ser::SerializeTuple for SeqBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Value, JsonError> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleStruct for SeqBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Value, JsonError> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleVariant for VariantSeqBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }
    fn end(self) -> Result<Value, JsonError> {
        Ok(single(self.variant, Value::Array(self.items)))
    }
}

impl ser::SerializeMap for MapBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), JsonError> {
        self.next_key = Some(key.serialize(KeySerializer)?);
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), JsonError> {
        let key = self
            .next_key
            .take()
            .ok_or_else(|| JsonError::Serialize("a map value came before its key".to_owned()))?;
        self.pairs.push((key, value.serialize(ValueSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Value, JsonError> {
        Ok(Value::Object(Object::from_pairs(self.pairs)))
    }
}

impl ser::SerializeStruct for MapBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), JsonError> {
        self.pairs
            .push((key.to_owned(), value.serialize(ValueSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Value, JsonError> {
        Ok(Value::Object(Object::from_pairs(self.pairs)))
    }
}

impl ser::SerializeStructVariant for VariantMapBuilder {
    type Ok = Value;
    type Error = JsonError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), JsonError> {
        self.pairs
            .push((key.to_owned(), value.serialize(ValueSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Value, JsonError> {
        Ok(single(
            self.variant,
            Value::Object(Object::from_pairs(self.pairs)),
        ))
    }
}

/// Writes a map key as the string Python's `json.dumps` would use.
struct KeySerializer;

fn bad_key() -> JsonError {
    JsonError::Serialize("a map key must be text, a number or true/false".to_owned())
}

impl ser::Serializer for KeySerializer {
    type Ok = String;
    type Error = JsonError;
    type SerializeSeq = ser::Impossible<String, JsonError>;
    type SerializeTuple = ser::Impossible<String, JsonError>;
    type SerializeTupleStruct = ser::Impossible<String, JsonError>;
    type SerializeTupleVariant = ser::Impossible<String, JsonError>;
    type SerializeMap = ser::Impossible<String, JsonError>;
    type SerializeStruct = ser::Impossible<String, JsonError>;
    type SerializeStructVariant = ser::Impossible<String, JsonError>;

    fn serialize_bool(self, v: bool) -> Result<String, JsonError> {
        Ok(if v { "true" } else { "false" }.to_owned())
    }
    fn serialize_i8(self, v: i8) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_i16(self, v: i16) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_i32(self, v: i32) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_i64(self, v: i64) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_i128(self, v: i128) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_u8(self, v: u8) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_u16(self, v: u16) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_u32(self, v: u32) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_u64(self, v: u64) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_u128(self, v: u128) -> Result<String, JsonError> {
        Ok(Int::from(v).to_string())
    }
    fn serialize_f32(self, v: f32) -> Result<String, JsonError> {
        self.serialize_f64(f64::from(v))
    }
    fn serialize_f64(self, v: f64) -> Result<String, JsonError> {
        // Python writes float keys with repr and refuses NaN and infinity.
        if v.is_finite() {
            Ok(py_float_repr(v))
        } else {
            Err(JsonError::NotFinite)
        }
    }
    fn serialize_char(self, v: char) -> Result<String, JsonError> {
        Ok(v.to_string())
    }
    fn serialize_str(self, v: &str) -> Result<String, JsonError> {
        Ok(v.to_owned())
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<String, JsonError> {
        Err(bad_key())
    }
    fn serialize_none(self) -> Result<String, JsonError> {
        Ok("null".to_owned())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<String, JsonError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<String, JsonError> {
        Ok("null".to_owned())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<String, JsonError> {
        Ok("null".to_owned())
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<String, JsonError> {
        Ok(variant.to_owned())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<String, JsonError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<String, JsonError> {
        Err(bad_key())
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, JsonError> {
        Err(bad_key())
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, JsonError> {
        Err(bad_key())
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, JsonError> {
        Err(bad_key())
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, JsonError> {
        Err(bad_key())
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, JsonError> {
        Err(bad_key())
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, JsonError> {
        Err(bad_key())
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, JsonError> {
        Err(bad_key())
    }
}

/// [`Value`] serialises with any `serde` serializer. Integers beyond 128
/// bits are written as floats (the nearest value), so use this module's
/// writers, not another serializer, when exact text matters.
impl Serialize for Value {
    fn serialize<S: ser::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use ser::{SerializeMap, SerializeSeq};
        match self {
            Value::Null => serializer.serialize_unit(),
            Value::Bool(b) => serializer.serialize_bool(*b),
            Value::Int(i) => {
                if let Some(n) = i.to_i64() {
                    serializer.serialize_i64(n)
                } else if let Some(n) = i.to_u64() {
                    serializer.serialize_u64(n)
                } else if let Some(n) = i.to_i128() {
                    serializer.serialize_i128(n)
                } else if let Ok(n) = i.as_str().parse::<u128>() {
                    serializer.serialize_u128(n)
                } else {
                    serializer.serialize_f64(i.to_f64())
                }
            }
            Value::Float(f) => serializer.serialize_f64(*f),
            Value::String(s) => serializer.serialize_str(s),
            Value::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Value::Object(object) => {
                let mut map = serializer.serialize_map(Some(object.len()))?;
                for (key, item) in object.iter() {
                    map.serialize_entry(key, item)?;
                }
                map.end()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(serde::Serialize)]
    struct Segment {
        start: f64,
        end: f64,
        text: String,
        speaker: Option<String>,
    }

    #[derive(serde::Serialize)]
    enum Shape {
        Unit,
        Wrapped(u8),
        Pair(u8, u8),
        Named { a: u8 },
    }

    #[test]
    fn struct_fields_keep_order() {
        let value = to_value(&Segment {
            start: 0.0,
            end: 2.12,
            text: " Hello.".into(),
            speaker: None,
        })
        .unwrap();
        let keys: Vec<_> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["start", "end", "text", "speaker"]);
        assert_eq!(value.get("start"), Some(&Value::Float(0.0)));
        assert_eq!(value.get("speaker"), Some(&Value::Null));
    }

    #[test]
    fn nan_survives_to_be_refused() {
        let value = to_value(&[f64::NAN]).unwrap();
        assert!(super::super::canonical_json(&value).is_err());
    }

    #[test]
    fn enums_take_serde_json_shapes() {
        let value = to_value(&vec![
            Shape::Unit,
            Shape::Wrapped(1),
            Shape::Pair(1, 2),
            Shape::Named { a: 3 },
        ])
        .unwrap();
        assert_eq!(
            super::super::canonical_json(&value).unwrap(),
            r#"["Unit",{"Wrapped":1},{"Pair":[1,2]},{"Named":{"a":3}}]"#
        );
    }

    #[test]
    fn keys_become_python_strings() {
        let mut ints = BTreeMap::new();
        ints.insert(1, "a");
        ints.insert(2, "b");
        assert_eq!(
            super::super::canonical_json(&to_value(&ints).unwrap()).unwrap(),
            r#"{"1":"a","2":"b"}"#
        );
        let mut bools = BTreeMap::new();
        bools.insert(true, 1);
        assert_eq!(
            super::super::canonical_json(&to_value(&bools).unwrap()).unwrap(),
            r#"{"true":1}"#
        );
        let mut vecs = BTreeMap::new();
        vecs.insert(vec![1], 1);
        assert!(to_value(&vecs).is_err());
    }

    #[test]
    fn value_round_trips_through_serde_json() {
        let value = super::super::parse(r#"{"a":[1,2.5,"x",null,true]}"#).unwrap();
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(text, r#"{"a":[1,2.5,"x",null,true]}"#);
    }
}
