//! Steps that shape each document before the rules read it, for games whose
//! data doesn't come the way the rules need it:
//! - `decode`: values that hold JSON written as text become that JSON (Rocket
//!   League sends `{"Event": "UpdateState", "Data": "{\"Game\": ...}"}`);
//! - `select`: the first (or last) element of an array that a condition picks is
//!   put at the top of the document under a name of its own (you, among all
//!   players: `/me`);
//! - `divide`: one number divided by another, under a name of its own (health out
//!   of the most health: `/health`, from 0 to 1).
//!
//! They run in this order, so `select` sees decoded values and `divide` can read
//! selected ones. Without any of them a document isn't copied.

use crate::def::{check_keys, check_name, opt_bool, opt_str};
use crate::json::{self, check_pointer};
use serde_json::{Map, Value};
use std::borrow::Cow;

pub(crate) const SELECT_KEYS: &[&str] = &["as", "from", "where", "last"];
pub(crate) const WHERE_KEYS: &[&str] = &["path", "equals", "equals_path", "not"];
pub(crate) const DIVIDE_KEYS: &[&str] = &["as", "value", "by"];
/// Most entries in each of `decode`, `select` and `divide`.
const MAX_STEPS: usize = 16;
/// Longest text `decode` reads as JSON, in bytes.
const MAX_DECODE: usize = 1 << 20;

/// An adapter's `decode`, `select` and `divide`.
#[derive(Debug, Default)]
pub(crate) struct Prepare {
    decode: Vec<String>,
    select: Vec<Select>,
    divide: Vec<Divide>,
}

/// One `select` entry.
#[derive(Debug)]
struct Select {
    /// `as`: the name it is put under (`/me`).
    name: String,
    /// `from`: the array.
    from: String,
    /// `where`: which element.
    test: Option<Where>,
    /// `last`: the last element that matches, not the first.
    last: bool,
}

/// The condition of a `select`: `path` points into each element, `equals_path`
/// into the whole document.
#[derive(Debug)]
struct Where {
    path: String,
    test: WhereTest,
    negate: bool,
}

#[derive(Debug)]
enum WhereTest {
    /// True, a non-zero number or a non-empty string, array or object.
    Truthy,
    Equals(Value),
    /// Equal to the document's value there. Without a value there nothing is
    /// selected, with `not` or without.
    EqualsPath(String),
}

/// One `divide` entry.
#[derive(Debug)]
struct Divide {
    name: String,
    value: String,
    by: String,
}

impl Where {
    fn holds(&self, item: &Value, doc: &Value) -> bool {
        let v = item.pointer(&self.path);
        let result = match &self.test {
            WhereTest::Truthy => json::truthy(v),
            WhereTest::Equals(x) => v.is_some_and(|v| json::same(v, x)),
            WhereTest::EqualsPath(p) => match doc.pointer(p) {
                None => return false,
                Some(b) => v.is_some_and(|a| json::same(a, b)),
            },
        };
        result != self.negate
    }
}

impl Prepare {
    /// The names `select` and `divide` add at the top of documents.
    pub(crate) fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.select.iter().map(|s| s.name.clone()).chain(self.divide.iter().map(|d| d.name.clone()))
    }

    fn is_empty(&self) -> bool {
        self.decode.is_empty() && self.select.is_empty() && self.divide.is_empty()
    }

    /// `doc` with the steps applied.
    pub(crate) fn apply<'a>(&self, doc: &'a Value) -> Cow<'a, Value> {
        if self.is_empty() {
            return Cow::Borrowed(doc);
        }
        let mut doc = doc.clone();
        for p in &self.decode {
            if let Some(slot) = doc.pointer_mut(p)
                && let Value::String(text) = slot
                && text.len() <= MAX_DECODE
                && let Ok(v) = serde_json::from_str::<Value>(text)
            {
                *slot = v;
            }
        }
        for s in &self.select {
            let found = doc
                .pointer(&s.from)
                .and_then(Value::as_array)
                .and_then(|items| {
                    let pick = |item: &&Value| s.test.as_ref().is_none_or(|w| w.holds(item, &doc));
                    if s.last { items.iter().rev().find(pick) } else { items.iter().find(pick) }
                })
                .cloned();
            put(&mut doc, &s.name, found);
        }
        for d in &self.divide {
            let n = |p: &str| doc.pointer(p).and_then(json::number);
            let quotient = match (n(&d.value), n(&d.by)) {
                (Some(a), Some(b)) if b != 0.0 => Some(a / b).filter(|q| q.is_finite()),
                _ => None,
            };
            put(&mut doc, &d.name, quotient.map(Value::from));
        }
        Cow::Owned(doc)
    }
}

/// Puts `v` at the top of `doc` under `name`, or removes what is there when there
/// is nothing to put (documents that aren't objects stay as they are).
fn put(doc: &mut Value, name: &str, v: Option<Value>) {
    if let Value::Object(map) = doc {
        match v {
            Some(v) => {
                map.insert(name.to_string(), v);
            }
            None => {
                map.remove(name);
            }
        }
    }
}

/// Parses `decode`, `select` and `divide` of an adapter definition.
pub(crate) fn parse(obj: &Map<String, Value>) -> Result<Prepare, String> {
    let mut out = Prepare {
        decode: match obj.get("decode") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::String(p)) => vec![pointer(p, "decode")?],
            Some(Value::Array(list)) if list.len() <= MAX_STEPS => list
                .iter()
                .enumerate()
                .map(|(i, p)| match p {
                    Value::String(p) => pointer(p, &format!("decode[{i}]")),
                    _ => Err(format!("`decode[{i}]` must be a JSON Pointer such as \"/Data\"")),
                })
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(format!(
                    "`decode` must be a JSON Pointer such as \"/Data\", or a list of at most {MAX_STEPS}"
                ));
            }
        },
        ..Prepare::default()
    };
    for (i, item) in entries(obj, "select")?.iter().enumerate() {
        let ctx = format!("select[{i}].");
        let o = item.as_object().ok_or_else(|| {
            format!("`select[{i}]` must be an object with `as`, `from` and `where`")
        })?;
        check_keys(o, SELECT_KEYS, &ctx)?;
        let test = match o.get("where") {
            None | Some(Value::Null) => None,
            Some(Value::Object(w)) => Some(parse_where(w, &format!("{ctx}where."))?),
            Some(_) => {
                return Err(format!(
                    "`{ctx}where` must be an object such as {{\"path\": \"/playerId\", \"equals_path\": \"/activePlayer/playerId\"}}"
                ));
            }
        };
        out.select.push(Select {
            name: name(o, &ctx, &out)?,
            from: required_pointer(o, "from", &ctx, "the array to pick from, such as \"/allPlayers\"")?,
            test,
            last: opt_bool(o, "last", &ctx)?.unwrap_or(false),
        });
    }
    for (i, item) in entries(obj, "divide")?.iter().enumerate() {
        let ctx = format!("divide[{i}].");
        let o = item
            .as_object()
            .ok_or_else(|| format!("`divide[{i}]` must be an object with `as`, `value` and `by`"))?;
        check_keys(o, DIVIDE_KEYS, &ctx)?;
        out.divide.push(Divide {
            name: name(o, &ctx, &out)?,
            value: required_pointer(o, "value", &ctx, "the number to divide")?,
            by: required_pointer(o, "by", &ctx, "the number to divide by")?,
        });
    }
    Ok(out)
}

/// The list at `key`, at most [`MAX_STEPS`] long.
fn entries<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<&'a [Value], String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(list)) if list.len() <= MAX_STEPS => Ok(list),
        Some(_) => Err(format!("`{key}` must be a list of at most {MAX_STEPS} entries")),
    }
}

fn pointer(p: &str, field: &str) -> Result<String, String> {
    check_pointer(p).map_err(|e| format!("`{field}`: {e}"))?;
    Ok(p.to_string())
}

fn required_pointer(o: &Map<String, Value>, key: &str, ctx: &str, what: &str) -> Result<String, String> {
    let p = opt_str(o, key, ctx)?.ok_or_else(|| format!("`{ctx}{key}` is missing: {what}"))?;
    pointer(p, &format!("{ctx}{key}"))
}

/// `as`: a name not used by another entry.
fn name(o: &Map<String, Value>, ctx: &str, so_far: &Prepare) -> Result<String, String> {
    let n = opt_str(o, "as", ctx)?.ok_or_else(|| format!("`{ctx}as` is missing: the name to put the result under, such as \"me\""))?;
    check_name(n).map_err(|e| format!("`{ctx}as`: {e}"))?;
    if so_far.names().any(|m| m == n) {
        return Err(format!("`{ctx}as`: `{n}` is already the name of another `select` or `divide`"));
    }
    Ok(n.to_string())
}

fn parse_where(w: &Map<String, Value>, ctx: &str) -> Result<Where, String> {
    check_keys(w, WHERE_KEYS, ctx)?;
    let path = required_pointer(w, "path", ctx, "where to look in each element, such as \"/team\"")?;
    let test = match (w.get("equals"), w.get("equals_path")) {
        (Some(_), Some(_)) => return Err(format!("`{ctx}`: use either `equals` or `equals_path`, not both")),
        (Some(v), None) => WhereTest::Equals(v.clone()),
        (None, Some(_)) => WhereTest::EqualsPath(required_pointer(w, "equals_path", ctx, "a JSON Pointer into the document")?),
        (None, None) => WhereTest::Truthy,
    };
    let negate = opt_bool(w, "not", ctx)?.unwrap_or(false);
    Ok(Where { path, test, negate })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn prepare(def: Value) -> Prepare {
        parse(def.as_object().unwrap()).unwrap()
    }

    fn err(def: Value) -> String {
        parse(def.as_object().unwrap()).unwrap_err()
    }

    #[test]
    fn nothing_to_do_borrows_the_document() {
        let doc = json!({ "a": 1 });
        assert!(matches!(prepare(json!({})).apply(&doc), Cow::Borrowed(_)));
    }

    #[test]
    fn json_in_text_is_decoded() {
        let p = prepare(json!({ "decode": ["/Data", "/Missing", "/Bad"] }));
        let doc = json!({ "Event": "UpdateState", "Data": "{\"Game\": {\"TimeSeconds\": 299}}", "Bad": "{oops" });
        let out = p.apply(&doc);
        assert_eq!(out["Data"]["Game"]["TimeSeconds"], 299);
        assert_eq!(out["Bad"], "{oops", "text that isn't JSON stays text");
        // Already JSON: left alone. One pointer alone is fine too.
        let doc = json!({ "Data": { "Game": 1 } });
        assert_eq!(prepare(json!({ "decode": "/Data" })).apply(&doc)["Data"]["Game"], 1);
        // Decoded values can be picked from.
        let p = prepare(json!({ "decode": "/Data", "select": [{ "as": "me", "from": "/Data/Players", "where": { "path": "/Shortcut", "equals": 2 } }] }));
        let doc = json!({ "Data": "{\"Players\": [{\"Shortcut\": 1, \"Goals\": 0}, {\"Shortcut\": 2, \"Goals\": 3}]}" });
        assert_eq!(p.apply(&doc)["me"]["Goals"], 3);
    }

    #[test]
    fn select_picks_by_a_value_of_the_document() {
        let p = prepare(json!({ "select": [
            { "as": "me", "from": "/allPlayers", "where": { "path": "/playerId", "equals_path": "/activePlayer/playerId" } },
            { "as": "rivals", "from": "/teams", "where": { "path": "/id", "equals_path": "/activePlayer/team", "not": true } },
            { "as": "first_dead", "from": "/allPlayers", "where": { "path": "/isDead" } },
            { "as": "game_end", "from": "/events", "where": { "path": "/EventName", "equals": "GameEnd" }, "last": true },
            { "as": "anyone", "from": "/allPlayers" }
        ] }));
        let doc = json!({
            "activePlayer": { "playerId": "Me#1", "team": "ORDER" },
            "allPlayers": [
                { "playerId": "Ally#1", "isDead": false, "scores": { "kills": 1 } },
                { "playerId": "Me#1", "isDead": true, "scores": { "kills": 4 } }
            ],
            "teams": [{ "id": "ORDER" }, { "id": "CHAOS" }],
            "events": [{ "EventName": "GameEnd", "Result": "Lose" }, { "EventName": "GameEnd", "Result": "Win" }]
        });
        let out = p.apply(&doc);
        assert_eq!(out["me"]["scores"]["kills"], 4);
        assert_eq!(out["rivals"]["id"], "CHAOS");
        assert_eq!(out["first_dead"]["playerId"], "Me#1");
        assert_eq!(out["game_end"]["Result"], "Win", "the last one");
        assert_eq!(out["anyone"]["playerId"], "Ally#1");
        // Without the value to compare with, nothing is picked, `not` or not.
        let doc = json!({ "allPlayers": [{ "playerId": "Me#1" }], "teams": [{ "id": "ORDER" }], "me": "the game's own" });
        let out = p.apply(&doc);
        assert!(out.get("me").is_none() && out.get("rivals").is_none(), "{out}");
        assert!(out.get("game_end").is_none());
    }

    #[test]
    fn divide_makes_ratios() {
        let p = prepare(json!({ "select": [{ "as": "me", "from": "/players" }],
                                "divide": [{ "as": "health", "value": "/stats/currentHealth", "by": "/stats/maxHealth" },
                                           { "as": "mine", "value": "/me/a", "by": "/me/b" }] }));
        let doc = json!({ "stats": { "currentHealth": 450, "maxHealth": 600 }, "players": [{ "a": 1, "b": 4 }] });
        let out = p.apply(&doc);
        assert_eq!(out["health"], 0.75);
        assert_eq!(out["mine"], 0.25);
        // Nothing to divide by: no value.
        let doc = json!({ "stats": { "currentHealth": 450, "maxHealth": 0 } });
        let out = p.apply(&doc);
        assert!(out.get("health").is_none() && out.get("mine").is_none());
        // Documents that aren't objects are left as they are.
        assert_eq!(p.apply(&json!([1, 2])).as_ref(), &json!([1, 2]));
    }

    #[test]
    fn definitions_are_checked() {
        assert!(err(json!({ "decode": 3 })).contains("`decode`"));
        assert!(err(json!({ "decode": ["Data"] })).contains("`decode[0]`"));
        assert!(err(json!({ "select": {} })).contains("`select` must be a list"));
        assert!(err(json!({ "select": [{ "from": "/a" }] })).contains("`select[0].as` is missing"));
        assert!(err(json!({ "select": [{ "as": "me" }] })).contains("`select[0].from` is missing"));
        assert!(err(json!({ "select": [{ "as": "a b", "from": "/a" }] })).contains("`select[0].as`"));
        assert!(err(json!({ "select": [{ "as": "me", "from": "/a", "wehre": {} }] })).contains("did you mean `select[0].where`"));
        assert!(err(json!({ "select": [{ "as": "me", "from": "/a", "where": { "path": "/x", "matches": "a" } }] })).contains("unknown field `select[0].where.matches`"));
        assert!(err(json!({ "select": [{ "as": "me", "from": "/a", "where": { "path": "/x", "equals": 1, "equals_path": "/y" } }] })).contains("not both"));
        assert!(err(json!({ "select": [{ "as": "me", "from": "/a", "where": { "equals": 1 } }] })).contains("`select[0].where.path` is missing"));
        assert!(err(json!({ "divide": [{ "as": "h", "value": "/a" }] })).contains("`divide[0].by` is missing"));
        let twice = json!({ "select": [{ "as": "me", "from": "/a" }], "divide": [{ "as": "me", "value": "/a", "by": "/b" }] });
        assert!(err(twice).contains("already the name"));
        let many: Vec<Value> = (0..17).map(|i| json!({ "as": format!("x{i}"), "from": "/a" })).collect();
        assert!(err(json!({ "select": many })).contains("at most 16"));
        let names: Vec<String> = prepare(json!({ "select": [{ "as": "me", "from": "/a" }], "divide": [{ "as": "h", "value": "/a", "by": "/b" }] })).names().collect();
        assert_eq!(names, ["me", "h"]);
    }
}
