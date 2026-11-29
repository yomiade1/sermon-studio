//! JSON writers: the canonical form behind every fingerprint, and the
//! indented form 1.1.1 uses for `job_manifest.json` and other files.

use super::JsonError;
use super::number::{integral_float_digits, py_float_repr};
use super::value::Value;

/// The canonical text of `value`, byte for byte what 1.1.1's
/// `core/checkpoints.py` `canonical_json` gives:
///
/// - keys sorted by code point (UTF-8 byte order is the same order);
/// - separators `,` and `:` with no spaces;
/// - non-ASCII characters written as they are, not escaped;
/// - a float with no fraction written as the exact integer (`2.0` → `2`,
///   `1e300` → all 301 digits, `-0.0` → `0`);
/// - other floats as Python's `repr` (`0.1`, `1.5e-07`).
///
/// # Errors
///
/// [`JsonError::NotFinite`] if any float is NaN or infinite.
pub fn canonical_json(value: &Value) -> Result<String, JsonError> {
    let mut out = String::new();
    write_canonical(value, &mut out)?;
    Ok(out)
}

fn write_canonical(value: &Value, out: &mut String) -> Result<(), JsonError> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(i) => out.push_str(i.as_str()),
        Value::Float(f) => {
            if !f.is_finite() {
                return Err(JsonError::NotFinite);
            }
            match integral_float_digits(*f) {
                Some(digits) => out.push_str(&digits),
                None => out.push_str(&py_float_repr(*f)),
            }
        }
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        Value::Object(object) => {
            let mut members: Vec<(&str, &Value)> = object.iter().collect();
            members.sort_unstable_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (n, (key, item)) in members.into_iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_canonical(item, out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// The text Python's `json.dumps(value, indent=indent, ensure_ascii=False)`
/// gives: members in their stored order, one per line, `": "` between a
/// key and its value, floats as `repr` (`1.0` stays `1.0`), and
/// non-finite floats as `NaN`, `Infinity` and `-Infinity`.
///
/// 1.1.1 writes `job_manifest.json` and package files this way with
/// `indent = 2` and no trailing newline (`core/fileutil.py`
/// `atomic_write_json`).
#[must_use]
pub fn python_indented_json(value: &Value, indent: usize) -> String {
    let mut out = String::new();
    write_indented(value, indent, 0, &mut out);
    out
}

fn newline(out: &mut String, indent: usize, level: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', indent * level));
}

fn write_indented(value: &Value, indent: usize, level: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(i) => out.push_str(i.as_str()),
        Value::Float(f) => {
            if f.is_nan() {
                out.push_str("NaN");
            } else if f.is_infinite() {
                out.push_str(if *f > 0.0 { "Infinity" } else { "-Infinity" });
            } else {
                out.push_str(&py_float_repr(*f));
            }
        }
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                newline(out, indent, level + 1);
                write_indented(item, indent, level + 1, out);
            }
            newline(out, indent, level);
            out.push(']');
        }
        Value::Object(object) => {
            if object.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (n, (key, item)) in object.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                newline(out, indent, level + 1);
                write_string(key, out);
                out.push_str(": ");
                write_indented(item, indent, level + 1, out);
            }
            newline(out, indent, level);
            out.push('}');
        }
    }
}

/// A JSON string as Python writes it with `ensure_ascii=False`: only `"`,
/// `\` and characters below U+0020 are escaped (`\n`, `\r`, `\t`, `\b`, `\f`
/// by name, the rest as lowercase `\u00XX`). DEL, U+0085 and U+2028 are
/// written as they are.
fn write_string(text: &str, out: &mut String) {
    out.push('"');
    let mut run_start = 0;
    for (at, ch) in text.char_indices() {
        let escape = match ch {
            '"' => Some("\\\""),
            '\\' => Some("\\\\"),
            '\n' => Some("\\n"),
            '\r' => Some("\\r"),
            '\t' => Some("\\t"),
            '\u{8}' => Some("\\b"),
            '\u{c}' => Some("\\f"),
            c if u32::from(c) < 0x20 => None,
            _ => continue,
        };
        out.push_str(&text[run_start..at]);
        match escape {
            Some(e) => out.push_str(e),
            None => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
        }
        run_start = at + ch.len_utf8();
    }
    out.push_str(&text[run_start..]);
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::super::parse::parse;
    use super::*;

    #[test]
    fn canonical_sorts_and_compacts() {
        let value = parse(r#"{"b": [1.0, 2.5], "a": {"y": null, "x": true}}"#).unwrap();
        assert_eq!(
            canonical_json(&value).unwrap(),
            r#"{"a":{"x":true,"y":null},"b":[1,2.5]}"#
        );
    }

    #[test]
    fn canonical_refuses_non_finite() {
        for text in ["NaN", "[Infinity]", "{\"a\": -Infinity}", "1e400"] {
            let value = parse(text).unwrap();
            assert!(matches!(canonical_json(&value), Err(JsonError::NotFinite)));
        }
    }

    #[test]
    fn indented_matches_python() {
        let value =
            parse(r#"{"b": [1.0, {}, []], "a": {"x": NaN, "y": 1e16}, "c": "é\n"}"#).unwrap();
        assert_eq!(
            python_indented_json(&value, 2),
            "{\n  \"b\": [\n    1.0,\n    {},\n    []\n  ],\n  \"a\": {\n    \"x\": NaN,\n    \"y\": 1e+16\n  },\n  \"c\": \"é\\n\"\n}"
        );
        assert_eq!(python_indented_json(&Value::Array(vec![]), 2), "[]");
    }

    #[test]
    fn string_escapes() {
        let mut out = String::new();
        write_string("a\"b\\c\u{0}\u{1f}\u{7f}\u{85}\u{2028}/", &mut out);
        assert_eq!(out, "\"a\\\"b\\\\c\\u0000\\u001f\u{7f}\u{85}\u{2028}/\"");
    }
}
