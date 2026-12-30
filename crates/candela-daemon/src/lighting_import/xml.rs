//! A small XML reader for the files of iCUE, Armoury Crate and Synapse
//! (description 4.5 to 4.7): elements with their attributes, children and
//! text, nothing more. A document type or an entity declaration is refused
//! (5.7: none of these files needs one, and entity expansion is a known
//! attack); only the five standard entities and numeric character references
//! are understood. Processing instructions and comments are skipped.

/// One element.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    /// The text directly inside, trimmed.
    pub text: String,
}

/// Deepest nesting read: the files seen nest about 30 deep (iCUE's).
const MAX_DEPTH: usize = 256;
/// Most elements in one document (a crafted file can't make a huge tree).
const MAX_NODES: usize = 2_000_000;

impl Node {
    /// The value of attribute `name`.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// The first child called `name`.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// Every child called `name`.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// The text of the child at the end of `path` (child names).
    pub fn text_at(&self, path: &[&str]) -> Option<&str> {
        let mut n = self;
        for p in path {
            n = n.child(p)?;
        }
        Some(n.text.as_str())
    }

    /// The element at the end of `path`.
    pub fn at(&self, path: &[&str]) -> Option<&Node> {
        let mut n = self;
        for p in path {
            n = n.child(p)?;
        }
        Some(n)
    }

    /// Every element of the tree, this one first, depth first.
    pub fn walk<'a>(&'a self, out: &mut Vec<&'a Node>) {
        let mut stack = vec![self];
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(n.children.iter().rev());
        }
    }
}

/// The root element of `bytes` (UTF-8 or UTF-16 with its mark).
pub(super) fn parse(bytes: &[u8]) -> Result<Node, String> {
    let text = candela_gpu::import::text(bytes).ok_or("the file isn’t UTF-8 or UTF-16 text")?;
    parse_str(&text)
}

pub(super) fn parse_str(text: &str) -> Result<Node, String> {
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut rest = text;
    let mut count = 0usize;
    loop {
        let Some(open) = rest.find('<') else {
            if !rest.trim().is_empty() && stack.is_empty() {
                return Err("text outside the root element".into());
            }
            break;
        };
        if let Some(top) = stack.last_mut() {
            let t = unescape(&rest[..open])?;
            let t = t.trim();
            if !t.is_empty() {
                if !top.text.is_empty() {
                    top.text.push(' ');
                }
                top.text.push_str(t);
            }
        } else if !rest[..open].trim().is_empty() {
            return Err("text outside the root element".into());
        }
        rest = &rest[open + 1..];
        if let Some(after) = rest.strip_prefix("!--") {
            let end = after.find("-->").ok_or("a comment isn’t closed")?;
            rest = &after[end + 3..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("![CDATA[") {
            let end = after.find("]]>").ok_or("a CDATA section isn’t closed")?;
            if let Some(top) = stack.last_mut() {
                top.text.push_str(after[..end].trim());
            }
            rest = &after[end + 3..];
            continue;
        }
        if rest.starts_with('!') {
            // <!DOCTYPE …>, <!ENTITY …>: refused (5.7).
            return Err("the file declares a document type or entities, which these files never do".into());
        }
        if let Some(after) = rest.strip_prefix('?') {
            let end = after.find("?>").ok_or("a declaration isn’t closed")?;
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('/') {
            let end = after.find('>').ok_or("a tag isn’t closed")?;
            let name = after[..end].trim();
            let node = stack.pop().ok_or("a closing tag without its element")?;
            if node.name != name {
                return Err(format!("<{}> is closed by </{name}>", node.name));
            }
            rest = &after[end + 1..];
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None if root.is_none() => root = Some(node),
                None => return Err("more than one root element".into()),
            }
            continue;
        }
        let name_end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/').ok_or("a tag isn’t closed")?;
        let name = rest[..name_end].to_string();
        if name.is_empty() || name.contains(['<', '"', '\'', '=']) {
            return Err("a tag isn’t well formed".into());
        }
        rest = &rest[name_end..];
        let mut node = Node { name, ..Node::default() };
        let empty;
        loop {
            rest = rest.trim_start();
            if let Some(r) = rest.strip_prefix("/>") {
                rest = r;
                empty = true;
                break;
            }
            if let Some(r) = rest.strip_prefix('>') {
                rest = r;
                empty = false;
                break;
            }
            let eq = rest.find('=').ok_or("an attribute has no value")?;
            let key = rest[..eq].trim();
            if key.is_empty() || key.contains(['<', '>', '"', '\'', '/']) {
                return Err("a tag isn’t well formed".into());
            }
            let after = rest[eq + 1..].trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'').ok_or("an attribute’s value isn’t quoted")?;
            let body = &after[1..];
            let end = body.find(quote).ok_or("an attribute’s value isn’t closed")?;
            node.attrs.push((key.to_string(), unescape(&body[..end])?));
            rest = &body[end + 1..];
        }
        count += 1;
        if count > MAX_NODES {
            return Err("too many elements".into());
        }
        if empty {
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None if root.is_none() => root = Some(node),
                None => return Err("more than one root element".into()),
            }
        } else {
            if stack.len() >= MAX_DEPTH {
                return Err("elements nest too deep".into());
            }
            if root.is_some() && stack.is_empty() {
                return Err("more than one root element".into());
            }
            stack.push(node);
        }
    }
    if let Some(open) = stack.last() {
        return Err(format!("<{}> isn’t closed (the file may be cut short)", open.name));
    }
    root.ok_or_else(|| "no XML element in it".to_string())
}

/// Text with the five standard entities and character references replaced.
fn unescape(v: &str) -> Result<String, String> {
    if !v.contains('&') {
        return Ok(v.to_string());
    }
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let end = after.find(';').filter(|e| *e <= 10).ok_or("a lone “&” in the text")?;
        let name = &after[..end];
        let c = match name {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(h) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = name.strip_prefix('#') {
                    d.parse::<u32>().ok()
                } else {
                    return Err(format!("the entity “&{name};” isn’t one XML defines"));
                };
                code.and_then(char::from_u32).ok_or("a character reference that isn’t a character")?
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
    fn reads_elements_attributes_and_text() {
        let n = parse(b"\xEF\xBB\xBF<?xml version=\"1.0\"?>\n<!-- c --><a k=\"v &amp; w\"><b>1 &lt; 2</b><c/><b x='y'>&#65;&#x42;</b></a>").unwrap();
        assert_eq!(n.name, "a");
        assert_eq!(n.attr("k"), Some("v & w"));
        assert_eq!(n.child("b").unwrap().text, "1 < 2");
        assert_eq!(n.all("b").count(), 2);
        assert_eq!(n.all("b").nth(1).unwrap().text, "AB");
        assert!(n.child("c").unwrap().children.is_empty());
    }

    #[test]
    fn reads_utf16_with_its_mark() {
        let mut b = vec![0xFF, 0xFE];
        for u in "<r><n>é</n></r>".encode_utf16() {
            b.extend(u.to_le_bytes());
        }
        assert_eq!(parse(&b).unwrap().text_at(&["n"]), Some("é"));
    }

    #[test]
    fn refuses_document_types_entities_and_broken_files() {
        let bomb = "<?xml version=\"1.0\"?><!DOCTYPE l [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]><l>&b;</l>";
        assert!(parse_str(bomb).unwrap_err().contains("document type"));
        assert!(parse_str("<a>&b;</a>").unwrap_err().contains("isn’t one XML defines"));
        assert!(parse_str("<a><b></a>").is_err());
        assert!(parse_str("<a><b>").unwrap_err().contains("cut short"));
        assert!(parse_str("<a/><b/>").is_err());
        assert!(parse_str("").is_err());
        let deep = "<a>".repeat(MAX_DEPTH + 1);
        assert!(parse_str(&deep).unwrap_err().contains("deep"));
    }
}
