//! The service's text check of a theme's custom CSS (docs/design/ui-plan.md,
//! 6.11): early feedback, before a theme is kept, that its CSS would not be
//! applied as it is.
//!
//! [`loads_remote_files`] is a port of T3 Code's `themeCssLoadsRemoteFiles`, with
//! the `withoutStrings` and `fetchesOutsideStrings` it is built on
//! (`packages/shared/src/themeCss.ts` at 8d1497d4, MIT, © 2026 T3 Tools Inc.; see
//! THIRD-PARTY-NOTICES.md); T3 Code's server runs the same check. CSS escapes can
//! dodge a text check: the page's check after the browser parsed the CSS
//! (`web/js/theme/css.js`) is the guard, and the content security policy the
//! second wall.
//!
//! [`stray_brace`] is Candela's: the page puts the CSS inside `@layer theme { … }`,
//! and a `}` that closes no block would close that layer early. The page then
//! applies none of it; the service says so first.
//!
//! The cases both sides must agree on are in `web/test/fixtures/theme-css/
//! cases.json`, read by these tests and by the page's.

/// CSS whitespace (`\s` would also take U+00A0, which makes an address relative).
fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

fn starts_with_ci(s: &[u8], word: &[u8]) -> bool {
    s.len() >= word.len() && s[..word.len()].eq_ignore_ascii_case(word)
}

/// How many bytes the character starting at `s[0]` takes.
fn char_len(s: &[u8]) -> usize {
    match s.first() {
        Some(b) if *b >= 0xf0 => 4,
        Some(b) if *b >= 0xe0 => 3,
        Some(b) if *b >= 0xc0 => 2,
        _ => 1,
    }
}

/// The length of the escape `s` starts with (`\` and what it escapes), or None for a
/// `\` at the very end: up to six hex digits and one line break after them, a
/// line break, or any one other character.
fn escape_len(s: &[u8]) -> Option<usize> {
    let after = s.get(1..).filter(|r| !r.is_empty())?;
    let hex = after.iter().take(6).take_while(|b| b.is_ascii_hexdigit()).count();
    if hex > 0 {
        let mut n = 1 + hex;
        if s[n..].starts_with(b"\r\n") {
            n += 2;
        } else if matches!(s.get(n), Some(b'\n' | b'\r' | b'\x0c')) {
            n += 1;
        }
        return Some(n);
    }
    if after.starts_with(b"\r\n") {
        return Some(3);
    }
    Some(1 + char_len(after))
}

/// Strings that don't end on their line, by their quote: once one failed, a later
/// one of the same quote that starts before it gave up fails the same way (it
/// started inside the first, after an escaped quote, so the two read alike from
/// there). Keeps a text of many lone quotes linear.
#[derive(Default)]
struct Strings {
    failed_until: [usize; 2],
}

impl Strings {
    /// The length of the string at `s[at..]` (which starts with its quote), or,
    /// when it doesn't end on its line, `Err` with where it stops: its line break
    /// (escaped ones continue it) or the end of the text.
    fn scan(&mut self, s: &[u8], at: usize) -> Result<usize, usize> {
        let q = s[at];
        let slot = usize::from(q == b'\'');
        if at < self.failed_until[slot] {
            return Err(self.failed_until[slot]);
        }
        let mut i = at + 1;
        let end = loop {
            match s.get(i) {
                None => break i,
                Some(b) if *b == q => return Ok(i + 1 - at),
                Some(b'\\') => match escape_len(&s[i..]) {
                    Some(n) => i += n,
                    None => break i + 1,
                },
                Some(b'\n' | b'\r' | b'\x0c') => break i,
                Some(_) => i += 1,
            }
        };
        self.failed_until[slot] = end;
        Err(end)
    }

    /// The length of the string at `s[at..]`, or None when it doesn't end on its line.
    fn len(&mut self, s: &[u8], at: usize) -> Option<usize> {
        self.scan(s, at).ok()
    }
}

/// Comments that don't end: once one found no `*/`, none after it will.
#[derive(Default)]
struct Comments {
    none_after: Option<usize>,
}

impl Comments {
    /// The length of the comment at `s[at..]` (which starts with `/*`), or None
    /// when it doesn't end.
    fn len(&mut self, s: &[u8], at: usize) -> Option<usize> {
        if self.none_after.is_some_and(|p| at >= p) {
            return None;
        }
        match s[at + 2..].windows(2).position(|w| w == b"*/") {
            Some(p) => Some(p + 4),
            None => {
                self.none_after = Some(at);
                None
            }
        }
    }
}

/// Whether an address (what follows `url(`) stays here: `data:` or `#id`, maybe
/// quoted, after CSS whitespace only.
fn local(address: &[u8]) -> bool {
    let rest = &address[address.iter().take_while(|b| is_ws(**b)).count()..];
    let rest = rest.strip_prefix(b"\"").or_else(|| rest.strip_prefix(b"'")).unwrap_or(rest);
    starts_with_ci(rest, b"data:") || rest.first() == Some(&b'#')
}

/// The CSS with its strings and comments removed, keeping `url(` where a url()
/// can load a file (judged by its address, quoted or not).
///
/// Tokens are read left to right, as CSS does: a `url(` or `/*` inside a string
/// loads nothing, and a quote in an unquoted url() or after a backslash is not a
/// string.
fn without_strings(code: &str) -> Vec<u8> {
    let s = code.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let (mut strings, mut comments) = (Strings::default(), Comments::default());
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with(b"/*") {
            if let Some(n) = comments.len(s, i) {
                i += n;
                continue;
            }
        } else if starts_with_ci(rest, b"url(") {
            let after = 4 + rest[4..].iter().take_while(|b| is_ws(**b)).count();
            if matches!(rest.get(after), Some(b'"' | b'\'')) {
                // A quoted url(): judged by its address.
                if let Some(n) = strings.len(s, i + after) {
                    if !local(&rest[after..after + n]) {
                        out.extend_from_slice(b"url(");
                    }
                    i += after + n;
                    continue;
                }
            } else {
                // Unquoted: everything up to its `)`.
                let n = 4 + rest[4..].iter().take_while(|b| **b != b')').count();
                if !local(&rest[4..n]) {
                    out.extend_from_slice(b"url(");
                }
                i += n;
                continue;
            }
        } else if matches!(rest[0], b'"' | b'\'') {
            if let Some(n) = strings.len(s, i) {
                i += n;
                continue;
            }
        } else if rest[0] == b'\\'
            && let Some(n) = escape_len(rest)
        {
            out.extend_from_slice(&rest[..n]);
            i += n;
            continue;
        }
        // No token starts here.
        out.push(rest[0]);
        i += 1;
    }
    out
}

/// `image-set(`, `src(` (not ending another word) or a `url(` that isn't local.
fn fetches_outside_strings(code: &[u8]) -> bool {
    (0..code.len()).any(|i| {
        let rest = &code[i..];
        starts_with_ci(rest, b"image-set(")
            || (starts_with_ci(rest, b"src(") && (i == 0 || !(code[i - 1].is_ascii_alphanumeric() || code[i - 1] == b'_')))
            || (starts_with_ci(rest, b"url(") && !local(&rest[4..]))
    })
}

/// Whether the CSS can load a file from elsewhere: `@import`, `image-set()`,
/// `src()`, or a `url()` that isn't `data:` or `#id`. Text in strings and comments
/// doesn't count.
pub fn loads_remote_files(css: &str) -> bool {
    let code = without_strings(css);
    code.windows(7).any(|w| w.eq_ignore_ascii_case(b"@import")) || fetches_outside_strings(&code)
}

/// Where (a byte offset) a `}` closes a block that was never opened. Comments,
/// strings, escapes and unquoted url() addresses don't count, and brackets pair
/// as the CSS parser pairs them: a closing one that doesn't match the last one
/// opened is kept as it is, so a `}` inside `( … )` closes nothing.
pub fn stray_brace(css: &str) -> Option<usize> {
    let s = css.as_bytes();
    let (mut strings, mut comments) = (Strings::default(), Comments::default());
    let mut open: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        match rest[0] {
            // A comment runs to its end, or to the end of the text.
            b'/' if rest.get(1) == Some(&b'*') => {
                i += comments.len(s, i).unwrap_or(rest.len());
                continue;
            }
            // A string ends at its quote, or before a line break it doesn't escape.
            b'"' | b'\'' => {
                i = strings.scan(s, i).map_or_else(|end| end, |n| i + n);
                continue;
            }
            b'\\' => {
                i += escape_len(rest).unwrap_or(1);
                continue;
            }
            b'(' => open.push(b')'),
            b'[' => open.push(b']'),
            b'{' => open.push(b'}'),
            b')' | b']' | b'}' => {
                if open.last() == Some(&rest[0]) {
                    open.pop();
                } else if rest[0] == b'}' && open.is_empty() {
                    return Some(i);
                }
            }
            // `url(` as a name of its own, not the end of a longer one.
            b'u' | b'U' if starts_with_ci(rest, b"url(") && (i == 0 || !(s[i - 1].is_ascii_alphanumeric() || matches!(s[i - 1], b'_' | b'-') || s[i - 1] >= 0x80)) => {
                let after = 4 + rest[4..].iter().take_while(|b| is_ws(**b)).count();
                if !matches!(rest.get(after), Some(b'"' | b'\'')) {
                    // An unquoted address: one token up to its `)`, escapes included.
                    let mut j = 4;
                    while j < rest.len() && rest[j] != b')' {
                        j += if rest[j] == b'\\' { escape_len(&rest[j..]).unwrap_or(1) } else { 1 };
                    }
                    i += (j + 1).min(rest.len());
                    continue;
                }
                open.push(b')');
                i += 4;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The cases the page's tests read too (`web/test/theme-css.test.js` and the
    /// browser's `appearance-css.test.js`).
    fn cases() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/theme-css/cases.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn list(v: &Value, key: &str) -> Vec<(String, Value)> {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c[0].as_str().unwrap().to_string(), c[1].clone()))
            .collect()
    }

    #[test]
    fn css_that_loads_files_is_found_as_the_page_finds_it() {
        let cases = list(&cases(), "sheets");
        assert!(cases.len() >= 10);
        for (css, loads) in cases {
            assert_eq!(loads_remote_files(&css), loads.as_bool().unwrap(), "{css:?}");
        }
    }

    #[test]
    fn a_brace_that_closes_nothing_is_found_where_the_browser_would_leave_the_layer() {
        let cases = list(&cases(), "braces");
        assert!(cases.len() >= 8);
        for (css, at) in cases {
            assert_eq!(stray_brace(&css), at.as_u64().map(|n| n as usize), "{css:?}");
        }
    }

    #[test]
    fn long_texts_of_lone_quotes_and_comments_are_read_in_one_pass() {
        // A text check on 100,000 characters stays quick whatever they are.
        for unit in ["\"", "'", "/*", "url(\"", "\\", "\"\\\"", "url(", "{", "("] {
            let css = unit.repeat(100_000 / unit.len());
            let started = std::time::Instant::now();
            let _ = loads_remote_files(&css);
            let _ = stray_brace(&css);
            assert!(started.elapsed() < std::time::Duration::from_secs(1), "{unit:?} took {:?}", started.elapsed());
        }
    }

    #[test]
    fn text_after_any_character_is_read_whole() {
        // Escapes of every kind of character, and characters of every length.
        for css in ["\\é", "\\😀url(https://x)", "é\\", "\"é\\😀\"", "url(é)", "/*é*/url(\"😀\")"] {
            let _ = loads_remote_files(css);
            let _ = stray_brace(css);
        }
        assert!(loads_remote_files("\\😀url(https://x)"));
        assert!(!loads_remote_files("/*é*/url(\"#😀\")"));
    }
}
