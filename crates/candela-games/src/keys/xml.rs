//! A small XML reader of our own, for the games that keep their keys in XML (Star
//! Citizen, Elite Dangerous): elements, attributes and text, nothing more.
//!
//! What XML can do besides is refused rather than half done: a document type (which
//! could declare entities of its own), entities other than the five XML has and
//! numbered characters, processing instructions other than the declaration at the
//! start, and includes. Comments are skipped and CDATA is text. A file cut off in the
//! middle, or a tag closed by another name, is an error with its line.

use super::quoted;
use std::fmt;

/// How deep elements may stand in each other. The games' files are four or five deep.
const MAX_DEPTH: usize = 64;
/// Elements and texts in one file (the space between two tags is a text). The largest
/// files seen are 66 KB (Elite) and 58 KB (Star Citizen): at an element and the space
/// before it in each 24 bytes or more, under 6,000.
const MAX_NODES: usize = 60_000;
/// Attributes of one tag. The most seen: 6 (an exported Star Citizen layout's
/// `ActionMaps`). Below this, looking for a name twice stays short.
const MAX_ATTRS: usize = 64;

/// An element: its name, its attributes in the file's order, what it holds, and the
/// line its tag starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub line: usize,
}

/// What an element holds: another element, or text (with its entities read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Element(Element),
    Text(String),
}

/// Why a file isn't read: in English, with the line where it went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct XmlError {
    pub text: String,
    pub line: usize,
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.text)
    }
}

impl From<XmlError> for super::KeysError {
    /// As a sentence, the way the page shows it.
    fn from(e: XmlError) -> Self {
        let mut chars = e.text.chars();
        let first: String = chars.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        super::KeysError::new(format!("{first}{}.", chars.as_str()), Some(e.line))
    }
}

impl Element {
    /// The value of attribute `name`.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// The elements it holds.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    /// Its text, the texts of the elements in it left out, trimmed.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for n in &self.children {
            if let Node::Text(t) = n {
                out.push_str(t);
            }
        }
        out.trim().to_string()
    }
}

/// Reads a whole document: its one root element.
pub(crate) fn parse(text: &str) -> Result<Element, XmlError> {
    let mut r = Reader { s: text.strip_prefix('\u{feff}').unwrap_or(text), at: 0, line: 1, nodes: 0 };
    r.prolog()?;
    if !r.rest().starts_with('<') {
        return Err(r.error(if r.rest().is_empty() { "the file has no element" } else { "text before the first element" }));
    }
    let root = r.element(0)?;
    r.misc()?;
    if !r.rest().is_empty() {
        return Err(r.error("more after the last element"));
    }
    Ok(root)
}

struct Reader<'a> {
    s: &'a str,
    at: usize,
    line: usize,
    /// Elements and texts read so far.
    nodes: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.at..]
    }

    fn error(&self, text: &str) -> XmlError {
        XmlError { text: text.to_string(), line: self.line }
    }

    /// Counts one more element or text; past [`MAX_NODES`], an error.
    fn count(&mut self) -> Result<(), XmlError> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(self.error(&format!("the file holds more than {MAX_NODES} elements and texts")));
        }
        Ok(())
    }

    /// The file ended where `what` was still open.
    fn cut(&self, what: &str) -> XmlError {
        XmlError { text: format!("the file ends in the middle of {what}"), line: self.line }
    }

    /// Moves on by `n` bytes, counting lines.
    fn skip(&mut self, n: usize) {
        let n = n.min(self.s.len() - self.at);
        self.line += self.s.as_bytes()[self.at..self.at + n].iter().filter(|&&b| b == b'\n').count();
        self.at += n;
    }

    fn skip_space(&mut self) {
        let n = self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
        self.skip(n);
    }

    /// Takes everything up to `end` and `end` itself; `None` (nothing taken) when the file
    /// ends first.
    fn until(&mut self, end: &str) -> Option<&'a str> {
        let i = self.rest().find(end)?;
        let taken = &self.rest()[..i];
        self.skip(i + end.len());
        Some(taken)
    }

    /// The declaration, comments and space before the root element. A document type
    /// is refused, as is any processing instruction but the declaration.
    fn prolog(&mut self) -> Result<(), XmlError> {
        self.skip_space();
        if self.rest().starts_with("<?xml") && self.rest()[5..].starts_with([' ', '\t', '\r', '\n', '?']) {
            self.until("?>").ok_or_else(|| self.cut("the declaration"))?;
        }
        self.misc()?;
        if self.rest().starts_with("<!DOCTYPE") || self.rest().starts_with("<!doctype") {
            return Err(self.error("the file has a document type, which Candela doesn't read"));
        }
        Ok(())
    }

    /// Space, comments; a processing instruction is refused.
    fn misc(&mut self) -> Result<(), XmlError> {
        loop {
            self.skip_space();
            if self.rest().starts_with("<!--") {
                self.comment()?;
            } else if self.rest().starts_with("<?") {
                return Err(self.error("the file has a processing instruction, which Candela doesn't read"));
            } else {
                return Ok(());
            }
        }
    }

    fn comment(&mut self) -> Result<(), XmlError> {
        self.skip(4);
        self.until("-->").map(|_| ()).ok_or_else(|| self.cut("a comment"))
    }

    fn name(&mut self) -> Result<&'a str, XmlError> {
        let rest = self.rest();
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '/' | '>' | '=' | '<' | '"' | '\'')).unwrap_or(rest.len());
        let name = &rest[..end];
        let first_ok = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == ':');
        if !first_ok || name.chars().any(|c| matches!(c, '&' | ';' | '!' | '?')) {
            if rest[end..].is_empty() {
                return Err(self.cut("a tag"));
            }
            return Err(self.error("a tag without a proper name"));
        }
        self.skip(end);
        Ok(name)
    }

    /// An element, its tag at the reader.
    fn element(&mut self, depth: usize) -> Result<Element, XmlError> {
        if depth >= MAX_DEPTH {
            return Err(self.error("elements stand too deep in each other"));
        }
        self.count()?;
        let line = self.line;
        self.skip(1);
        let name = self.name()?.to_string();
        if name.ends_with(":include") || name == "include" {
            return Err(self.error("the file includes another, which Candela doesn't read"));
        }
        let mut el = Element { name, attrs: Vec::new(), children: Vec::new(), line };
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.is_empty() {
                return Err(self.cut("a tag"));
            }
            if rest.starts_with("/>") {
                self.skip(2);
                return Ok(el);
            }
            if rest.starts_with('>') {
                self.skip(1);
                break;
            }
            if el.attrs.len() >= MAX_ATTRS {
                return Err(self.error(&format!("a tag with more than {MAX_ATTRS} attributes")));
            }
            let attr = self.name()?.to_string();
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(if self.rest().is_empty() { self.cut("a tag") } else { self.error("an attribute without a value") });
            }
            self.skip(1);
            self.skip_space();
            let quote = match self.rest().chars().next() {
                Some(q @ ('"' | '\'')) => q,
                None => return Err(self.cut("a tag")),
                Some(_) => return Err(self.error("an attribute value without quotes")),
            };
            self.skip(1);
            let line = self.line;
            let raw = self.until(if quote == '"' { "\"" } else { "'" }).ok_or_else(|| self.cut("an attribute value"))?;
            if raw.contains('<') {
                return Err(XmlError { text: "a `<` in an attribute value".into(), line });
            }
            let value = unescape(raw).map_err(|text| XmlError { text, line })?;
            if el.attrs.iter().any(|(n, _)| *n == attr) {
                return Err(XmlError { text: format!("the attribute `{}` twice in one tag", quoted(&attr)), line });
            }
            el.attrs.push((attr, value));
        }
        // What the element holds, up to its end tag.
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Err(self.cut(&format!("the element `{}` (it starts on line {})", quoted(&el.name), el.line)));
            }
            if rest.starts_with("</") {
                self.skip(2);
                let end = self.name()?;
                if end != el.name {
                    return Err(self.error(&format!("`{}` (from line {}) is closed as `{}`", quoted(&el.name), el.line, quoted(end))));
                }
                self.skip_space();
                if !self.rest().starts_with('>') {
                    return Err(if self.rest().is_empty() { self.cut("a tag") } else { self.error("an end tag with more in it") });
                }
                self.skip(1);
                return Ok(el);
            }
            if rest.starts_with("<!--") {
                self.comment()?;
            } else if rest.starts_with("<![CDATA[") {
                self.skip(9);
                let text = self.until("]]>").ok_or_else(|| self.cut("a CDATA section"))?;
                self.count()?;
                el.children.push(Node::Text(text.to_string()));
            } else if rest.starts_with("<!") {
                return Err(self.error("a declaration inside the document, which Candela doesn't read"));
            } else if rest.starts_with("<?") {
                return Err(self.error("the file has a processing instruction, which Candela doesn't read"));
            } else if rest.starts_with('<') {
                let child = self.element(depth + 1)?;
                el.children.push(Node::Element(child));
            } else {
                let line = self.line;
                let end = rest.find('<').unwrap_or(rest.len());
                let raw = &rest[..end];
                self.skip(end);
                let text = unescape(raw).map_err(|text| XmlError { text, line })?;
                self.count()?;
                el.children.push(Node::Text(text));
            }
        }
    }
}

/// Text with XML's five entities and numbered characters read; any other entity is
/// refused.
fn unescape(raw: &str) -> Result<String, String> {
    if !raw.contains('&') {
        return Ok(raw.to_string());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(end) = after.find(';').filter(|&e| e <= 12) else {
            return Err("an `&` that starts no entity".into());
        };
        let name = &after[..end];
        let c = match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = name.strip_prefix('#') {
                    dec.parse::<u32>().ok()
                } else {
                    return Err(format!("the entity `&{name};`, which Candela doesn't read"));
                };
                number.and_then(char::from_u32).filter(|&c| c != '\0').ok_or_else(|| format!("`&{name};` is no character"))?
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

    #[test]
    fn elements_attributes_and_text_are_read() {
        let doc = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- made by hand -->\n<Root a=\"1\" b='two &amp; &#x33;'>\n  <Leaf key=\"x\"/>\n  <Text>  some &lt;words&gt; <![CDATA[<raw>]]></Text>\n</Root>\n";
        let root = parse(doc).unwrap();
        assert_eq!(root.name, "Root");
        assert_eq!((root.attr("a"), root.attr("b"), root.attr("c")), (Some("1"), Some("two & 3"), None));
        let child = |name: &str| root.elements().find(|e| e.name == name).unwrap();
        assert_eq!(child("Leaf").attr("key"), Some("x"));
        assert_eq!(child("Leaf").line, 4);
        assert_eq!(child("Text").text(), "some <words> <raw>");
        assert_eq!(root.elements().count(), 2);
    }

    #[test]
    fn what_xml_can_do_besides_is_refused() {
        let refused = [
            ("<!DOCTYPE r [<!ENTITY e \"x\">]><r>&e;</r>", "document type"),
            ("<r>&e;</r>", "entity `&e;`"),
            ("<r a=\"&nbsp;\"/>", "entity `&nbsp;`"),
            ("<?xml version=\"1.0\"?><?php x?><r/>", "processing instruction"),
            ("<r><?go?></r>", "processing instruction"),
            ("<r><xi:include href=\"other.xml\"/></r>", "includes"),
            ("<r><!ENTITY e \"x\"></r>", "declaration"),
            ("<r>&#0;</r>", "no character"),
            ("<r>a & b</r>", "starts no entity"),
        ];
        for (doc, why) in refused {
            let e = parse(doc).unwrap_err();
            assert!(e.text.contains(why), "{doc}: {e}");
        }
    }

    #[test]
    fn a_file_cut_off_says_where() {
        let doc = "<r>\n<a x=\"1\">\n<b y=\"2\"/>\n<c z=\"";
        let e = parse(doc).unwrap_err();
        assert_eq!(e.line, 4, "{e}");
        assert!(e.text.contains("ends in the middle"), "{e}");
        for cut in ["<r>\n<a>", "<r", "<r a", "<r a=", "<r a=\"1\"", "<r><!-- x", "<r></r", "<r><![CDATA[x", "", "  "] {
            let e = parse(cut).unwrap_err();
            assert!(e.text.contains("ends in the middle") || e.text.contains("no element"), "{cut:?}: {e}");
        }
        let e = parse("<r>\n<a>\n</b>\n</r>").unwrap_err();
        assert_eq!((e.line, e.text.as_str()), (3, "`a` (from line 2) is closed as `b`"));
    }

    #[test]
    fn broken_forms_are_errors_not_panics() {
        for doc in ["text<r/>", "<r/><s/>", "<r/>x", "<r a=1/>", "<r a/>", "<r a=\"<\"/>", "<r a=\"1\" a=\"2\"/>", "<1/>", "< r/>", "<r></r x>"] {
            assert!(parse(doc).is_err(), "{doc}");
        }
        // Deep, but no deeper than allowed.
        let deep = format!("{}{}", "<a>".repeat(MAX_DEPTH + 1), "</a>".repeat(MAX_DEPTH + 1));
        assert!(parse(&deep).unwrap_err().text.contains("too deep"));
        let fine = format!("{}{}", "<a>".repeat(MAX_DEPTH), "</a>".repeat(MAX_DEPTH));
        assert!(parse(&fine).is_ok());
    }
}
