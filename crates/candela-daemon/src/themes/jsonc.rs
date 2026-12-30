//! JSON with comments and trailing commas (JSONC), as VS Code reads theme files and
//! extension manifests: a small reader of Candela's own for files from outside.
//!
//! - Objects keep their keys in order, as JavaScript does: the palette's colours
//!   come out in the order the theme lists them, as the page's engine sees them.
//!   A key given twice keeps its first place and its last value, as in
//!   `JSON.parse`.
//! - Nesting stops at [`MAX_DEPTH`], so a hostile file can't exhaust the stack.
//!   Callers cap the size of what they read.
//! - Anything else that isn't JSON is refused: unescaped control characters,
//!   single quotes, comments left open.

use std::collections::HashMap;

/// A JSONC value.
#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    /// The value at `key`, when this is an object that has it.
    pub fn get(&self, key: &str) -> Option<&J> {
        self.as_obj()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_obj(&self) -> Option<&[(String, J)]> {
        match self {
            J::Obj(o) => Some(o),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[J]> {
        match self {
            J::Arr(a) => Some(a),
            _ => None,
        }
    }
}

/// The deepest nesting read.
pub const MAX_DEPTH: usize = 64;

/// Reads a whole JSONC text: one value, with only spaces and comments around it.
pub fn parse(text: &str) -> Result<J, String> {
    let mut p = Parser { s: text.as_bytes(), text, i: 0 };
    p.space()?;
    let v = p.value(0)?;
    p.space()?;
    if p.i < p.s.len() {
        return Err(p.error("more after the end"));
    }
    Ok(v)
}

/// Reads a JSONC text that must hold an object.
pub fn parse_object(text: &str) -> Result<J, String> {
    match parse(text)? {
        v @ J::Obj(_) => Ok(v),
        _ => Err("it is not a JSON object".into()),
    }
}

struct Parser<'a> {
    s: &'a [u8],
    text: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> String {
        let before = &self.text.as_bytes()[..self.i.min(self.s.len())];
        let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
        let column = before.iter().rev().take_while(|&&b| b != b'\n').count() + 1;
        format!("not valid JSON: {what} at line {line}, column {column}")
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    /// Skips spaces, line breaks and comments. VS Code's reader also takes the
    /// Unicode spaces below; a byte-order mark anywhere is a space too.
    fn space(&mut self) -> Result<(), String> {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) => self.i += 1,
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'/') => {
                    while let Some(b) = self.peek() {
                        if b == b'\n' || b == b'\r' {
                            break;
                        }
                        self.i += 1;
                    }
                }
                Some(b'/') if self.s.get(self.i + 1) == Some(&b'*') => {
                    let rest = &self.text[self.i + 2..];
                    match rest.find("*/") {
                        Some(end) => self.i += 2 + end + 2,
                        None => return Err(self.error("a comment is not closed")),
                    }
                }
                Some(0xc2 | 0xe2 | 0xef) => {
                    let rest = &self.text[self.i..];
                    match rest.chars().next() {
                        Some(c @ ('\u{a0}' | '\u{2028}' | '\u{2029}' | '\u{feff}')) => self.i += c.len_utf8(),
                        _ => return Ok(()),
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<J, String> {
        if depth >= MAX_DEPTH {
            return Err(self.error("nested too deeply"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(J::Str),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.word("true", J::Bool(true)),
            Some(b'f') => self.word("false", J::Bool(false)),
            Some(b'n') => self.word("null", J::Null),
            Some(_) => Err(self.error("unexpected character")),
            None => Err(self.error("the text ends early")),
        }
    }

    fn word(&mut self, word: &str, v: J) -> Result<J, String> {
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            if self.peek().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(self.error("unexpected word"));
            }
            Ok(v)
        } else {
            Err(self.error("unexpected word"))
        }
    }

    fn number(&mut self) -> Result<J, String> {
        let start = self.i;
        let digits = |p: &mut Self| {
            let from = p.i;
            while p.peek().is_some_and(|b| b.is_ascii_digit()) {
                p.i += 1;
            }
            p.i > from
        };
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        if self.peek() == Some(b'0') {
            self.i += 1;
        } else if !digits(self) {
            return Err(self.error("a number has no digits"));
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if !digits(self) {
                return Err(self.error("a number has no digits after its point"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !digits(self) {
                return Err(self.error("a number has no exponent"));
            }
        }
        self.text[start..self.i]
            .parse::<f64>()
            .map(J::Num)
            .map_err(|_| self.error("not a number"))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self.text.get(self.i..self.i + 4).ok_or_else(|| self.error("a \\u escape ends early"))?;
        let v = u32::from_str_radix(digits, 16).map_err(|_| self.error("a \\u escape is not hex"))?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(self.error("a \\u escape is not hex"));
        }
        self.i += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1; // the opening quote
        let mut out = String::new();
        let mut run = self.i;
        loop {
            match self.peek() {
                None => return Err(self.error("a string is not closed")),
                Some(b'"') => {
                    out.push_str(&self.text[run..self.i]);
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    out.push_str(&self.text[run..self.i]);
                    self.i += 1;
                    let e = self.peek().ok_or_else(|| self.error("a string is not closed"))?;
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            let code = if (0xd800..0xdc00).contains(&hi) && self.s[self.i..].starts_with(b"\\u") {
                                let save = self.i;
                                self.i += 2;
                                let lo = self.hex4()?;
                                if (0xdc00..0xe000).contains(&lo) {
                                    0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00)
                                } else {
                                    self.i = save;
                                    0xfffd
                                }
                            } else {
                                hi
                            };
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(self.error("an unknown escape in a string")),
                    }
                    run = self.i;
                }
                Some(b) if b < 0x20 => return Err(self.error("a control character in a string")),
                Some(_) => self.i += 1,
            }
        }
    }

    fn array(&mut self, depth: usize) -> Result<J, String> {
        self.i += 1;
        let mut items = Vec::new();
        loop {
            self.space()?;
            match self.peek() {
                Some(b']') => {
                    self.i += 1;
                    return Ok(J::Arr(items));
                }
                Some(b',') if !items.is_empty() => return Err(self.error("two commas")),
                _ => {}
            }
            items.push(self.value(depth + 1)?);
            self.space()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {}
                _ => return Err(self.error("a comma or ] is missing")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<J, String> {
        self.i += 1;
        let mut entries: Vec<(String, J)> = Vec::new();
        // Keys to places once an object is big, so repeated keys stay cheap to find.
        let mut index: Option<HashMap<String, usize>> = None;
        loop {
            self.space()?;
            match self.peek() {
                Some(b'}') => {
                    self.i += 1;
                    return Ok(J::Obj(entries));
                }
                Some(b'"') => {}
                _ => return Err(self.error("a key is missing")),
            }
            let key = self.string()?;
            self.space()?;
            if self.peek() != Some(b':') {
                return Err(self.error("a colon is missing"));
            }
            self.i += 1;
            self.space()?;
            let v = self.value(depth + 1)?;
            let at = match &index {
                Some(ix) => ix.get(&key).copied(),
                None => entries.iter().position(|(k, _)| *k == key),
            };
            match at {
                Some(at) => entries[at].1 = v,
                None => {
                    if let Some(ix) = &mut index {
                        ix.insert(key.clone(), entries.len());
                    }
                    entries.push((key, v));
                    if index.is_none() && entries.len() >= 32 {
                        index = Some(entries.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect());
                    }
                }
            }
            self.space()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {}
                _ => return Err(self.error("a comma or } is missing")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonc_reads_comments_trailing_commas_and_keeps_key_order() {
        let v = parse(
            "\u{feff}// a theme\n{ \"name\": \"A\\u00e9\", /* inline */ \"colors\": { \"b\": \"#1\", \"a\": \"#2\", },\n\
             \"list\": [1, -2.5e3, true, null,], }",
        )
        .unwrap();
        assert_eq!(v.get("name").and_then(J::as_str), Some("Aé"));
        let keys: Vec<&str> = v.get("colors").unwrap().as_obj().unwrap().iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["b", "a"]);
        assert_eq!(
            v.get("list"),
            Some(&J::Arr(vec![J::Num(1.0), J::Num(-2500.0), J::Bool(true), J::Null]))
        );
        // A repeated key keeps its first place and its last value, as JSON.parse does.
        let v = parse(r#"{"a": 1, "b": 2, "a": 3}"#).unwrap();
        assert_eq!(v, J::Obj(vec![("a".into(), J::Num(3.0)), ("b".into(), J::Num(2.0))]));
        // Also once an object is big enough to have an index.
        let many: Vec<String> = (0..40).map(|i| format!("\"k{i}\": {i}")).collect();
        let v = parse(&format!("{{{}, \"k3\": \"x\"}}", many.join(","))).unwrap();
        assert_eq!(v.get("k3"), Some(&J::Str("x".into())));
        assert_eq!(v.as_obj().unwrap().len(), 40);
        assert_eq!(parse(r#""\ud83c\udfa8""#).unwrap(), J::Str("🎨".into()));
    }

    #[test]
    fn jsonc_refuses_what_is_not_json() {
        for bad in [
            "", "{", "{\"a\" 1}", "{\"a\": 1,,}", "[1,,2]", "[,]", "{'a': 1}", "{\"a\": 01}", "{\"a\": .5}",
            "{\"a\": 1} x", "/* open", "{\"a\": \"line\nbreak\"}", "{\"a\": \"\\x\"}", "{\"a\": tru}",
            "{\"a\": truex}", "{\"a\": 1e}", "{\"a\": -}", "[1 2]", "{a: 1}", "{\"a\": \"\\u12\"}",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert!(parse_object("[1]").is_err());
        // Nesting stops before the stack is in danger.
        let deep = format!("{}{}", "[".repeat(10_000), "]".repeat(10_000));
        assert!(parse(&deep).unwrap_err().contains("nested too deeply"));
        let ok = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(parse(&ok).is_ok());
        let err = parse("{\n  \"a\": x\n}").unwrap_err();
        assert!(err.contains("line 2, column 8"), "{err}");
    }
}
