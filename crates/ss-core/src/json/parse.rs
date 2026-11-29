//! A JSON reader that accepts what Python's `json.loads` accepts and keeps
//! what it keeps, so files written by 1.1.1 read back to the same values.
//!
//! Why not `serde_json`: its `Value` holds at most 64-bit integers and no
//! NaN or infinity, and turning on its `arbitrary_precision` feature would
//! change number handling for every crate in the build (features are
//! unified), including Tauri's. 1.1.1 writes `NaN` and `Infinity` whenever a
//! float is not finite (`json.dumps` allows them by default) and Python
//! integers have no size limit, so a small dedicated reader is the safer way
//! to read those files exactly.
//!
//! Python behaviour kept on purpose:
//! - `NaN`, `Infinity` and `-Infinity` are read as floats.
//! - A number with a fraction or exponent is a float (`1.0`, `1e2`); others
//!   are exact integers of any length. A float too large becomes infinity.
//! - A repeated key keeps its first position and its last value.
//! - Raw control characters inside strings are refused (`strict=True`).
//!
//! One deliberate difference: an escaped lone surrogate such as `"\ud800"`
//! is refused. Python reads it, but such text can never be written as UTF-8,
//! so no 1.1.1 file or database row can contain one.

use super::JsonError;
use super::value::{Int, Object, Value};

/// Deepest nesting accepted. Python's limit is its recursion limit (about
/// 1000); 1.1.1 data nests fewer than 20 levels.
pub const MAX_DEPTH: usize = 512;

/// Reads JSON text the way Python's `json.loads` does.
///
/// # Errors
///
/// [`JsonError::Parse`] with the line and column, as Python counts them.
pub fn parse(text: &str) -> Result<Value, JsonError> {
    let mut parser = Parser {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        depth: 0,
    };
    parser.skip_whitespace();
    let value = parser.value()?;
    parser.skip_whitespace();
    if parser.pos != parser.bytes.len() {
        return Err(parser.error("there is more text after the end of the data"));
    }
    Ok(value)
}

/// Reads UTF-8 bytes as JSON. A byte-order mark is refused, as 1.1.1's
/// `read_json` (UTF-8, not UTF-8-SIG) refuses it.
///
/// # Errors
///
/// [`JsonError::NotUtf8`] or [`JsonError::Parse`].
pub fn parse_slice(bytes: &[u8]) -> Result<Value, JsonError> {
    let text = std::str::from_utf8(bytes).map_err(|_| JsonError::NotUtf8)?;
    parse(text)
}

struct Parser<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn error(&self, reason: &str) -> JsonError {
        let before = self.text.get(..self.pos).unwrap_or(self.text);
        let line = before.matches('\n').count() + 1;
        let column = match before.rfind('\n') {
            Some(at) => before[at + 1..].chars().count() + 1,
            None => before.chars().count() + 1,
        };
        JsonError::Parse {
            line,
            column,
            reason: reason.to_owned(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn eat_literal(&mut self, literal: &str) -> bool {
        if self.bytes[self.pos..].starts_with(literal.as_bytes()) {
            self.pos += literal.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Result<Value, JsonError> {
        match self.peek() {
            None => Err(self.error("the data ends too early")),
            Some(b'{') => self.nested(Self::object),
            Some(b'[') => self.nested(Self::array),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b'n') if self.eat_literal("null") => Ok(Value::Null),
            Some(b't') if self.eat_literal("true") => Ok(Value::Bool(true)),
            Some(b'f') if self.eat_literal("false") => Ok(Value::Bool(false)),
            Some(b'N') if self.eat_literal("NaN") => Ok(Value::Float(f64::NAN)),
            Some(b'I') if self.eat_literal("Infinity") => Ok(Value::Float(f64::INFINITY)),
            Some(b'-') if self.eat_literal("-Infinity") => Ok(Value::Float(f64::NEG_INFINITY)),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("expected a value")),
        }
    }

    fn nested(
        &mut self,
        inner: fn(&mut Self) -> Result<Value, JsonError>,
    ) -> Result<Value, JsonError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("the data is nested too deeply"));
        }
        self.depth += 1;
        let result = inner(self);
        self.depth -= 1;
        result
    }

    fn object(&mut self) -> Result<Value, JsonError> {
        self.pos += 1; // '{'
        let mut pairs = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(Object::new()));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a name in double quotes"));
            }
            let key = self.string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(self.error("expected ':' after a name"));
            }
            self.pos += 1;
            self.skip_whitespace();
            let value = self.value()?;
            pairs.push((key, value));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(Object::from_pairs(pairs)));
                }
                _ => return Err(self.error("expected ',' or '}'")),
            }
        }
    }

    fn array(&mut self) -> Result<Value, JsonError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.value()?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.error("expected ',' or ']'")),
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        self.pos - start
    }

    /// Python's number pattern: `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][-+]?[0-9]+)?`.
    /// A fraction or exponent is only taken when it is complete; otherwise
    /// the number ends before it (and the leftover text is an error later).
    fn number(&mut self) -> Result<Value, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.error("expected a value")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') && matches!(self.bytes.get(self.pos + 1), Some(b'0'..=b'9')) {
            self.pos += 1;
            self.digits();
            is_float = true;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mark = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.digits() == 0 {
                self.pos = mark;
            } else {
                is_float = true;
            }
        }
        let literal = &self.text[start..self.pos];
        if is_float {
            // Correctly rounded, like Python's float(); too large becomes inf.
            literal
                .parse::<f64>()
                .map(Value::Float)
                .map_err(|_| self.error("a number could not be read"))
        } else {
            Int::parse(literal)
                .map(Value::Int)
                .ok_or_else(|| self.error("a number could not be read"))
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let digits = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| self.error("a \\u escape needs four hex digits"))?;
        let mut code = 0u32;
        for &b in digits {
            let nibble = char::from(b)
                .to_digit(16)
                .ok_or_else(|| self.error("a \\u escape needs four hex digits"))?;
            code = code * 16 + nibble;
        }
        self.pos += 4;
        Ok(code)
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let run_start = self.pos;
            while let Some(b) = self.peek() {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            out.push_str(&self.text[run_start..self.pos]);
            match self.peek() {
                None => return Err(self.error("a piece of text is missing its closing quote")),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    let escape = self.peek().ok_or_else(|| {
                        self.error("a piece of text is missing its closing quote")
                    })?;
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape()?),
                        _ => {
                            self.pos -= 2;
                            return Err(self.error("unknown escape after a backslash"));
                        }
                    }
                }
                Some(_) => return Err(self.error("a control character is inside text")),
            }
        }
    }

    fn unicode_escape(&mut self) -> Result<char, JsonError> {
        let first = self.hex4()?;
        let code = if (0xD800..0xDC00).contains(&first) {
            // A high surrogate must be followed by an escaped low surrogate.
            let low = if self.bytes[self.pos..].starts_with(b"\\u") {
                let mark = self.pos;
                self.pos += 2;
                let low = self.hex4()?;
                if (0xDC00..0xE000).contains(&low) {
                    Some(low)
                } else {
                    self.pos = mark;
                    None
                }
            } else {
                None
            };
            match low {
                Some(low) => 0x10000 + ((first - 0xD800) << 10) + (low - 0xDC00),
                None => {
                    return Err(
                        self.error("text holds half of a character pair (a lone surrogate)")
                    );
                }
            }
        } else {
            first
        };
        char::from_u32(code)
            .ok_or_else(|| self.error("text holds half of a character pair (a lone surrogate)"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Value {
        parse(text).unwrap()
    }

    #[test]
    fn numbers_follow_python() {
        assert_eq!(parsed("1"), Value::from(1));
        assert_eq!(parsed("-0"), Value::from(0));
        assert_eq!(parsed("1.0"), Value::Float(1.0));
        assert_eq!(parsed("1E2"), Value::Float(100.0));
        assert_eq!(parsed("1e400"), Value::Float(f64::INFINITY));
        assert!(matches!(parsed("NaN"), Value::Float(f) if f.is_nan()));
        assert_eq!(parsed("-Infinity"), Value::Float(f64::NEG_INFINITY));
        assert_eq!(
            parsed("123456789012345678901234567890123456789"),
            Value::Int(Int::parse("123456789012345678901234567890123456789").unwrap())
        );
    }

    #[test]
    fn malformed_numbers_are_refused() {
        for text in ["01", "1.", ".5", "-", "1e", "+1", "1.e5", "--1", "-Inf"] {
            assert!(parse(text).is_err(), "{text} should be refused");
        }
    }

    #[test]
    fn strings_decode_escapes() {
        assert_eq!(parsed(r#""é—😀\/\b\f""#), Value::from("é—😀/\u{8}\u{c}"));
        assert!(parse(r#""\ud800""#).is_err());
        assert!(parse(r#""\udc00""#).is_err());
        assert!(parse(r#""\ud800A""#).is_err());
        assert!(parse("\"tab\there\"").is_err());
        assert!(parse(r#""\x""#).is_err());
        assert!(parse(r#""open"#).is_err());
    }

    #[test]
    fn structure() {
        let value = parsed(" { \"b\" : [ 1 , { } , [ ] ] , \"a\" : null } \n");
        let object = value.as_object().unwrap();
        assert_eq!(object.keys().collect::<Vec<_>>(), ["b", "a"]);
        assert!(parse("[1,]").is_err());
        assert!(parse("{\"a\":1,}").is_err());
        assert!(parse("[1] x").is_err());
        assert!(parse("").is_err());
        assert!(parse("\u{feff}{}").is_err());
    }

    #[test]
    fn errors_have_positions() {
        let JsonError::Parse { line, column, .. } = parse("{\n  \"a\": x\n}").unwrap_err() else {
            panic!("expected a parse error");
        };
        assert_eq!((line, column), (2, 8));
    }

    #[test]
    fn depth_is_limited() {
        let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
        assert!(parse(&deep).is_err());
        let ok = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
        assert!(parse(&ok).is_ok());
    }
}
