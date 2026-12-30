//! TextMate themes (`.tmTheme`): Apple property lists in XML, read as far as theme
//! files need. Like T3 Code's `plistValue` (`apps/web/src/openVsxThemes.ts` at
//! 8d1497d4, MIT, © 2026 T3 Tools Inc.), only `dict`, `array`, `key` and `string`
//! mean something; any other value reads as null.
//!
//! A small XML reader of its own: elements, text, comments, CDATA and the five
//! predefined entities plus character references. A document type with an internal
//! subset (where entities would be declared) is refused, so no entity can expand.
//! Nesting stops at [`super::jsonc::MAX_DEPTH`]; callers cap the size.

use super::jsonc::{J, MAX_DEPTH};

enum Node {
    Element { name: String, children: Vec<Node> },
    Text(String),
}

impl Node {
    fn elements(children: &[Node]) -> impl Iterator<Item = (&str, &[Node])> {
        children.iter().filter_map(|n| match n {
            Node::Element { name, children } => Some((name.as_str(), children.as_slice())),
            Node::Text(_) => None,
        })
    }
}

fn text_of(children: &[Node]) -> String {
    let mut out = String::new();
    for n in children {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Element { children, .. } => out.push_str(&text_of(children)),
        }
    }
    out
}

/// The value a property list holds: its `<plist>`'s first element.
pub fn parse(text: &str) -> Result<J, String> {
    let mut r = Reader { text, i: 0 };
    r.prolog()?;
    let root = r.element(0)?;
    r.misc()?;
    if r.i < text.len() {
        return Err("not a property list: more after its end".into());
    }
    match root {
        Node::Element { name, children } if name == "plist" => Ok(Node::elements(&children)
            .next()
            .map_or(J::Null, |(name, children)| value(name, children))),
        _ => Err("not a property list".into()),
    }
}

fn value(name: &str, children: &[Node]) -> J {
    match name {
        "dict" => {
            let items: Vec<(&str, &[Node])> = Node::elements(children).collect();
            let mut out: Vec<(String, J)> = Vec::new();
            for pair in items.chunks_exact(2) {
                let ((kn, kc), (vn, vc)) = (pair[0], pair[1]);
                if kn != "key" {
                    continue;
                }
                let key = text_of(kc);
                let v = value(vn, vc);
                match out.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = v,
                    None => out.push((key, v)),
                }
            }
            J::Obj(out)
        }
        "array" => J::Arr(Node::elements(children).map(|(n, c)| value(n, c)).collect()),
        "string" => J::Str(text_of(children)),
        _ => J::Null,
    }
}

struct Reader<'a> {
    text: &'a str,
    i: usize,
}

impl Reader<'_> {
    fn rest(&self) -> &str {
        &self.text[self.i..]
    }

    fn skip_space(&mut self) {
        let n = self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
        self.i += n;
    }

    /// Skips past `end`, which must come.
    fn skip_past(&mut self, end: &str, what: &str) -> Result<(), String> {
        match self.rest().find(end) {
            Some(at) => {
                self.i += at + end.len();
                Ok(())
            }
            None => Err(format!("not a property list: {what} is not closed")),
        }
    }

    /// Comments, processing instructions and spaces between elements.
    fn misc(&mut self) -> Result<(), String> {
        loop {
            self.skip_space();
            if self.rest().starts_with("<!--") {
                self.skip_past("-->", "a comment")?;
            } else if self.rest().starts_with("<?") {
                self.skip_past("?>", "a processing instruction")?;
            } else {
                return Ok(());
            }
        }
    }

    /// The byte-order mark, the XML declaration and the document type.
    fn prolog(&mut self) -> Result<(), String> {
        if self.rest().starts_with('\u{feff}') {
            self.i += '\u{feff}'.len_utf8();
        }
        loop {
            self.misc()?;
            if self.rest().starts_with("<!DOCTYPE") {
                let end = self.rest().find('>').ok_or("not a property list: the document type is not closed")?;
                if self.rest()[..end].contains('[') {
                    return Err("not a property list: it declares entities of its own".into());
                }
                self.i += end + 1;
            } else {
                return Ok(());
            }
        }
    }

    fn name(&mut self) -> Result<String, String> {
        let len = self
            .rest()
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')))
            .unwrap_or(self.rest().len());
        if len == 0 {
            return Err("not a property list: an element has no name".into());
        }
        let name = self.rest()[..len].to_string();
        self.i += len;
        Ok(name)
    }

    fn element(&mut self, depth: usize) -> Result<Node, String> {
        if depth >= MAX_DEPTH {
            return Err("not a property list: nested too deeply".into());
        }
        if !self.rest().starts_with('<') {
            return Err("not a property list: an element is missing".into());
        }
        self.i += 1;
        let name = self.name()?;
        // Attributes are read past (quoted values may hold '>').
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.i += 2;
                return Ok(Node::Element { name, children: Vec::new() });
            }
            if rest.starts_with('>') {
                self.i += 1;
                break;
            }
            self.name()?;
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err("not a property list: an attribute has no value".into());
            }
            self.i += 1;
            self.skip_space();
            let quote = self.rest().chars().next().filter(|c| *c == '"' || *c == '\'');
            let Some(q) = quote else {
                return Err("not a property list: an attribute value is not quoted".into());
            };
            self.i += 1;
            self.skip_past(&q.to_string(), "an attribute value")?;
        }
        let mut children = Vec::new();
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Err(format!("not a property list: <{name}> is not closed"));
            }
            if let Some(after) = rest.strip_prefix("</") {
                let len = after.find('>').ok_or("not a property list: a closing tag is not closed")?;
                if after[..len].trim_end() != name {
                    return Err(format!("not a property list: <{name}> is closed by </{}>", &after[..len]));
                }
                self.i += 2 + len + 1;
                return Ok(Node::Element { name, children });
            }
            if rest.starts_with("<!--") {
                self.skip_past("-->", "a comment")?;
            } else if rest.starts_with("<![CDATA[") {
                self.i += "<![CDATA[".len();
                let at = self.rest().find("]]>").ok_or("not a property list: a CDATA section is not closed")?;
                children.push(Node::Text(self.rest()[..at].to_string()));
                self.i += at + 3;
            } else if rest.starts_with("<?") {
                self.skip_past("?>", "a processing instruction")?;
            } else if rest.starts_with('<') {
                children.push(self.element(depth + 1)?);
            } else {
                let len = rest.find('<').unwrap_or(rest.len());
                children.push(Node::Text(unescape(&rest[..len])?));
                self.i += len;
            }
        }
    }
}

/// Text with its entities and character references replaced.
fn unescape(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after.find(';').filter(|&e| e <= 10).ok_or("not a property list: an entity is not closed")?;
        let entity = &after[..end];
        let c = match entity {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(h) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = entity.strip_prefix('#') {
                    d.parse::<u32>().ok()
                } else {
                    None
                };
                code.and_then(char::from_u32)
                    .filter(|c| *c != '\0')
                    .ok_or_else(|| format!("not a property list: unknown entity &{entity};"))?
            }
        };
        out.push(c);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEME: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>name</key><string>Tom &amp; Jerry &#x263A;</string>
  <!-- a comment -->
  <key>settings</key>
  <array>
    <dict>
      <key>settings</key>
      <dict><key>background</key><string>#272822</string><key>foreground</key><string><![CDATA[#F8F8F2]]></string></dict>
    </dict>
    <dict>
      <key>scope</key><string>comment</string>
      <key>settings</key><dict><key>foreground</key><string>#75715E</string></dict>
    </dict>
    <true/>
  </array>
</dict>
</plist>"#;

    #[test]
    fn a_textmate_theme_reads_as_its_values() {
        let v = parse(THEME).unwrap();
        assert_eq!(v.get("name").and_then(J::as_str), Some("Tom & Jerry ☺"));
        let settings = v.get("settings").and_then(J::as_arr).unwrap();
        assert_eq!(settings.len(), 3);
        assert_eq!(settings[0].get("settings").and_then(|s| s.get("foreground")).and_then(J::as_str), Some("#F8F8F2"));
        assert_eq!(settings[1].get("scope").and_then(J::as_str), Some("comment"));
        assert_eq!(settings[2], J::Null);
    }

    #[test]
    fn what_is_not_a_plain_property_list_is_refused() {
        for bad in [
            "",
            "<plist>",
            "<dict></dict>",
            "<plist><dict></plist>",
            "<!DOCTYPE plist [<!ENTITY a \"aaaa\">]><plist><string>&a;</string></plist>",
            "<plist><string>&a;</string></plist>",
            "<plist><string>&#0;</string></plist>",
            "<plist><string>x</string></plist> trailing",
            "<plist><!-- open </plist>",
            "<plist a=b></plist>",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        let deep = format!("<plist>{}{}</plist>", "<array>".repeat(200), "</array>".repeat(200));
        assert!(parse(&deep).unwrap_err().contains("nested too deeply"));
    }
}
