//! A small JSON reader (RFC 8259) for the glb reader and the sample list (T0.7a; docs/mimari/kabuk.md "3."): the
//! values as `JSON.parse` gives them to the source project's reader (kaynak:web/js/glb.js), with no outside crate
//! (K8). Numbers are f64, correctly rounded as JavaScript reads them; an object keeps its keys in order and a key given
//! twice reads as its last value.

/// The deepest nesting read: a deeper text is refused rather than taking the stack.
const MAX_DEPTH: usize = 512;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Reads a whole text: one value with white space around it.
    pub fn parse(text: &str) -> Result<Json, String> {
        let mut reader = Reader { bytes: text.as_bytes(), at: 0 };
        reader.space();
        let value = reader.value(0)?;
        reader.space();
        if reader.at < reader.bytes.len() {
            return Err(reader.error("text after the value"));
        }
        Ok(value)
    }

    /// The value of a key of an object (the last one given), none for another value.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value of a key unless it is missing or null: what `value.key ?? default` takes instead of the default.
    pub fn given(&self, key: &str) -> Option<&Json> {
        self.get(key).filter(|v| **v != Json::Null)
    }

    /// The keys of an object, in order (`Object.keys`); none for another value.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        let entries = match self {
            Json::Object(entries) => entries.as_slice(),
            _ => &[],
        };
        entries.iter().map(|(k, _)| k.as_str())
    }

    /// Element `index` of an array, where `index` is a JSON number that is a whole index of it (as `array[index]`).
    pub fn at(&self, index: &Json) -> Option<&Json> {
        match self {
            Json::Array(items) => items.get(index.as_index()?),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Number(x) => Some(*x),
            _ => None,
        }
    }

    /// A number that is a whole, non-negative value an index or a size can take.
    pub fn as_index(&self) -> Option<usize> {
        let x = self.as_f64()?;
        (x >= 0.0 && x.fract() == 0.0 && x <= u32::MAX as f64).then_some(x as usize)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Whether JavaScript takes the value as true in a condition.
    pub fn truthy(&self) -> bool {
        match self {
            Json::Null => false,
            Json::Bool(b) => *b,
            Json::Number(x) => *x != 0.0 && !x.is_nan(),
            Json::String(s) => !s.is_empty(),
            Json::Array(_) | Json::Object(_) => true,
        }
    }
}

/// The value as a message shows it (a template string of the source project's reader): a number as JavaScript writes
/// a whole one, a string as it is, anything else as JSON-like text.
impl std::fmt::Display for Json {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Json::Null => write!(f, "null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Number(x) => write!(f, "{x}"),
            Json::String(s) => write!(f, "{s}"),
            Json::Array(items) => {
                let items: Vec<String> = items.iter().map(Json::to_string).collect();
                write!(f, "{}", items.join(","))
            }
            Json::Object(_) => write!(f, "[object Object]"),
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn error(&self, what: &str) -> String {
        format!("JSON: {what} at byte {}", self.at)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("an unknown word"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err(self.error("nesting deeper than 512"));
        }
        match self.peek() {
            None => Err(self.error("the end of the text where a value was due")),
            Some(b'{') => {
                self.at += 1;
                let mut entries = Vec::new();
                self.space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Json::Object(entries));
                }
                loop {
                    self.space();
                    if self.peek() != Some(b'"') {
                        return Err(self.error("a key that is not a string"));
                    }
                    let key = self.string()?;
                    self.space();
                    if self.peek() != Some(b':') {
                        return Err(self.error("no colon after a key"));
                    }
                    self.at += 1;
                    self.space();
                    entries.push((key, self.value(depth + 1)?));
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Json::Object(entries));
                        }
                        _ => return Err(self.error("no comma or brace after a member")),
                    }
                }
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.space();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    self.space();
                    items.push(self.value(depth + 1)?);
                    self.space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return Err(self.error("no comma or bracket after an element")),
                    }
                }
            }
            Some(b'"') => self.string().map(Json::String),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'n') => self.word("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("an unexpected character")),
        }
    }

    /// A number by the JSON grammar; its value is the f64 nearest to it, as JavaScript reads it.
    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        let digits = |r: &mut Self| {
            let from = r.at;
            while matches!(r.peek(), Some(b'0'..=b'9')) {
                r.at += 1;
            }
            r.at > from
        };
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => {
                digits(self);
            }
            _ => return Err(self.error("a number without digits")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !digits(self) {
                return Err(self.error("a number without digits after its point"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !digits(self) {
                return Err(self.error("a number without digits in its exponent"));
            }
        }
        // ASCII digits and signs: the slice is text.
        let text = std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| self.error("a number"))?;
        text.parse().map(Json::Number).map_err(|_| self.error("a number"))
    }

    /// A string with its escapes. A lone surrogate, which a Rust string cannot hold, reads as U+FFFD.
    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let Some(byte) = self.peek() else { return Err(self.error("a string without its end")) };
            self.at += 1;
            match byte {
                b'"' => return String::from_utf8(out).map_err(|_| self.error("a string that is not UTF-8")),
                b'\\' => {
                    let Some(escape) = self.peek() else { return Err(self.error("a string without its end")) };
                    self.at += 1;
                    let c = match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let high = self.hex()?;
                            if (0xd800..0xdc00).contains(&high) && self.bytes[self.at..].starts_with(b"\\u") {
                                let back = self.at;
                                self.at += 2;
                                let low = self.hex()?;
                                if (0xdc00..0xe000).contains(&low) {
                                    char::from_u32(0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)).unwrap_or('\u{fffd}')
                                } else {
                                    self.at = back;
                                    '\u{fffd}'
                                }
                            } else {
                                char::from_u32(high).unwrap_or('\u{fffd}')
                            }
                        }
                        _ => return Err(self.error("an unknown escape")),
                    };
                    let mut buf = [0; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                0..0x20 => return Err(self.error("a control character in a string")),
                _ => out.push(byte),
            }
        }
    }

    fn hex(&mut self) -> Result<u32, String> {
        let digits = self.bytes.get(self.at..self.at + 4).ok_or_else(|| self.error("a short \\u escape"))?;
        let text = std::str::from_utf8(digits).map_err(|_| self.error("a \\u escape"))?;
        let value = u32::from_str_radix(text, 16).map_err(|_| self.error("a \\u escape"))?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(self.error("a \\u escape"));
        }
        self.at += 4;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_read_as_javascript_reads_them() {
        let text = r#" {"a": [1, -2.5e3, 0.7071067811865476, true, false, null], "s": "x\"\\\/\n\u00e7\ud83d\ude00", "a": {}} "#;
        let value = Json::parse(text).unwrap();
        // The key given twice reads as its last value; the keys keep their order.
        assert_eq!(value.get("a"), Some(&Json::Object(Vec::new())));
        assert_eq!(value.keys().collect::<Vec<_>>(), ["a", "s", "a"]);
        assert_eq!(value.get("s").and_then(Json::as_str), Some("x\"\\/\nç😀"));
        let Json::Object(entries) = &value else { panic!() };
        let items = entries[0].1.as_array().unwrap();
        assert_eq!(items[2].as_f64(), Some(std::f64::consts::FRAC_1_SQRT_2));
        assert_eq!(items[1].as_f64(), Some(-2500.0));
        assert_eq!((items[0].as_index(), items[1].as_index(), items[2].as_index()), (Some(1), None, None));
        assert_eq!(entries[0].1.at(&Json::Number(3.0)), Some(&Json::Bool(true)));
        assert_eq!(entries[0].1.at(&Json::Number(1.5)), None);
        assert_eq!(format!("{} {} {}", Json::Number(3.0), Json::Number(1.5), Json::String("x".into())), "3 1.5 x");
    }

    #[test]
    fn what_is_not_json_is_refused() {
        for text in ["", "{", "[1,]", "{\"a\" 1}", "01", "1.", "-", "\"a", "\"\u{1}\"", "tru", "1 2", "{\"a\":1,}", "\"\\x\""] {
            assert!(Json::parse(text).is_err(), "{text:?}");
        }
        assert!(Json::parse(&"[".repeat(600)).unwrap_err().contains("nesting"));
        // A lone surrogate is not lost: it reads as U+FFFD.
        assert_eq!(Json::parse(r#""\ud800x""#).unwrap(), Json::String("\u{fffd}x".into()));
    }
}
