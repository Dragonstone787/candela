//! The language of the service's own sentences: the alerts' messages (`alerts/words.rs`)
//! and what quick control did (`quick/words.rs`). They are on the user's screen as the
//! website is, so they speak its five languages. Log lines and the API's errors are
//! English. The tray app shares this file for its own words (`app/candela-app`).

/// A language the website has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
    Fr,
    Es,
    Pt,
}

/// A text in the five languages, in [`Lang`]'s order.
pub type Text = [&'static str; 5];

impl Lang {
    #[cfg(test)]
    pub const ALL: [Lang; 5] = [Lang::En, Lang::De, Lang::Fr, Lang::Es, Lang::Pt];

    /// The language of a tag (`de`, `pt-BR`), English for one Candela has no words in.
    pub fn of(tag: &str) -> Lang {
        match tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase().as_str() {
            "de" => Lang::De,
            "fr" => Lang::Fr,
            "es" => Lang::Es,
            "pt" => Lang::Pt,
            _ => Lang::En,
        }
    }

    /// Its tag, as the website names it.
    pub fn tag(self) -> &'static str {
        ["en", "de", "fr", "es", "pt-BR"][self as usize]
    }

    pub fn of_text(self, text: &Text) -> &'static str {
        text[self as usize]
    }

    /// `text` with its `{placeholders}` filled in.
    pub fn say(self, text: &Text, values: &[(&str, &str)]) -> String {
        fill(self.of_text(text), values)
    }

    /// A number with `digits` decimals: "96.2", "96,2".
    pub fn number(self, v: f64, digits: usize) -> String {
        self.marked(format!("{v:.digits$}"))
    }

    /// A number written with a point, with the language's own decimal mark.
    pub fn marked(self, number: String) -> String {
        if self == Lang::En { number } else { number.replace('.', ",") }
    }

    /// A value with its unit: "96.2 °C", "45 %"; whole without a decimal. The other
    /// languages keep the two on one line, as [`crate::quick::words`] does.
    pub fn value(self, v: f64, unit: &str) -> String {
        let n = self.number(v, usize::from((v - v.round()).abs() >= 0.05));
        match (unit, self) {
            ("", _) => n,
            (_, Lang::En) => format!("{n} {unit}"),
            _ => format!("{n}\u{a0}{unit}"),
        }
    }
}

/// What is filled in isn't looked at again: a name may have braces of its own.
fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let found = after.split_once('}').and_then(|(key, tail)| Some((values.iter().find(|v| v.0 == key)?.1, tail)));
        match found {
            Some((value, tail)) => {
                out.push_str(value);
                rest = tail;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out + rest
}

/// The language Windows shows itself in.
#[cfg(windows)]
pub fn system() -> Lang {
    // SAFETY: takes and changes nothing.
    let number = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    // The language without its country (`PRIMARYLANGID`).
    match number & 0x3FF {
        0x07 => Lang::De,
        0x0C => Lang::Fr,
        0x0A => Lang::Es,
        0x16 => Lang::Pt,
        _ => Lang::En,
    }
}

#[cfg(not(windows))]
pub fn system() -> Lang {
    Lang::En
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_languages_tag_gives_its_words() {
        let langs = ["de", "de-AT", "fr", "es-419", "pt-BR", "it", ""].map(Lang::of);
        assert_eq!(langs, [Lang::De, Lang::De, Lang::Fr, Lang::Es, Lang::Pt, Lang::En, Lang::En]);
        for lang in Lang::ALL {
            assert_eq!(Lang::of(lang.tag()), lang);
        }
    }

    #[test]
    fn numbers_are_written_as_the_language_does() {
        assert_eq!(Lang::En.value(96.24, "°C"), "96.2 °C");
        assert_eq!(Lang::De.value(96.24, "°C"), "96,2\u{a0}°C");
        assert_eq!(Lang::Fr.value(45.0, "%"), "45\u{a0}%");
        assert_eq!((Lang::Es.value(1849.98, "rpm"), Lang::Pt.value(0.5, "")), ("1850\u{a0}rpm".into(), "0,5".into()));
    }

    #[test]
    fn what_is_filled_in_stays_as_it_is() {
        let text: Text = ["{a} and {b}{", "{b}, {a}", "", "", ""];
        assert_eq!(Lang::En.say(&text, &[("a", "{b}"), ("b", "x")]), "{b} and x{");
        assert_eq!(Lang::De.say(&text, &[("a", "1")]), "{b}, 1");
    }
}
