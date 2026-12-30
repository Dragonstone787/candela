//! Small helpers for reading values out of JSON documents.

use serde_json::Value;

/// Longest text [`text`] returns, in characters.
const MAX_TEXT: usize = 120;

/// Checks a JSON Pointer ([RFC 6901](https://www.rfc-editor.org/rfc/rfc6901)):
/// empty (the whole document), or `/`-separated tokens in which `~` only appears
/// in the escapes `~0` (`~`) and `~1` (`/`).
pub(crate) fn check_pointer(p: &str) -> Result<(), String> {
    if p.is_empty() {
        return Ok(());
    }
    if !p.starts_with('/') {
        return Err(format!(
            "`{p}` is not a JSON Pointer: it must start with `/`, for example `/player/state/health`"
        ));
    }
    let mut chars = p.chars();
    while let Some(c) = chars.next() {
        if c == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return Err(format!(
                "`{p}` is not a valid JSON Pointer: `~` must be followed by 0 or 1 (`~0` stands for `~`, `~1` for `/`)"
            ));
        }
    }
    Ok(())
}

/// The first token of a pointer, unescaped: `/state/speed` gives `state`.
pub(crate) fn first_token(p: &str) -> Option<String> {
    let rest = p.strip_prefix('/')?;
    let token = rest.split('/').next().unwrap_or_default();
    Some(token.replace("~1", "/").replace("~0", "~"))
}

/// Reads a number: JSON numbers, booleans as 0 or 1, and strings that hold a
/// number (some games publish numbers as text). Never returns NaN or infinity.
pub(crate) fn number(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64()?,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// Whether a value counts as "on": `true`, a non-zero number, or a non-empty
/// string, array or object. Missing values and `null` are off.
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// A short display text: strings as they are (trimmed), numbers without a
/// trailing `.0`, booleans as `true`/`false`. Empty strings, arrays, objects and
/// `null` give `None`. Long texts are cut to 120 characters.
pub(crate) fn text(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
            _ => n.to_string(),
        },
        Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    if s.is_empty() {
        return None;
    }
    Some(truncate(&s, MAX_TEXT))
}

/// JSON equality in which numbers compare by value, so `1` equals `1.0`.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// [`same`] for optional values (`None` only equals `None`).
pub(crate) fn same_opt(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Cuts `s` to at most `max` characters, marking the cut with `…`.
pub(crate) fn truncate(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        None => s.to_string(),
        Some((i, _)) => format!("{}…", &s[..i]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pointers_are_checked() {
        for ok in ["", "/", "/a", "/a/b", "/a~1b", "/m~0n", "/0/x", "/throttle 1, %"] {
            assert!(check_pointer(ok).is_ok(), "{ok}");
        }
        assert!(check_pointer("a/b").unwrap_err().contains("must start with `/`"));
        assert!(check_pointer("/a~2").unwrap_err().contains("`~` must be followed"));
        assert!(check_pointer("/a~").is_err());
    }

    #[test]
    fn first_tokens_are_unescaped() {
        assert_eq!(first_token("/state/speed").as_deref(), Some("state"));
        assert_eq!(first_token("/a~1b/c").as_deref(), Some("a/b"));
        assert_eq!(first_token("/x").as_deref(), Some("x"));
        assert_eq!(first_token("").as_deref(), None);
    }

    #[test]
    fn numbers_are_read_from_numbers_booleans_and_numeric_strings() {
        assert_eq!(number(&json!(3)), Some(3.0));
        assert_eq!(number(&json!(-2.5)), Some(-2.5));
        assert_eq!(number(&json!(true)), Some(1.0));
        assert_eq!(number(&json!(false)), Some(0.0));
        assert_eq!(number(&json!(" 42.5 ")), Some(42.5));
        assert_eq!(number(&json!("planted")), None);
        assert_eq!(number(&json!("NaN")), None);
        assert_eq!(number(&json!("inf")), None);
        assert_eq!(number(&json!(null)), None);
        assert_eq!(number(&json!([1])), None);
        assert_eq!(number(&json!({"a": 1})), None);
    }

    #[test]
    fn truthiness() {
        assert!(truthy(Some(&json!(true))));
        assert!(truthy(Some(&json!(1))));
        assert!(truthy(Some(&json!(-0.5))));
        assert!(truthy(Some(&json!("live"))));
        assert!(truthy(Some(&json!("0"))), "a non-empty string is truthy");
        assert!(truthy(Some(&json!([0]))));
        assert!(truthy(Some(&json!({"a": 0}))));
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!(null))));
        assert!(!truthy(Some(&json!(false))));
        assert!(!truthy(Some(&json!(0))));
        assert!(!truthy(Some(&json!(0.0))));
        assert!(!truthy(Some(&json!(""))));
        assert!(!truthy(Some(&json!([]))));
        assert!(!truthy(Some(&json!({}))));
    }

    #[test]
    fn display_texts() {
        assert_eq!(text(&json!(" de_dust2 ")).as_deref(), Some("de_dust2"));
        assert_eq!(text(&json!(3.0)).as_deref(), Some("3"));
        assert_eq!(text(&json!(2.5)).as_deref(), Some("2.5"));
        assert_eq!(text(&json!(-7)).as_deref(), Some("-7"));
        assert_eq!(text(&json!(true)).as_deref(), Some("true"));
        assert_eq!(text(&json!("")), None);
        assert_eq!(text(&json!(null)), None);
        assert_eq!(text(&json!({"a": 1})), None);
        let long = "x".repeat(500);
        let t = text(&json!(long)).unwrap();
        assert_eq!(t.chars().count(), MAX_TEXT + 1);
        assert!(t.ends_with('…'));
    }

    #[test]
    fn sameness_compares_numbers_by_value() {
        assert!(same(&json!(1), &json!(1.0)));
        assert!(same(&json!({"a": [1, 2.0]}), &json!({"a": [1.0, 2]})));
        assert!(!same(&json!(1), &json!("1")));
        assert!(!same(&json!([1]), &json!([1, 2])));
        assert!(!same(&json!({"a": 1}), &json!({"b": 1})));
        assert!(same_opt(None, None));
        assert!(!same_opt(Some(&json!(1)), None));
    }

    #[test]
    fn truncation_respects_characters() {
        assert_eq!(truncate("héllo", 10), "héllo");
        assert_eq!(truncate("héllo", 2), "hé…");
        assert_eq!(truncate("", 0), "");
    }
}
