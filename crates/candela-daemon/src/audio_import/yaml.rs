//! A small YAML reader for Solaar's `config.yaml` (description 3.5, 4.5):
//! block sequences and mappings by indentation, flow `{…}` and `[…]`
//! collections (also over several lines), plain, single- and double-quoted
//! scalars, and comments. Values become JSON values; numbers, booleans
//! (`true`, `false`, and YAML 1.1's `yes`, `no`, `on`, `off`) and `null`
//! are recognised, everything else is text.
//!
//! What it never does (3.5, reader's choice): resolve tags (`!…`), anchors
//! (`&…`) or aliases (`*…`), or read block scalars (`|`, `>`). Such a value
//! becomes `null` and is named in [`Doc::refused`]; the rest is read. Nesting
//! deeper than [`MAX_DEPTH`] is refused, so a crafted file can't exhaust the
//! stack. Whether Solaar writes tags for some settings is open (description
//! 14.16): such a setting shows as not read.

use serde_json::{Map, Number, Value};

/// Deepest nesting read; Solaar's files nest three deep.
pub(super) const MAX_DEPTH: usize = 32;

/// A document read.
#[derive(Debug, PartialEq)]
pub(super) struct Doc {
    pub value: Value,
    /// Values not read, each with why.
    pub refused: Vec<String>,
}

/// One line: its indentation and its text, a comment taken off.
#[derive(Clone, Debug)]
struct Ln {
    indent: usize,
    text: String,
    no: usize,
}

/// `line` without a comment (a `#` at the start or after a space, outside
/// quotes).
fn strip_comment(line: &str) -> &str {
    let (mut single, mut double) = (false, false);
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single && prev != '\\' => double = !double,
            '#' if !single && !double && prev.is_whitespace() => return &line[..i],
            _ => {}
        }
        prev = c;
    }
    line
}

/// Reads `text`.
pub(super) fn parse(text: &str) -> Result<Doc, String> {
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        if raw.contains('\t') && raw.trim_start_matches(' ').starts_with('\t') {
            return Err(format!("line {}: a tab in the indentation", i + 1));
        }
        let t = strip_comment(raw).trim_end();
        let body = t.trim_start();
        if body.is_empty() || body == "---" || body.starts_with("%") {
            continue;
        }
        if body == "..." {
            break;
        }
        lines.push(Ln { indent: t.len() - body.len(), text: body.to_string(), no: i + 1 });
    }
    let mut p = Parser { lines, at: 0, refused: Vec::new() };
    if p.lines.is_empty() {
        return Ok(Doc { value: Value::Null, refused: Vec::new() });
    }
    let indent = p.lines[0].indent;
    let value = p.block(indent, 0, "")?;
    if let Some(l) = p.lines.get(p.at) {
        return Err(format!("line {}: not where it belongs", l.no));
    }
    Ok(Doc { value, refused: p.refused })
}

struct Parser {
    lines: Vec<Ln>,
    at: usize,
    refused: Vec<String>,
}

/// Whether `text` starts a sequence item.
fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// The colon that ends a mapping key in `text`, outside quotes and brackets.
fn key_colon(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if matches!(bytes.first(), Some(b'[' | b'{')) {
        return None;
    }
    let (mut single, mut double) = (false, false);
    for (i, c) in text.char_indices() {
        match c {
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            ':' if !single && !double && (text[i + 1..].is_empty() || text[i + 1..].starts_with(' ')) => return Some(i),
            _ => {}
        }
    }
    None
}

impl Parser {
    fn refuse(&mut self, path: &str, why: &str) -> Value {
        self.refused.push(format!("{}: {why}", if path.is_empty() { "the document" } else { path }));
        Value::Null
    }

    /// The block at `indent` (the current line's).
    fn block(&mut self, indent: usize, depth: usize, path: &str) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err(format!("nested deeper than {MAX_DEPTH} levels"));
        }
        let Some(first) = self.lines.get(self.at) else { return Ok(Value::Null) };
        if is_item(&first.text) {
            self.sequence(indent, depth, path)
        } else if key_colon(&first.text).is_some() {
            self.mapping(indent, depth, path)
        } else {
            let l = first.clone();
            self.at += 1;
            let text = self.continued(l.text, indent);
            self.inline(&text, depth, path)
        }
    }

    /// `text` with the lines after it that continue it (indented deeper).
    fn continued(&mut self, mut text: String, indent: usize) -> String {
        while let Some(next) = self.lines.get(self.at) {
            let open = text.matches(['[', '{']).count() > text.matches([']', '}']).count();
            if next.indent <= indent && !open {
                break;
            }
            text.push(' ');
            text.push_str(&next.text);
            self.at += 1;
        }
        text
    }

    fn sequence(&mut self, indent: usize, depth: usize, path: &str) -> Result<Value, String> {
        let mut out = Vec::new();
        while let Some(l) = self.lines.get(self.at).cloned() {
            if l.indent != indent || !is_item(&l.text) {
                if l.indent > indent {
                    return Err(format!("line {}: not where it belongs", l.no));
                }
                break;
            }
            let here = format!("{path}[{}]", out.len());
            let rest = l.text[1..].trim_start();
            if rest.is_empty() {
                self.at += 1;
                match self.lines.get(self.at) {
                    Some(n) if n.indent > indent => {
                        let ni = n.indent;
                        out.push(self.block(ni, depth + 1, &here)?);
                    }
                    _ => out.push(Value::Null),
                }
            } else {
                // The item's text stands as a line of its own, at its column.
                let col = indent + (l.text.len() - rest.len());
                self.lines[self.at] = Ln { indent: col, text: rest.to_string(), no: l.no };
                out.push(self.block(col, depth + 1, &here)?);
            }
        }
        Ok(Value::Array(out))
    }

    fn mapping(&mut self, indent: usize, depth: usize, path: &str) -> Result<Value, String> {
        let mut out = Map::new();
        while let Some(l) = self.lines.get(self.at).cloned() {
            if l.indent != indent {
                if l.indent > indent {
                    return Err(format!("line {}: not where it belongs", l.no));
                }
                break;
            }
            let Some(colon) = key_colon(&l.text) else {
                if is_item(&l.text) {
                    break;
                }
                return Err(format!("line {}: a line without a key in a mapping", l.no));
            };
            let key = match self.scalar(l.text[..colon].trim(), path)? {
                Value::String(s) => s,
                Value::Null => "null".into(),
                other => other.to_string(),
            };
            let here = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
            let rest = l.text[colon + 1..].trim();
            self.at += 1;
            let value = if rest.is_empty() {
                match self.lines.get(self.at) {
                    Some(n) if n.indent > indent => {
                        let ni = n.indent;
                        self.block(ni, depth + 1, &here)?
                    }
                    // A sequence may sit at its key's indentation.
                    Some(n) if n.indent == indent && is_item(&n.text) => self.sequence(indent, depth + 1, &here)?,
                    _ => Value::Null,
                }
            } else {
                let text = self.continued(rest.to_string(), indent);
                self.inline(&text, depth + 1, &here)?
            };
            if !out.contains_key(&key) {
                out.insert(key, value);
            }
        }
        Ok(Value::Object(out))
    }

    /// A value written on its line(s): a scalar or a flow collection.
    fn inline(&mut self, text: &str, depth: usize, path: &str) -> Result<Value, String> {
        let t = text.trim();
        if t.starts_with('{') || t.starts_with('[') {
            let chars: Vec<char> = t.chars().collect();
            let mut i = 0;
            let v = self.flow(&chars, &mut i, depth, path)?;
            skip_spaces(&chars, &mut i);
            if i != chars.len() {
                return Err(format!("{path}: text after a closed collection"));
            }
            return Ok(v);
        }
        self.scalar(t, path)
    }

    /// A scalar; tags, anchors, aliases and block scalars are refused.
    fn scalar(&mut self, t: &str, path: &str) -> Result<Value, String> {
        let Some(first) = t.chars().next() else { return Ok(Value::Null) };
        Ok(match first {
            '!' => self.refuse(path, "a tag, which Candela doesn’t resolve"),
            '&' => self.refuse(path, "an anchor, which Candela doesn’t resolve"),
            '*' => self.refuse(path, "an alias, which Candela doesn’t resolve"),
            '|' | '>' => self.refuse(path, "a block of text, which Candela doesn’t read"),
            '"' => Value::String(double_quoted(t).ok_or_else(|| format!("{path}: a quoted text that doesn’t end"))?),
            '\'' => {
                let inner = t.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')).ok_or_else(|| format!("{path}: a quoted text that doesn’t end"))?;
                Value::String(inner.replace("''", "'"))
            }
            _ => plain(t),
        })
    }

    /// A flow collection at `chars[*i]`.
    fn flow(&mut self, chars: &[char], i: &mut usize, depth: usize, path: &str) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err(format!("nested deeper than {MAX_DEPTH} levels"));
        }
        let close = match chars.get(*i) {
            Some('{') => '}',
            Some('[') => ']',
            _ => return Err(format!("{path}: not a collection")),
        };
        *i += 1;
        let mut list = Vec::new();
        let mut map = Map::new();
        loop {
            skip_spaces(chars, i);
            match chars.get(*i) {
                None => return Err(format!("{path}: a collection that doesn’t end")),
                Some(c) if *c == close => {
                    *i += 1;
                    break;
                }
                _ => {}
            }
            let here = format!("{path}[{}]", list.len() + map.len());
            let first = self.flow_value(chars, i, depth, &here)?;
            skip_spaces(chars, i);
            if close == '}' {
                let key = match &first {
                    Value::String(s) => s.clone(),
                    Value::Null => "null".into(),
                    other => other.to_string(),
                };
                let value = if chars.get(*i) == Some(&':') {
                    *i += 1;
                    skip_spaces(chars, i);
                    if matches!(chars.get(*i), Some(',' | '}')) { Value::Null } else { self.flow_value(chars, i, depth, &format!("{path}.{key}"))? }
                } else {
                    Value::Null
                };
                map.entry(key).or_insert(value);
            } else {
                list.push(first);
            }
            skip_spaces(chars, i);
            match chars.get(*i) {
                Some(',') => *i += 1,
                Some(c) if *c == close => {}
                _ => return Err(format!("{path}: a collection whose items aren’t separated by commas")),
            }
        }
        Ok(if close == '}' { Value::Object(map) } else { Value::Array(list) })
    }

    fn flow_value(&mut self, chars: &[char], i: &mut usize, depth: usize, path: &str) -> Result<Value, String> {
        match chars.get(*i) {
            Some('{' | '[') => self.flow(chars, i, depth + 1, path),
            Some(q @ ('"' | '\'')) => {
                let q = *q;
                let start = *i;
                *i += 1;
                while let Some(c) = chars.get(*i) {
                    if *c == '\\' && q == '"' {
                        *i += 2;
                        continue;
                    }
                    if *c == q {
                        if q == '\'' && chars.get(*i + 1) == Some(&'\'') {
                            *i += 2;
                            continue;
                        }
                        *i += 1;
                        let text: String = chars[start..*i].iter().collect();
                        return self.scalar(&text, path);
                    }
                    *i += 1;
                }
                Err(format!("{path}: a quoted text that doesn’t end"))
            }
            _ => {
                let start = *i;
                while let Some(c) = chars.get(*i) {
                    if matches!(c, ',' | '}' | ']') || (*c == ':' && chars.get(*i + 1).is_none_or(|n| n.is_whitespace() || matches!(n, ',' | '}' | ']'))) {
                        break;
                    }
                    *i += 1;
                }
                let text: String = chars[start..*i].iter().collect();
                self.scalar(text.trim(), path)
            }
        }
    }
}

fn skip_spaces(chars: &[char], i: &mut usize) {
    while chars.get(*i).is_some_and(|c| c.is_whitespace()) {
        *i += 1;
    }
}

/// A double-quoted scalar's text, its escapes read.
fn double_quoted(t: &str) -> Option<String> {
    let inner = t.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return chars.as_str().trim().is_empty().then_some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '0' => out.push('\0'),
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// A plain scalar: a number, a boolean, null, or text.
fn plain(t: &str) -> Value {
    match t {
        "~" | "null" | "Null" | "NULL" => return Value::Null,
        _ => {}
    }
    match t.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => return Value::Bool(true),
        "false" | "no" | "off" => return Value::Bool(false),
        _ => {}
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"))
        && let Ok(n) = i64::from_str_radix(hex, 16)
    {
        return Value::Number(n.into());
    }
    if let Ok(n) = t.parse::<i64>() {
        return Value::Number(n.into());
    }
    if t.chars().any(|c| c.is_ascii_digit())
        && let Ok(f) = t.parse::<f64>()
        && let Some(n) = Number::from_f64(f)
    {
        return Value::Number(n);
    }
    Value::String(t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn solaars_shapes_read() {
        let text = "- 1.1.14\n- _NAME: PRO X Wireless Gaming Headset\n  _serial: 1A2B3C4D  # its serial\n  _absent: [hires-smooth-invert, 'x']\n  sidetone: 60\n  equalizer: {0: 1, 1: -2.5,\n    2: 0}\n  dpi_extended: {LOD: LOW, X: 800, Y: 800}\n  report_rate: 1\n  _sensitive:\n    sidetone: true\n- _NAME: \"G502 \\\"X\\\"\"\n  list:\n  - a\n  - b\n";
        let d = parse(text).unwrap();
        assert!(d.refused.is_empty());
        assert_eq!(d.value[0], json!("1.1.14"));
        let h = &d.value[1];
        assert_eq!(h["_NAME"], "PRO X Wireless Gaming Headset");
        assert_eq!(h["_serial"], "1A2B3C4D");
        assert_eq!(h["sidetone"], 60);
        assert_eq!(h["equalizer"], json!({"0": 1, "1": -2.5, "2": 0}));
        assert_eq!(h["dpi_extended"]["LOD"], "LOW");
        assert_eq!(h["_absent"], json!(["hires-smooth-invert", "x"]));
        assert_eq!(h["_sensitive"]["sidetone"], true);
        assert_eq!(d.value[2]["_NAME"], "G502 \"X\"");
        assert_eq!(d.value[2]["list"], json!(["a", "b"]));
    }

    #[test]
    fn tags_anchors_and_aliases_are_refused_and_the_rest_read() {
        let d = parse("- 1.1\n- _NAME: x\n  a: !!python/object:foo 3\n  b: &one 4\n  c: *one\n  d: |\n  sidetone: 5\n").unwrap();
        assert_eq!(d.refused.len(), 4, "{:?}", d.refused);
        assert_eq!(d.value[1]["sidetone"], 5);
        assert_eq!(d.value[1]["a"], Value::Null);
    }

    #[test]
    fn broken_and_deep_text_is_refused_without_overflowing() {
        assert!(parse("- a\n  b: c\n d").is_err());
        assert!(parse("x: {a: 1").is_err());
        let deep = format!("x: {}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(parse(&deep).is_err());
        let mut nested = String::new();
        for i in 0..200 {
            nested.push_str(&" ".repeat(i));
            nested.push_str("- \n");
        }
        let _ = parse(&nested);
        let mut keys = String::new();
        for i in 0..200 {
            keys.push_str(&format!("{}k:\n", " ".repeat(i)));
        }
        assert!(parse(&keys).is_err());
    }
}
