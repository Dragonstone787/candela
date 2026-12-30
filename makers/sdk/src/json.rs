//! Just enough JSON to tell Candela something.

/// An object or a list while it is written.
#[derive(Clone, Debug)]
pub(crate) struct Json {
    out: String,
    end: char,
}

impl Json {
    pub fn object() -> Self {
        Self { out: "{".into(), end: '}' }
    }

    pub fn list() -> Self {
        Self { out: "[".into(), end: ']' }
    }

    fn next(&mut self) {
        if self.out.len() > 1 {
            self.out.push(',');
        }
    }

    /// `value` is JSON already.
    pub fn raw(&mut self, key: &str, value: &str) -> &mut Self {
        self.next();
        self.out.push_str(&quoted(key));
        self.out.push(':');
        self.out.push_str(value);
        self
    }

    pub fn text(&mut self, key: &str, value: &str) -> &mut Self {
        self.raw(key, &quoted(value))
    }

    pub fn number(&mut self, key: &str, value: f64) -> &mut Self {
        self.raw(key, &number(value))
    }

    /// Adds `value`, JSON already, to a list.
    pub fn item(&mut self, value: &str) -> &mut Self {
        self.next();
        self.out.push_str(value);
        self
    }

    pub fn len(&self) -> usize {
        self.out.len()
    }

    pub fn end(mut self) -> String {
        self.out.push(self.end);
        self.out
    }
}

pub(crate) fn list(items: impl IntoIterator<Item = String>) -> String {
    let mut l = Json::list();
    items.into_iter().for_each(|i| {
        l.item(&i);
    });
    l.end()
}

/// (JSON has no infinite numbers.)
pub(crate) fn number(value: f64) -> String {
    if value.is_finite() { format!("{value}") } else { "null".into() }
}

pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            // Candela shows no control characters.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
