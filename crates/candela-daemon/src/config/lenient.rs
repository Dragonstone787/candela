//! Reading `config.json` leniently. A part of the file this version can't read (an
//! effect a newer version added, a value written by mistake, a number too big for
//! its setting) is set aside instead of stopping the service. It is kept in the
//! file under `unreadable` and put back where it was whenever the file is read, so
//! it comes back once a version that reads it runs again.
//!
//! The file is first read as plain JSON and brought up to the current format
//! ([`MIGRATIONS`]). Then it is read as a [`Config`]. Each failure points at a
//! place in the file, and the deepest part around it whose removal lets the rest
//! load is set aside: one layer of a profile, a device's placement, one setting.
//! That repeats until the file loads.

use super::{CURRENT_VERSION, Config, Unreadable};
use serde::Serialize;
use serde_json::{Map, Value};
use serde_path_to_error::Segment;

/// `MIGRATIONS[n]` brings a file from format `n` to `n + 1`. They run on the plain
/// JSON, before it is read as a [`Config`].
const MIGRATIONS: [fn(Value) -> Value; CURRENT_VERSION as usize] = [
    from_unversioned,
    crate::modules::migrate,
    crate::alerts::migrate,
    messages,
    hotkeys,
    crate::osd::uncover,
    crate::game_hold::migrate,
];

/// Format 0 to 1: files from before versions have the same shape; only the number
/// is new.
fn from_unversioned(file: Value) -> Value {
    file
}

// Format 1 to 2 (`modules::migrate`): War Thunder and the WireView became optional
// modules; a file whose settings use them gets them installed.
//
// Format 2 to 3 (`alerts::migrate`): the WireView's alert joined the default ones.

/// Format 3 to 4: the alert on fans and pumps Candela can't control joined the default
/// ones, and the on-screen display got a layer for notifications.
fn messages(file: Value) -> Value {
    crate::osd::migrate(crate::alerts::migrate_no_control(file))
}

/// Format 4 to 5: the hotkeys became a list, each with what it does. The Keybinds page's
/// test versions wrote that list as format 4, without what else came with it: their files
/// say whether hotkeys leave a note.
fn hotkeys(file: Value) -> Value {
    let file = if file.get("hotkey_note").is_some() { messages(file) } else { file };
    crate::hotkeys::migrate(file)
}

// Format 5 to 6 (`osd::uncover`): the layer for notifications no longer lies over what
// was in its corner.
//
// Format 6 to 7 (`game_hold::migrate`): graphics card and RAM lighting no longer holds
// still in games unless the user turns that on.

/// Most parts set aside in one file; a file with more isn't worth reading.
const MAX_SET_ASIDE: usize = 500;

/// One step of a path into the file: an array index or an object key.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Index(usize),
    Key(String),
}

/// What reading the file gave.
pub(super) struct Parsed {
    pub config: Config,
    /// What this read set aside or reset, for people. Parts that were set aside
    /// before and still can't be read aren't repeated.
    pub problems: Vec<String>,
    /// The file's format, when a newer version wrote it.
    pub newer: Option<u64>,
}

/// Reads the file. Only a file that isn't a JSON object at all is an error.
pub(super) fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let mut file: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let Value::Object(root) = &mut file else {
        return Err("it holds no settings (not a JSON object)".into());
    };
    let mut problems = Vec::new();
    let version = match root.get("version") {
        None => 0,
        Some(v) => v.as_u64().unwrap_or_else(|| {
            problems.push(format!(
                "its version {v} isn't a number: read as a file from before versions"
            ));
            0
        }),
    };
    let kept = take_unreadable(root, &mut problems);
    let newer = (version > u64::from(CURRENT_VERSION)).then_some(version);
    if newer.is_none() {
        for migrate in &MIGRATIONS[version as usize..] {
            file = migrate(file);
        }
    }
    let Value::Object(root) = &mut file else {
        return Err("bringing it up to date left no settings".into());
    };
    root.insert("version".into(), CURRENT_VERSION.into());

    let (still, back) = restore(&mut file, &kept);
    let mut aside = Vec::new();
    let mut config = settle(&mut file, &mut aside, &mut problems)?;
    // Its devices would be opened twice. Not a problem to report: nothing is lost.
    for server in config.merge_openrgb() {
        tracing::info!("configuration: OpenRGB server {server:?} was listed more than once; it is used once");
    }
    // Only news is reported: a part kept from before that still can't be read is not.
    let mut before: Vec<&Value> = kept.iter().map(|u| &u.value).collect();
    let mut again = 0;
    for (place, u) in &aside {
        match before.iter().position(|v| **v == u.value) {
            Some(i) => {
                before.swap_remove(i);
                again += 1;
            }
            None => problems.push(format!(
                "{place}: {} (kept in the file under \"unreadable\")",
                u.error
            )),
        }
    }
    if back > again {
        tracing::info!(
            "configuration: {} parts kept from before can be read again",
            back - again
        );
    }
    // Parts of an object remember what this version wrote in their place, so they go
    // back only while that is still there (see `restore`).
    let written = serde_json::to_value(&config).unwrap_or_default();
    config.unreadable = still
        .into_iter()
        .chain(aside.into_iter().map(|(_, mut u)| {
            if let Some(path) = steps(&u.path)
                && let Some((_, parent)) = path.split_last()
                && !get(&written, parent).is_some_and(Value::is_array)
            {
                u.replaced_by = get(&written, &path).cloned();
            }
            u
        }))
        .collect();
    Ok(Parsed {
        config,
        problems,
        newer,
    })
}

/// Takes the parts kept from an earlier read out of the file.
fn take_unreadable(root: &mut Map<String, Value>, problems: &mut Vec<String>) -> Vec<Unreadable> {
    match root.remove("unreadable") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => list
            .into_iter()
            .filter_map(|entry| match serde_json::from_value::<Unreadable>(entry) {
                Ok(u) => Some(u),
                Err(e) => {
                    problems.push(format!("an entry under \"unreadable\" was dropped: {e}"));
                    None
                }
            })
            .collect(),
        Some(other) => {
            problems.push(format!(
                "\"unreadable\" isn't a list and was dropped: {other}"
            ));
            Vec::new()
        }
    }
}

/// Puts the parts set aside earlier back where they were, the last one first, so
/// each goes back into its list exactly where it was. A part of an object goes back
/// while its place is empty or holds what this version wrote there; otherwise (the
/// setting was changed since) it stays aside. Returns the parts still aside and how
/// many went back.
fn restore(file: &mut Value, kept: &[Unreadable]) -> (Vec<Unreadable>, usize) {
    let mut still = Vec::new();
    let mut back = 0;
    for u in kept.iter().rev() {
        let Some(path) = steps(&u.path) else {
            tracing::warn!(
                "configuration: {:?} is no place in the file; dropped what was kept there",
                u.path
            );
            continue;
        };
        match put(file, &path, u.value.clone(), u.replaced_by.as_ref()) {
            Ok(()) => back += 1,
            Err(Put::Taken) => still.push(u.clone()),
            Err(Put::Gone) => {
                tracing::info!(
                    "configuration: {:?} is gone, and so is what was kept for it",
                    u.path
                );
            }
        }
    }
    still.reverse();
    (still, back)
}

/// Reads `file` as a [`Config`], setting aside (into `aside`, with where they were
/// for people) or resetting (noted in `notes`) whatever stops it.
fn settle(
    file: &mut Value,
    aside: &mut Vec<(String, Unreadable)>,
    notes: &mut Vec<String>,
) -> Result<Config, String> {
    for _ in 0..=MAX_SET_ASIDE {
        let failure = match check(file) {
            Ok(config) => return Ok(config),
            Err(failure) => failure,
        };
        if !fix(file, &failure, aside, notes) {
            return Err(if failure.at.is_empty() {
                failure.why
            } else {
                format!("{}: {}", dotted(&failure.at), failure.why)
            });
        }
    }
    Err(format!(
        "more than {MAX_SET_ASIDE} parts of it can't be read"
    ))
}

/// Why the file doesn't load, and where.
struct Failure {
    at: Vec<Step>,
    why: String,
}

/// Reads the file as a [`Config`] whose numbers are all as written.
fn check(file: &Value) -> Result<Config, Failure> {
    let config: Config = serde_path_to_error::deserialize(file).map_err(|e| Failure {
        at: located(file, e.path()),
        why: e.inner().to_string(),
    })?;
    match lost_number(file, &config) {
        Some((at, n)) => Err(Failure {
            at,
            why: format!("{n} is out of range"),
        }),
        None => Ok(config),
    }
}

/// Mends the failure: first by dropping nulls from the object it is in (a number
/// an older version couldn't save was written as null; without it, the field takes
/// its default), else by setting aside the deepest part around it whose removal
/// lets that part of the file load. False when nothing helps.
fn fix(
    file: &mut Value,
    failure: &Failure,
    aside: &mut Vec<(String, Unreadable)>,
    notes: &mut Vec<String>,
) -> bool {
    let at = &failure.at;
    if let Some(Value::Object(node)) = get_mut(file, at) {
        let nulls: Vec<String> = node
            .iter()
            .filter(|(_, v)| v.is_null())
            .map(|(k, _)| k.clone())
            .collect();
        if !nulls.is_empty() {
            for k in &nulls {
                node.remove(k);
            }
            if settled(file, at) {
                notes.push(format!(
                    "{}: no value for {}, so the default is used",
                    place(at),
                    nulls.join(", ")
                ));
                return true;
            }
            if let Some(Value::Object(node)) = get_mut(file, at) {
                node.extend(nulls.into_iter().map(|k| (k, Value::Null)));
            }
        }
    }
    // A reaction or a game effect goes aside whole: without a part (a track, a level)
    // it would show something else than what was made, or not be allowed at all.
    let deepest = whole_effect(at).unwrap_or(at.len());
    for depth in (1..=deepest).rev() {
        let part = &at[..depth];
        let Some(removed) = remove(file, part) else {
            continue;
        };
        if settled(file, &part[..depth - 1]) {
            if removed.is_null() {
                notes.push(format!("{}: no value, so the default is used", place(part)));
            } else {
                let u = Unreadable {
                    path: pointer(part),
                    value: removed,
                    error: failure.why.clone(),
                    replaced_by: None,
                };
                aside.push((place(part), u));
            }
            return true;
        }
        // Not this part: it goes back exactly where it was, and the one holding it is next.
        let _ = put(file, part, removed, None);
    }
    false
}

/// For a place in a profile's reaction or game effect, how deep the effect itself is:
/// `/profiles/P/game_effects/3/levels/0/...` gives 4.
fn whole_effect(at: &[Step]) -> Option<usize> {
    use Step::{Index, Key};
    match at {
        [Key(p), Key(_), Key(list), Index(_), _, ..]
            if p == "profiles" && (list == "reactions" || list == "game_effects") =>
        {
            Some(4)
        }
        _ => None,
    }
}

/// Whether the file loads now, or fails only away from `around`: neither there nor
/// in a part that holds it.
fn settled(file: &Value, around: &[Step]) -> bool {
    match check(file) {
        Ok(_) => true,
        Err(f) => !around.starts_with(&f.at),
    }
}

/// The place a path from serde points at, as far as it is in the file.
fn located(file: &Value, path: &serde_path_to_error::Path) -> Vec<Step> {
    let mut at = Vec::new();
    let mut node = file;
    for segment in path {
        let step = match segment {
            Segment::Seq { index } => Step::Index(*index),
            Segment::Map { key } => Step::Key(key.clone()),
            Segment::Enum { variant } => Step::Key(variant.clone()),
            Segment::Unknown => break,
        };
        let Some(next) = child(node, &step) else {
            break;
        };
        node = next;
        at.push(step);
    }
    at
}

/// Refuses numbers in `input` that `parsed` (read from it) can't hold, naming the
/// first one: 1e39 becomes infinite in an `f32`, and infinity can't be saved (JSON
/// writes it as null, which the next start couldn't read).
pub fn check_numbers<T: Serialize>(input: &Value, parsed: &T) -> Result<(), String> {
    match lost_number(input, parsed) {
        Some((at, n)) => Err(format!("{}: {n} is out of range", dotted(&at))),
        None => Ok(()),
    }
}

/// The first number in `input` that `parsed` lost: where `input` has a number and
/// `parsed`, written as JSON, has null.
fn lost_number<T: Serialize>(input: &Value, parsed: &T) -> Option<(Vec<Step>, Value)> {
    let output = serde_json::to_value(parsed).ok()?;
    let mut at = Vec::new();
    find_lost(input, &output, &mut at).map(|n| (at, n))
}

fn find_lost(input: &Value, output: &Value, at: &mut Vec<Step>) -> Option<Value> {
    match (input, output) {
        (Value::Number(_), Value::Null) => Some(input.clone()),
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in a {
                let Some(w) = b.get(k) else { continue };
                at.push(Step::Key(k.clone()));
                if let Some(n) = find_lost(v, w, at) {
                    return Some(n);
                }
                at.pop();
            }
            None
        }
        (Value::Array(a), Value::Array(b)) => {
            for (i, (v, w)) in a.iter().zip(b).enumerate() {
                at.push(Step::Index(i));
                if let Some(n) = find_lost(v, w, at) {
                    return Some(n);
                }
                at.pop();
            }
            None
        }
        _ => None,
    }
}

/// `layers[0].effect.angle`.
fn dotted(at: &[Step]) -> String {
    let mut out = String::new();
    for step in at {
        match step {
            Step::Index(i) => out.push_str(&format!("[{i}]")),
            Step::Key(k) if out.is_empty() => out.push_str(k),
            Step::Key(k) => {
                out.push('.');
                out.push_str(k);
            }
        }
    }
    out
}

/// Where a part of the file is, for people: `profile "Game", layer 2`, `device
/// virtual:fan1: placement`, `setting games.war_thunder.url`.
fn place(at: &[Step]) -> String {
    use Step::{Index, Key};
    let named = |what: String, rest: &[Step]| {
        if rest.is_empty() {
            what
        } else {
            format!("{what}: {}", dotted(rest))
        }
    };
    match at {
        [Key(p), Key(name), rest @ ..] if p == "profiles" => {
            let profile = format!("profile {name:?}");
            match rest {
                [Key(l), Index(i), rest @ ..] if l == "layers" => {
                    named(format!("{profile}, layer {}", i + 1), rest)
                }
                [Key(r), Index(i), rest @ ..] if r == "reactions" => {
                    named(format!("{profile}, game reaction {}", i + 1), rest)
                }
                [Key(g), Index(i), rest @ ..] if g == "game_effects" => {
                    named(format!("{profile}, game effect {}", i + 1), rest)
                }
                [Key(g), Key(id), Key(l), Index(i), rest @ ..]
                    if l == "layers" && (g == "devices" || g == "groups") =>
                {
                    let whose = if g == "devices" { "device" } else { "group" };
                    named(format!("{profile}, {whose} {id}, layer {}", i + 1), rest)
                }
                _ => named(profile, rest),
            }
        }
        [Key(d), Key(id), rest @ ..] if d == "devices" => named(format!("device {id}"), rest),
        [Key(l), Key(id), rest @ ..] if l == "lcds" => named(format!("screen {id}"), rest),
        [Key(f), Key(device), Key(channel), rest @ ..] if f == "fans" => {
            named(format!("fan {device} {channel}"), rest)
        }
        _ => format!("setting {}", dotted(at)),
    }
}

/// A JSON pointer (RFC 6901): `/profiles/Default/layers/2`.
fn pointer(at: &[Step]) -> String {
    at.iter()
        .map(|step| match step {
            Step::Index(i) => format!("/{i}"),
            Step::Key(k) => format!("/{}", k.replace('~', "~0").replace('/', "~1")),
        })
        .collect()
}

/// The steps of a JSON pointer; whether a step is an index depends on the part it
/// steps into. `None` for the whole file, which is never set aside.
fn steps(pointer: &str) -> Option<Vec<Step>> {
    let rest = pointer.strip_prefix('/')?;
    Some(
        rest.split('/')
            .map(|s| Step::Key(s.replace("~1", "/").replace("~0", "~")))
            .collect(),
    )
}

fn index(step: &Step) -> Option<usize> {
    match step {
        Step::Index(i) => Some(*i),
        Step::Key(k) => k.parse().ok(),
    }
}

fn child<'a>(node: &'a Value, step: &Step) -> Option<&'a Value> {
    match (node, step) {
        (Value::Object(m), Step::Key(k)) => m.get(k),
        (Value::Array(a), step) => a.get(index(step)?),
        _ => None,
    }
}

fn child_mut<'a>(node: &'a mut Value, step: &Step) -> Option<&'a mut Value> {
    match (node, step) {
        (Value::Object(m), Step::Key(k)) => m.get_mut(k),
        (Value::Array(a), step) => a.get_mut(index(step)?),
        _ => None,
    }
}

fn get<'a>(file: &'a Value, at: &[Step]) -> Option<&'a Value> {
    at.iter().try_fold(file, child)
}

fn get_mut<'a>(file: &'a mut Value, at: &[Step]) -> Option<&'a mut Value> {
    at.iter().try_fold(file, child_mut)
}

fn remove(file: &mut Value, at: &[Step]) -> Option<Value> {
    let (last, parent) = at.split_last()?;
    match get_mut(file, parent)? {
        Value::Object(m) => match last {
            Step::Key(k) => m.remove(k),
            Step::Index(_) => None,
        },
        Value::Array(a) => {
            let i = index(last)?;
            (i < a.len()).then(|| a.remove(i))
        }
        _ => None,
    }
}

/// Why a part couldn't be put back.
enum Put {
    /// Its object holds something else there now.
    Taken,
    /// The part that held it is gone.
    Gone,
}

/// Puts `part` at `at`: into a list at its index (or at the end), into an object
/// unless its place holds something other than null or `replaced_by`.
fn put(file: &mut Value, at: &[Step], part: Value, replaced_by: Option<&Value>) -> Result<(), Put> {
    let (last, parent) = at.split_last().ok_or(Put::Gone)?;
    match (get_mut(file, parent), last) {
        (Some(Value::Object(m)), Step::Key(k)) => {
            match m.get(k) {
                None | Some(Value::Null) => {}
                Some(now) if Some(now) == replaced_by => {}
                Some(_) => return Err(Put::Taken),
            }
            m.insert(k.clone(), part);
            Ok(())
        }
        (Some(Value::Array(a)), step) => {
            let i = index(step).ok_or(Put::Gone)?;
            a.insert(i.min(a.len()), part);
            Ok(())
        }
        _ => Err(Put::Gone),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(file: Value) -> Parsed {
        parse(file.to_string().as_bytes()).unwrap()
    }

    /// The file as the service would write it back.
    fn written(config: &Config) -> Value {
        serde_json::to_value(config).unwrap()
    }

    fn layer(name: &str, effect: Value) -> Value {
        json!({ "name": name, "effect": effect })
    }

    fn names(config: &Config, profile: &str) -> Vec<String> {
        config.profiles[profile]
            .layers
            .iter()
            .map(|l| l.name.clone())
            .collect()
    }

    #[test]
    fn an_unknown_effect_sets_aside_only_its_layer_until_it_can_be_read() {
        let aurora = layer("Aurora", json!({ "type": "aurora", "speed": 2 }));
        let file = json!({ "fps": 30.0, "profiles": { "Default": { "layers": [
            layer("Red", json!({ "type": "solid", "color": "#ff0000" })),
            aurora.clone(),
            layer("Wave", json!({ "type": "rainbow_wave" })),
        ] } } });
        let first = read(file);
        assert_eq!(
            names(&first.config, "Default"),
            ["Red", "Wave"],
            "the rest of the scene loads"
        );
        assert_eq!(first.config.fps, 30.0, "and the rest of the file");
        let kept = &first.config.unreadable;
        assert_eq!(kept.len(), 1);
        assert_eq!(
            (kept[0].path.as_str(), &kept[0].value),
            ("/profiles/Default/layers/1", &aurora)
        );
        assert!(kept[0].error.contains("aurora"), "{}", kept[0].error);
        assert_eq!(
            kept[0].replaced_by, None,
            "a list's part goes back by its index"
        );
        assert_eq!(first.problems.len(), 1, "{:?}", first.problems);
        assert!(
            first.problems[0].starts_with("profile \"Default\", layer 2: unknown variant `aurora`"),
            "{:?}",
            first.problems
        );

        // Saved and read again: the same, and no news.
        let again = read(written(&first.config));
        assert_eq!(again.config, first.config);
        assert!(again.problems.is_empty(), "{:?}", again.problems);

        // A version that knows the effect gets the layer back where it was.
        let mut newer = written(&first.config);
        newer["unreadable"][0]["value"]["effect"]["type"] = json!("plasma");
        let upgraded = read(newer);
        assert_eq!(
            names(&upgraded.config, "Default"),
            ["Red", "Aurora", "Wave"]
        );
        assert!(upgraded.config.unreadable.is_empty());
    }

    #[test]
    fn a_game_effect_this_version_cant_read_is_set_aside_whole_and_the_scene_loads() {
        let animation = |motion: &str| json!({ "duration_ms": 900, "tracks": [{ "motion": "still" }, { "motion": motion }] });
        let effect = |name: &str, motion: &str| json!({ "id": name, "name": name,
            "when": { "type": "value", "signal": "hp" }, "levels": [{ "from": 0, "animation": animation(motion) }] });
        let newer = effect("Shield", "warp");
        let file = json!({ "profiles": { "P": {
            "layers": [layer("Red", json!({ "type": "solid", "color": "#ff0000" }))],
            "game_effects": [effect("Low health", "breathe"), newer.clone()],
            "reactions": [{ "event": "x", "effect": { "type": "animation", "duration_ms": 500, "tracks": [{ "motion": "warp" }] } }]
        } } });
        let parsed = read(file);
        let scene = &parsed.config.profiles["P"];
        assert_eq!((scene.layers.len(), scene.game_effects.len(), scene.reactions.len()), (1, 1, 0));
        assert_eq!(scene.game_effects[0].levels[0].animation.as_ref().unwrap().tracks.len(), 2, "the other one whole");
        let kept: Vec<&str> = parsed.config.unreadable.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(kept, ["/profiles/P/game_effects/1", "/profiles/P/reactions/0"]);
        assert_eq!(parsed.config.unreadable[0].value, newer);
        assert!(parsed.problems.iter().any(|p| p.starts_with("profile \"P\", game effect 2")), "{:?}", parsed.problems);
    }

    #[test]
    fn several_layers_set_aside_go_back_in_their_order() {
        let file = json!({ "profiles": { "P": { "layers": [
            layer("A", json!({ "type": "solid", "color": "#000000" })),
            layer("X1", json!({ "type": "nope" })),
            layer("X2", json!({ "type": "nope" })),
            layer("B", json!({ "type": "solid", "color": "#000000" })),
            layer("X3", json!({ "type": "nope" })),
        ] } } });
        let first = read(file);
        assert_eq!(names(&first.config, "P"), ["A", "B"]);
        assert_eq!(first.config.unreadable.len(), 3);
        let mut fixed = written(&first.config);
        for u in fixed["unreadable"].as_array_mut().unwrap() {
            u["value"]["effect"] = json!({ "type": "solid", "color": "#ffffff" });
        }
        assert_eq!(
            names(&read(fixed).config, "P"),
            ["A", "X1", "X2", "B", "X3"]
        );
    }

    #[test]
    fn a_wave_with_settings_this_version_doesnt_know_still_loads() {
        // Settings this version doesn't know are ignored and missing ones take their
        // defaults; a shape from a newer version sets aside only its layer, which
        // comes back once a version that reads it runs.
        let file = json!({ "profiles": { "P": { "layers": [
            layer("Wave", json!({ "type": "rainbow_wave", "palette": "pastel", "speed": 0.1, "sparkle": true, "arms": 3 })),
            layer("Zigzag", json!({ "type": "rainbow_wave", "shape": "zigzag", "flow": 0.5 })),
        ] } } });
        let parsed = read(file);
        assert_eq!(names(&parsed.config, "P"), ["Wave"], "{:?}", parsed.problems);
        let candela_core::effects::EffectSpec::RainbowWave { shape, flow, palette, speed, .. } = &parsed.config.profiles["P"].layers[0].effect else {
            panic!("{:?}", parsed.config.profiles["P"].layers[0].effect)
        };
        assert_eq!((*shape, *flow), (candela_core::effects::WaveShape::Straight, 0.0));
        assert_eq!(palette, &candela_core::palette::PaletteSpec::preset("pastel"));
        assert_eq!(speed, &candela_core::param::Param::Const(0.1));
        let kept = &parsed.config.unreadable;
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].path, "/profiles/P/layers/1");
        let mut newer = written(&parsed.config);
        newer["unreadable"][0]["value"]["effect"]["shape"] = json!("spiral");
        assert_eq!(names(&read(newer).config, "P"), ["Wave", "Zigzag"]);
    }

    #[test]
    fn numbers_too_big_and_missing_values_fall_back_to_defaults() {
        let file = json!({ "profiles": { "P": { "layers": [
            layer("Big", json!({ "type": "rainbow_wave", "angle": 1e39, "scale": 2.0 })),
            layer("Saved as null", json!({ "type": "rainbow_wave", "angle": null, "scale": 3.0 })),
        ] } } });
        let parsed = read(file);
        let layers = &parsed.config.profiles["P"].layers;
        assert_eq!(layers.len(), 2, "both layers load");
        for (l, scale) in layers.iter().zip([2.0, 3.0]) {
            let candela_core::effects::EffectSpec::RainbowWave {
                angle, scale: s, ..
            } = &l.effect
            else {
                panic!("{:?}", l.effect)
            };
            assert_eq!((*angle, *s), (0.0, scale), "{}", l.name);
        }
        // The number that didn't fit is kept with what was written in its place.
        let kept = &parsed.config.unreadable;
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            (kept[0].path.as_str(), &kept[0].value),
            ("/profiles/P/layers/0/effect/angle", &json!(1e39))
        );
        assert_eq!(kept[0].replaced_by, Some(json!(0.0)));
        assert_eq!(
            parsed.problems,
            [
                "profile \"P\", layer 2: effect: no value for angle, so the default is used",
                "profile \"P\", layer 1: effect.angle: 1e+39 is out of range (kept in the file under \"unreadable\")",
            ]
        );
        // Nothing infinite is left to save: written and read again, it stays the same.
        let again = read(written(&parsed.config));
        assert_eq!(again.config, parsed.config, "stable");
        assert!(again.problems.is_empty(), "{:?}", again.problems);
    }

    /// What a version without a rule of a newer one does with it (as versions
    /// before `games` do with that): only the rule is set aside.
    #[test]
    fn an_osd_rule_of_a_newer_version_sets_aside_only_the_rule() {
        let first = read(json!({ "version": CURRENT_VERSION, "osd": {
            "groups": [{ "id": "g", "name": "HUD", "when": "newer" }],
            "layers": [{ "id": "a", "name": "Mine", "when": "newer" }, { "id": "b" }],
        } }));
        let osd = &first.config.osd;
        assert_eq!((osd.groups[0].name.as_str(), osd.layers[0].name.as_str(), osd.layers.len()), ("HUD", "Mine", 2));
        assert_eq!((osd.groups[0].when, osd.layers[0].when), (crate::osd::When::Always, crate::osd::When::Group));
        let mut paths: Vec<&str> = first.config.unreadable.iter().map(|u| u.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["/osd/groups/0/when", "/osd/layers/0/when"]);
        // Saved by that version, then read by one that knows the rule.
        let mut newer = written(&first.config);
        for u in newer["unreadable"].as_array_mut().unwrap() {
            u["value"] = json!("games");
        }
        let osd = read(newer).config.osd;
        assert_eq!((osd.groups[0].when, osd.layers[0].when), (crate::osd::When::Games, crate::osd::When::Games));
    }

    /// Automatic rules older versions can't follow: in the file each fails to read
    /// alone there (it has no `profile`), and an older version, which sets it aside
    /// and writes it back, loses neither it nor the others.
    #[test]
    fn a_newer_automatic_rule_costs_an_older_version_only_itself() {
        let dir = std::env::temp_dir().join(format!("candela-newer-rules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let rules = json!([
            { "process": "a.exe", "profile": "Default" },
            { "process": "b.exe", "profile": "Default", "device": { "usb": "044f:0402", "name": "Joystick" } },
            { "profile": "Default", "microphone": true },
            { "profile": "Default", "time": { "from": "22:00", "to": "07:00" } },
        ]);
        let config = read(json!({ "version": CURRENT_VERSION, "games": { "auto_profiles": rules } })).config;
        config.save(&path).unwrap();
        let file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let named: Vec<&str> = file["games"]["auto_profiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| if r.get("profile").is_some() { "profile" } else { "switch_to" })
            .collect();
        assert_eq!(named, ["profile", "switch_to", "switch_to", "profile"]);
        // This version reads it back as it was.
        let again = read(file.clone());
        assert_eq!((&again.config.games.auto_profiles, again.problems.len()), (&config.games.auto_profiles, 0));
        // What an older version leaves: the rules it can't read set aside, each with its
        // place once those before it were taken out.
        let mut older = file.clone();
        let list = older["games"]["auto_profiles"].as_array_mut().unwrap();
        let aside = [list.remove(1), list.remove(1)];
        older["unreadable"] = json!([
            { "path": "/games/auto_profiles/1", "error": "missing field `profile`", "value": aside[0] },
            { "path": "/games/auto_profiles/1", "error": "missing field `profile`", "value": aside[1] },
        ]);
        let back = read(older).config;
        assert_eq!(back.games.auto_profiles, config.games.auto_profiles);
        assert!(back.unreadable.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_setting_takes_its_default_and_comes_back_unless_changed() {
        let file = json!({
            "fps": "fast",
            "brightness": 0.5,
            "devices": { "virtual:fan1": { "name": "Front", "placement": { "x": null, "y": 1, "w": 2, "h": 2 } } },
        });
        let parsed = read(file);
        let c = &parsed.config;
        assert_eq!((c.fps, c.brightness), (60.0, 0.5));
        let fan = c.device("virtual:fan1");
        assert_eq!(
            (fan.name.as_deref(), fan.placement),
            (Some("Front"), None),
            "only the placement is set aside"
        );
        // In the order the file is read: its keys in alphabetical order.
        let paths: Vec<&str> = c.unreadable.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(paths, ["/devices/virtual:fan1/placement", "/fps"]);
        assert_eq!(c.unreadable[1].replaced_by, Some(json!(60.0)));
        assert!(
            parsed.problems[0].starts_with("device virtual:fan1: placement: "),
            "{:?}",
            parsed.problems
        );
        assert!(
            parsed.problems[1].starts_with("setting fps: "),
            "{:?}",
            parsed.problems
        );

        // Read again with fps still at the default written for it: "fast" goes back,
        // fails again, and stays aside. Once the user changes fps, it stays theirs.
        assert_eq!(read(written(c)).config, *c);
        let mut changed = written(c);
        changed["fps"] = json!(144.0);
        let after = read(changed);
        assert_eq!(after.config.fps, 144.0);
        assert_eq!(
            after.config.unreadable.len(),
            2,
            "kept, not put back over the new value"
        );
    }

    #[test]
    fn old_files_are_brought_up_to_date_and_newer_ones_read_what_is_known() {
        let old = read(json!({ "bind": "127.0.0.1:7744" }));
        assert_eq!(
            (old.config.version, old.config.bind.as_str()),
            (CURRENT_VERSION, "127.0.0.1:7744")
        );
        assert!(old.problems.is_empty() && old.newer.is_none());
        assert_eq!(written(&old.config)["version"], json!(CURRENT_VERSION));

        let newer = read(json!({ "version": 99, "fps": 90.0, "hologram": { "on": true } }));
        assert_eq!(newer.newer, Some(99));
        assert_eq!(
            (newer.config.version, newer.config.fps),
            (CURRENT_VERSION, 90.0)
        );

        let odd = read(json!({ "version": "two" }));
        assert_eq!(odd.problems.len(), 1, "{:?}", odd.problems);
    }

    #[test]
    fn the_notifications_layer_never_comes_over_a_group() {
        use candela_osd::Anchor;
        let corner = |version: u32, layers: Value| {
            let hud = json!({ "id": "hud", "anchor": "top_right" });
            let c = read(json!({ "version": version, "osd": { "groups": [hud], "layers": layers } })).config;
            let l = c.osd.layers.iter().find(|l| l.id == "notifications").unwrap();
            (c.version, l.anchor)
        };
        let main = json!({ "id": "main", "group": "hud" });
        // New with format 4, or already there from 0.2.0-beta.2.
        assert_eq!(corner(3, json!([main])), (CURRENT_VERSION, Anchor::TopLeft));
        let there = json!({ "id": "notifications", "kind": "notifications", "anchor": "top_right", "offset": [16, 16] });
        assert_eq!(corner(4, json!([main, there])), (CURRENT_VERSION, Anchor::TopLeft));
        // Put there by the user since.
        assert_eq!(corner(CURRENT_VERSION, json!([main, there])), (CURRENT_VERSION, Anchor::TopRight));
    }

    /// It was on by default up to format 6, so a file that says "on" may never have been
    /// asked: off for everybody once. Turned on since, it stays on.
    #[test]
    fn the_hold_in_games_is_off_once_for_files_from_when_it_was_on_by_default() {
        let hold = |file: Value| {
            let p = read(file);
            assert!(p.problems.is_empty(), "{:?}", p.problems);
            p.config.hold_in_games
        };
        assert!(!hold(json!({})), "new");
        for version in 0..7 {
            assert!(!hold(json!({ "version": version, "hold_in_games": true })), "format {version}");
        }
        assert!(!hold(json!({ "version": 6, "hold_in_games": false })));
        assert!(hold(json!({ "version": 7, "hold_in_games": true })));
        let mut c = read(json!({ "version": 6, "hold_in_games": true })).config;
        c.hold_in_games = true;
        assert!(hold(written(&c)), "turned on by the user");
    }

    #[test]
    fn only_json_objects_are_files() {
        for bad in ["{ nope", "", "[]", "\"x\"", "null"] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(parse(b"{}").is_ok());
    }

    #[test]
    fn kept_parts_whose_place_is_gone_are_dropped() {
        let file = json!({
            "profiles": { "P": { "layers": [] } },
            "unreadable": [
                { "path": "/profiles/Gone/layers/0", "value": { "effect": { "type": "nope" } } },
                { "path": "/profiles/P/layers/0", "value": { "effect": { "type": "nope" } }, "error": "old" },
                { "path": "not a pointer", "value": 1 },
                "not an entry",
            ],
        });
        let parsed = read(file);
        let paths: Vec<&str> = parsed
            .config
            .unreadable
            .iter()
            .map(|u| u.path.as_str())
            .collect();
        assert_eq!(paths, ["/profiles/P/layers/0"]);
        assert_eq!(
            parsed.problems.len(),
            1,
            "only the entry that isn't one: {:?}",
            parsed.problems
        );
    }

    #[test]
    fn pointers_escape_and_places_read_well() {
        let at = [
            Step::Key("profiles".into()),
            Step::Key("a/b~c".into()),
            Step::Key("layers".into()),
            Step::Index(3),
        ];
        assert_eq!(pointer(&at), "/profiles/a~1b~0c/layers/3");
        assert_eq!(steps(&pointer(&at)).unwrap()[1], Step::Key("a/b~c".into()));
        assert_eq!(steps(""), None);
        assert_eq!(place(&at), "profile \"a/b~c\", layer 4");
        let device_layer: Vec<Step> = ["profiles", "P", "devices", "virtual:gpu", "layers"]
            .into_iter()
            .map(|k| Step::Key(k.into()))
            .chain([Step::Index(0), Step::Key("effect".into())])
            .collect();
        assert_eq!(
            place(&device_layer),
            "profile \"P\", device virtual:gpu, layer 1: effect"
        );
        assert_eq!(
            dotted(&device_layer[2..]),
            "devices.virtual:gpu.layers[0].effect"
        );
    }

    #[test]
    fn numbers_a_setting_cannot_hold_are_named() {
        let input =
            json!({ "layers": [ { "effect": { "type": "rainbow_wave", "angle": 1e39 } } ] });
        let scene: candela_core::SceneSpec = serde_json::from_value(input.clone()).unwrap();
        assert_eq!(
            check_numbers(&input, &scene),
            Err("layers[0].effect.angle: 1e+39 is out of range".into())
        );
        let fine =
            json!({ "layers": [ { "effect": { "type": "rainbow_wave", "angle": 3.4e38 } } ] });
        let scene: candela_core::SceneSpec = serde_json::from_value(fine.clone()).unwrap();
        assert_eq!(check_numbers(&fine, &scene), Ok(()));
    }

    #[test]
    fn an_openrgb_server_listed_twice_is_read_once_without_a_problem() {
        let parsed = read(json!({ "openrgb": [
            { "host": "127.0.0.1", "enabled": false },
            { "host": "10.0.0.2" },
            { "host": "127.0.0.1", "port": 6742 },
        ] }));
        let hosts: Vec<(&str, bool)> = parsed.config.openrgb.iter().map(|s| (s.host.as_str(), s.enabled)).collect();
        assert_eq!(hosts, [("127.0.0.1", true), ("10.0.0.2", true)]);
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    }
}
