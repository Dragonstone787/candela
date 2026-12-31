//! Holds the adapter pages of the documentation (`docs/develop/games/`) against the
//! code: every field, trigger and value type has a row in the reference, the
//! defaults and limits it gives are the real ones, and its examples load.
//!
//! In the pages, a code block says after its language what it is: `json adapter` (a
//! whole file), `json signal`, `json event`, `json events` or `json divide`.

use super::*;
use crate::{binary, prepare};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/develop/games")
}

fn page(name: &str) -> String {
    let path = folder().join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A table row's cells.
fn cells(line: &str) -> Vec<String> {
    line.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect()
}

/// The names in backticks in `text`.
fn quoted(text: &str) -> Vec<String> {
    text.split('`').skip(1).step_by(2).map(str::to_string).collect()
}

/// The rows of the tables under a heading (up to the next one) whose header starts
/// with `first`, each with the name in its first column.
fn rows(page: &str, heading: &str, first: &str) -> Vec<(String, Vec<String>)> {
    let mut lines = page.lines().skip_while(|l| l.trim_start_matches('#').trim() != heading || !l.starts_with('#'));
    assert!(lines.next().is_some(), "no heading {heading:?}");
    let mut out = Vec::new();
    // Whether the table the line is in is one of those; `None` outside of tables.
    let mut wanted = None;
    for l in lines.take_while(|l| !l.starts_with('#')) {
        if !l.starts_with('|') {
            wanted = None;
        } else if wanted.is_none() {
            wanted = Some(cells(l)[0] == first);
        } else if wanted == Some(true) && !l.starts_with("|--") {
            let c = cells(l);
            let name = quoted(&c[0]).first().unwrap_or_else(|| panic!("{heading}: {l}")).clone();
            out.push((name, c));
        }
    }
    assert!(!out.is_empty(), "no table of {first:?} under {heading:?}");
    out
}

fn names(rows: &[(String, Vec<String>)]) -> BTreeSet<&str> {
    let set: BTreeSet<&str> = rows.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(set.len(), rows.len(), "a field is there twice");
    set
}

/// The code blocks of a page with what follows `json` on their first line.
fn blocks(page: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut open: Option<(String, String)> = None;
    for l in page.lines() {
        match (&mut open, l.trim_start().strip_prefix("```")) {
            (None, Some(info)) => open = Some((info.trim().to_string(), String::new())),
            (Some(_), Some(_)) => out.extend(open.take()),
            (Some((_, text)), None) => {
                text.push_str(l);
                text.push('\n');
            }
            (None, None) => {}
        }
    }
    assert!(open.is_none(), "a code block isn't closed");
    out
}

const TYPE_NAMES: [&str; 9] =
    ["http_poll", "http_push", "udp_json", "udp_binary", "shared_memory", "tcp_json", "pipboy", "file", "script"];

#[test]
fn every_field_is_in_the_reference() {
    let p = page("adapter-reference.md");
    for (heading, keys) in [
        ("`layout`", LAYOUT_KEYS),
        ("`magic`", MAGIC_KEYS),
        ("Signals", SIGNAL_KEYS),
        ("Events", EVENT_KEYS),
        ("Conditions: `when`", WHEN_KEYS),
        ("`divide`", prepare::DIVIDE_KEYS),
        ("`maps`", binary::MAP_KEYS),
        ("`patterns`", PATTERN_KEYS),
    ] {
        assert_eq!(names(&rows(&p, heading, "Field")), keys.iter().copied().collect(), "{heading}");
    }
    // Two or three objects under one heading.
    for (heading, objects) in [
        ("`packets`", vec![binary::PACKET_KEYS, binary::ARRAY_KEYS, binary::INDEX_KEYS]),
        ("`select`", vec![prepare::SELECT_KEYS, prepare::WHERE_KEYS]),
    ] {
        let found: Vec<String> = rows(&p, heading, "Field").into_iter().map(|(n, _)| n).collect();
        let mut rest = found.as_slice();
        for keys in objects {
            let (these, after) = rest.split_at(keys.len().min(rest.len()));
            let these: BTreeSet<&str> = these.iter().map(String::as_str).collect();
            assert_eq!(these, keys.iter().copied().collect(), "{heading}");
            rest = after;
        }
        assert!(rest.is_empty(), "{heading}: {rest:?}");
    }
    // The file's own fields: the common ones, and those of each type.
    let common = rows(&p, "Fields of every adapter", "Field");
    let mut all: BTreeSet<String> = names(&common).into_iter().map(str::to_string).collect();
    for t in TYPE_NAMES {
        assert!(Kind::parse(t).is_some());
        for (name, _) in rows(&p, &format!("Type `{t}`"), "Field") {
            assert!(!names(&common).contains(name.as_str()), "{t}: {name} is a common field");
            all.insert(name);
        }
    }
    assert_eq!(all.iter().map(String::as_str).collect::<BTreeSet<_>>(), TOP_KEYS.iter().copied().collect());
}

#[test]
fn every_choice_is_in_the_reference() {
    let p = page("adapter-reference.md");
    let common = rows(&p, "Fields of every adapter", "Field");
    let types = quoted(&common.iter().find(|(n, _)| n == "type").unwrap().1[3]);
    assert_eq!(types, TYPE_NAMES);
    assert!(TYPES.matches('"').count() == 2 * TYPE_NAMES.len() && TYPE_NAMES.iter().all(|t| TYPES.contains(t)));

    // The triggers: what the message about an unknown one lists.
    let with = |on: &str| {
        parse(
            &json!({ "id": "t", "type": "http_push", "events": [
                { "name": "e", "path": "/x", "on": on, "threshold": 1, "pattern": "x" } ] }),
            None,
        )
    };
    let message = with("nothing").unwrap_err();
    let known: BTreeSet<&str> = message.split_once("; use ").unwrap().1.split(|c: char| !c.is_ascii_lowercase()).filter(|w| !["", "or", "and"].contains(w)).collect();
    let on = rows(&p, "Events", "`on`");
    assert_eq!(names(&on), known);
    for (t, _) in &on {
        assert!(with(t).is_ok(), "{t}");
    }

    // The value types: named themselves, or as the twin of one that is.
    let start = p.find("\nTypes: `u8`").expect("the list of value types");
    let list = quoted(p[start..].split("\n\n").next().unwrap());
    for (name, _) in FIELD_TYPES {
        let little = name.replace("be", "le");
        assert!(list.contains(&little), "{name}");
    }
    assert!(list.iter().filter(|n| n.len() > 2 || *n == "u8").all(|n| field_type(n).is_some()), "{list:?}");

    let start = p.find("### Reserved ids").unwrap();
    let ids: BTreeSet<String> = quoted(p[start..].split("\n## ").next().unwrap()).into_iter().collect();
    let real = BUILTIN.iter().chain(RESERVED).map(|(id, _)| *id).chain(ROUTE_IDS.iter().copied());
    assert_eq!(ids, real.map(str::to_string).collect());
}

/// The whole numbers that `pattern` finds in `text` ("3,600,000").
fn numbers(pattern: &str, text: &str) -> Vec<i64> {
    let found = Regex::new(pattern).unwrap().captures(text).unwrap_or_else(|| panic!("{pattern} in {text:?}"));
    found.iter().skip(1).flatten().map(|n| n.as_str().replace(',', "").parse().unwrap()).collect()
}

#[test]
fn the_limits_in_the_reference_are_the_real_ones() {
    let p = page("adapter-reference.md");
    let row = |heading: &str, field: &str| {
        let r = rows(&p, heading, "Field").into_iter().find(|(n, _)| n == field).unwrap().1;
        (numbers(r"^`([\d,]+)`$", &r[2])[0], r[3].clone())
    };
    let loads = |memory: bool, field: &str, v: i64| {
        let mut d = if memory {
            json!({ "id": "t", "type": "shared_memory", "map": "x", "layout": [{ "name": "a", "offset": 0, "type": "u8" }] })
        } else {
            json!({ "id": "t", "type": "http_poll", "url": "http://127.0.0.1:1/" })
        };
        if field == "cooldown_ms" {
            d["events"] = json!([{ "name": "e", "path": "/x", "on": "change", "cooldown_ms": v }]);
        } else {
            d[field] = json!(v);
        }
        parse(&d, None).is_ok()
    };
    for (heading, field, default) in [
        ("Fields of every adapter", "stale_ms", DEFAULT_STALE_MS),
        ("Type `http_poll`", "interval_ms", DEFAULT_INTERVAL_MS),
        ("Type `http_poll`", "timeout_ms", DEFAULT_TIMEOUT_MS),
        ("Type `shared_memory`", "interval_ms", DEFAULT_MEMORY_INTERVAL_MS),
    ] {
        let (said, text) = row(heading, field);
        let memory = heading.contains("shared_memory");
        assert_eq!(said as u64, default, "{field}");
        let [low, high] = numbers(r"([\d,]+) to ([\d,]*\d)", &text)[..] else { unreachable!() };
        assert!(loads(memory, field, low) && !loads(memory, field, low - 1), "{field}: from {low}");
        assert!(loads(memory, field, high) && !loads(memory, field, high + 1), "{field}: to {high}");
    }
    let (said, text) = row("Events", "cooldown_ms");
    let high = numbers(r"Up to ([\d,]*\d)", &text)[0];
    assert_eq!(said, 0);
    assert!(loads(false, "cooldown_ms", high) && !loads(false, "cooldown_ms", high + 1));
}

#[test]
fn the_examples_load() {
    let base = |extra: Value| {
        let mut d = json!({ "id": "t", "type": "udp_json", "bind": 4123 });
        d.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        d
    };
    let mut adapters = 0;
    for entry in std::fs::read_dir(folder()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        for (info, text) in blocks(&page(&name)) {
            let Some(what) = info.strip_prefix("json") else { continue };
            let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e} in\n{text}"));
            let def = match what.trim() {
                "" => continue,
                "adapter" => v,
                "signal" => base(json!({ "signals": [v] })),
                "event" => base(json!({ "events": [v] })),
                "events" => base(json!({ "events": v })),
                "divide" => base(json!({ "divide": [v] })),
                other => panic!("{name}: what is a block of `json {other}`?"),
            };
            adapters += 1;
            parse(&def, None).unwrap_or_else(|e| panic!("{name}: {e} in\n{text}"));
        }
    }
    assert!(adapters >= 15, "only {adapters} examples found");
    for entry in std::fs::read_dir(folder().join("examples")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let def = parse(&v, None).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(def.id, stem, "the file is named after its id");
        }
    }
}
