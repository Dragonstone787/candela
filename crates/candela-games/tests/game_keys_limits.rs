//! Games' key files made to be large, built here: each reader's worst case read in time
//! (no search through everything read so far for each new item), and each limit of what
//! one file may hold just below (read) and just above (refused with a sentence and the
//! line). Texts from a file are cut before they go into an answer, and what isn't a tag
//! (a preset that is a path) is left out.

use candela_games::keys::{self, GameKeys, KeysError, Letters, MAX_ACTIONS, MAX_BINDINGS, MAX_PARTS, MAX_TEXT};
use std::fmt::Write;
use std::time::{Duration, Instant};

/// Far more than any of these takes, even in a debug build on a busy machine.
const IN_TIME: Duration = Duration::from_secs(30);

fn read(game: &str, text: &str) -> Result<GameKeys, KeysError> {
    let desc = keys::by_id(game).unwrap();
    let start = Instant::now();
    let read = keys::read(desc, text.as_bytes(), &Letters::american());
    assert!(start.elapsed() < IN_TIME, "{game}, {} bytes: {:?}", text.len(), start.elapsed());
    read
}

fn refused(game: &str, text: &str, why: &str) -> KeysError {
    let e = read(game, text).expect_err(why);
    assert!(e.text.contains(why), "{game}: {e}");
    assert!(e.line.is_some(), "{game}: {e} has its line");
    e
}

// ---------------------------------------------------------------------------
// War Thunder (BLK)
// ---------------------------------------------------------------------------

/// `controls{ … hotkeys{ <blocks> } }`.
fn blk(hotkeys: &str, more: &str) -> String {
    format!("controls{{\n  version:i=5\n{more}  hotkeys{{\n{hotkeys}  }}\n}}\n")
}

#[test]
fn war_thunder_s_actions_are_found_again_in_time() {
    // 5,000 actions, each in 9 blocks spread over the file: 90,000 blocks and settings.
    let mut hotkeys = String::new();
    for round in 0..9 {
        for a in 0..MAX_ACTIONS {
            let _ = writeln!(hotkeys, "    ID_{a}{{ keyboardKey:i={} }}", 2 + round);
        }
    }
    let keys = read("war_thunder", &blk(&hotkeys, "")).unwrap();
    assert_eq!(keys.actions.len(), MAX_ACTIONS);
    assert!(keys.actions.iter().all(|a| a.bindings.len() == 9));
    // One action more is refused, at the line of the first one too many.
    let mut more = hotkeys.clone();
    more.push_str("    ID_ONE_MORE{ keyboardKey:i=2 }\n");
    let e = refused("war_thunder", &blk(&more, ""), &format!("more than {MAX_ACTIONS} actions"));
    assert_eq!(e.line, Some(4 + 9 * MAX_ACTIONS));
}

#[test]
fn war_thunder_s_axes_are_told_apart_in_time() {
    let mut axes = String::from("  axes{\n");
    for a in 0..MAX_ACTIONS {
        let _ = writeln!(axes, "    axis_{a}{{ axisId:i=1 }}");
    }
    // Each one again: the first counts, the second adds nothing.
    for a in 0..MAX_ACTIONS {
        let _ = writeln!(axes, "    axis_{a}{{ axisId:i=2 }}");
    }
    axes.push_str("  }\n");
    let keys = read("war_thunder", &blk("", &axes)).unwrap();
    assert_eq!(keys.actions.len(), MAX_ACTIONS);
}

#[test]
fn war_thunder_s_file_may_hold_so_many_blocks_and_settings() {
    // 200,000 settings: refused at the 100,001st item, with its line.
    let many: String = (0..200_000).map(|i| format!("  s{i}:i=1\n")).collect();
    let e = refused("war_thunder", &format!("settings{{\n{many}}}\n"), "more than 100000 blocks and settings");
    assert_eq!(e.line, Some(100_001));
    // 99,999 are read (with `settings` itself 100,000), and so is the file.
    let fine: String = (0..99_990).map(|i| format!("  s{i}:i=1\n")).collect();
    let keys = read("war_thunder", &format!("settings{{\n{fine}}}\n{}", blk("    ID_GEAR{ keyboardKey:i=34 }\n", ""))).unwrap();
    assert_eq!(keys.actions.len(), 1);
}

#[test]
fn war_thunder_s_bindings_parts_and_sticks_have_their_limits() {
    let action = |blocks: usize, parts: usize| {
        let block = format!("    ID_GEAR{{ {} }}\n", "keyboardKey:i=34; ".repeat(parts));
        blk(&block.repeat(blocks), "")
    };
    assert_eq!(read("war_thunder", &action(MAX_BINDINGS, 1)).unwrap().actions[0].bindings.len(), MAX_BINDINGS);
    refused("war_thunder", &action(MAX_BINDINGS + 1, 1), &format!("more than {MAX_BINDINGS} bindings"));
    assert_eq!(read("war_thunder", &action(1, MAX_PARTS)).unwrap().actions[0].bindings[0].parts.len(), MAX_PARTS);
    refused("war_thunder", &action(1, MAX_PARTS + 1), &format!("more than {MAX_PARTS} keys held together"));
    // Sticks: a hundred are looked through for each button, no more.
    let sticks = |n: usize| {
        let mut s = String::from("  deviceMapping{\n");
        for i in 0..n {
            let _ = writeln!(s, "    joystick{{ name:t=\"Stick {i}\"; buttonsOffset:i={}; buttonsCount:i=10 }}", i * 10);
        }
        s.push_str("  }\n");
        let buttons: String = (0..MAX_ACTIONS).map(|a| format!("    ID_{a}{{ joyButton:i={} }}\n", (a * 7) % (n * 10))).collect();
        blk(&buttons, &s)
    };
    let keys = read("war_thunder", &sticks(100)).unwrap();
    assert_eq!(keys.actions[1].bindings[0].parts, [keys::Part::Stick { device: "Stick 0".into(), button: 8 }]);
    refused("war_thunder", &sticks(101), "more than 100 sticks and pads");
}

// ---------------------------------------------------------------------------
// The XML readers (Star Citizen, Elite Dangerous)
// ---------------------------------------------------------------------------

#[test]
fn a_tag_with_too_many_attributes_is_refused_at_once() {
    let attrs = |n: usize| (0..n).map(|i| format!(" a{i}=\"x\"")).collect::<String>();
    // 200,000 attributes in one tag: refused at the 65th.
    let e = refused("star_citizen", &format!("<ActionMaps{}/>", attrs(200_000)), "more than 64 attributes");
    assert_eq!(e.line, Some(1));
    let keys = read("star_citizen", &format!("<ActionMaps{}><actionmap name=\"m\"><action name=\"a\"><rebind input=\"kb1_a\"/></action></actionmap></ActionMaps>", attrs(64))).unwrap();
    assert_eq!(keys.actions.iter().filter(|a| a.changed).count(), 1);
}

#[test]
fn star_citizen_s_actions_and_sticks_are_read_in_time() {
    // 20,000 sticks named (the first of an instance counts), 5,000 actions on them.
    let mut doc = String::from("<ActionMaps><ActionProfiles>\n");
    for i in 0..20_000 {
        let _ = writeln!(doc, "<options type=\"joystick\" instance=\"{}\" Product=\"Stick {i}\"/>", i % 10_000);
    }
    doc.push_str("<actionmap name=\"m\">\n");
    for a in 0..MAX_ACTIONS {
        let _ = writeln!(doc, "<action name=\"a{a}\"><rebind input=\"js{}_button{}\"/></action>", a % 10_000, a % 128 + 1);
    }
    doc.push_str("</actionmap></ActionProfiles></ActionMaps>\n");
    let keys = read("star_citizen", &doc).unwrap();
    assert_eq!(keys.actions.iter().filter(|a| a.changed).count(), MAX_ACTIONS);
    let a3 = keys.actions.iter().find(|a| a.id == "m/a3").unwrap();
    assert_eq!(a3.bindings[0].parts, [keys::Part::Other("Stick 3 button 4".into())]);
}

#[test]
fn an_xml_file_may_hold_so_many_elements() {
    // 200,000 elements: refused at the 60,001st element or text.
    let many = "<x/>".repeat(200_000);
    refused("elite", &format!("<Root>\n{many}</Root>"), "more than 60000 elements and texts");
    let fine = "<x/>".repeat(59_990);
    let keys = read("elite", &format!("<Root>{fine}<A><Primary Device=\"Keyboard\" Key=\"Key_A\"/></A></Root>")).unwrap();
    assert_eq!(keys.actions.len(), 1);
}

#[test]
fn elite_s_actions_are_taken_once_in_time() {
    // 5,000 actions, then each again (the first of a name counts).
    let mut doc = String::from("<Root>\n");
    for round in ["A", "B"] {
        for a in 0..MAX_ACTIONS {
            let _ = writeln!(doc, "<Act{a}><Primary Device=\"Keyboard\" Key=\"Key_{round}\"/></Act{a}>");
        }
    }
    doc.push_str("</Root>\n");
    let keys = read("elite", &doc).unwrap();
    assert_eq!(keys.actions.len(), MAX_ACTIONS);
    assert!(keys.actions.iter().all(|a| a.bindings[0].parts == [keys::Part::Key("KeyA")]));
    let one_more = doc.replace("</Root>", "<OneMore><Primary Device=\"Keyboard\" Key=\"Key_A\"/></OneMore></Root>");
    refused("elite", &one_more, &format!("more than {MAX_ACTIONS} actions"));
}

// ---------------------------------------------------------------------------
// Lines (Minecraft, Factorio)
// ---------------------------------------------------------------------------

#[test]
fn an_action_written_again_and_again_is_read_in_time() {
    // Ten actions, each written 499 times: the last of each counts, in its place.
    let mut text = String::from("version:3955\n");
    for round in 0..499 {
        for a in 0..10 {
            let key = if round == 498 { "b" } else { "a" };
            let _ = writeln!(text, "key_key.mod{a}:key.keyboard.{key}");
        }
    }
    let keys = read("minecraft", &text).unwrap();
    assert_eq!(keys.actions.len(), 10);
    assert!(keys.actions.iter().all(|a| a.bindings[0].parts == [keys::Part::Key("KeyB")]));
    // 200,000 lines of actions: refused at the first one too many.
    let many: String = (0..200_000).map(|a| format!("key_k{a}:x\n")).collect();
    let e = refused("minecraft", &format!("version:3955\n{many}"), &format!("more than {MAX_ACTIONS} actions"));
    assert_eq!(e.line, Some(MAX_ACTIONS + 2));
}

#[test]
fn a_long_line_is_passed_over() {
    let packs = format!("resourcePacks:[{}]", "\"pack\",".repeat(2000));
    let text = format!("version:3955\n{packs}\nkey_key.debug.overlay:key.keyboard.f3\nkey_key.jump:key.keyboard.space\n");
    let keys = read("minecraft", &text).unwrap();
    assert!(keys.complete, "a long line that isn't a key's changes nothing");
    let long_key = format!("key_key.drop:key.keyboard.{}\n", "q".repeat(5000));
    let keys = read("minecraft", &format!("{text}{long_key}")).unwrap();
    assert_eq!(keys.actions.len(), 2, "a key's line too long to read is passed over");
    assert!(!keys.complete, "and the file then isn't whole");
    // Factorio: outside [controls] passed over, inside it a key's.
    let ini = |line: &str| format!("; version=13\n[other]\nlong={}\n[controls]\n{line}\nrotate=R\n", "x".repeat(5000));
    assert!(read("factorio", &ini("pipette=Q")).unwrap().complete);
    assert!(!read("factorio", &ini(&format!("pipette={}", "Q + ".repeat(2000)))).unwrap().complete);
}

#[test]
fn minecraft_before_its_debug_keys_were_in_the_file_is_not_complete() {
    let keys = read("minecraft", "version:3955\nkey_key.jump:key.keyboard.space\n").unwrap();
    assert!(!keys.complete, "F3's keys were fixed and not in the file before 1.21.11");
    let keys = read("minecraft", "version:4440\nkey_key.jump:key.keyboard.space\nkey_key.debug.overlay:key.keyboard.f3\n").unwrap();
    assert!(keys.complete);
}

// ---------------------------------------------------------------------------
// Texts in answers
// ---------------------------------------------------------------------------

#[test]
fn texts_from_a_file_are_cut_and_tags_checked() {
    // A long id and a long unknown key name (in a line short enough to be read).
    let text = format!("version:3955\nkey_key.debug.overlay:key.keyboard.f3\nkey_{}:key.keyboard.{}\n", "x".repeat(2000), "y".repeat(2000));
    let keys = read("minecraft", &text).unwrap();
    let a = &keys.actions.iter().find(|a| a.id.starts_with('x')).unwrap();
    assert_eq!((a.id.chars().count(), a.name.chars().count()), (MAX_TEXT, MAX_TEXT));
    let keys::Part::Other(w) = &a.bindings[0].parts[0] else { panic!("{a:?}") };
    assert_eq!(w.chars().count(), MAX_TEXT);
    assert!(keys.unknown_names.iter().all(|n| n.chars().count() <= MAX_TEXT));
    // A name quoted in an error, and the error itself.
    let long = "x".repeat(10_000);
    let e = refused("elite", &format!("<Root><{long}>"), "ends in the middle");
    assert!(e.text.chars().count() <= 200 && !e.text.contains(&"x".repeat(41)), "{e}");
    let e = refused("war_thunder", &format!("controls{{\n  {long}{{\n"), "ends in the middle");
    assert!(!e.text.contains(&"x".repeat(41)), "{e}");
    // War Thunder's preset as a whole path: it would hold the user's name.
    let preset = |p: &str| blk("    ID_GEAR{ keyboardKey:i=34 }\n", &format!("  basePresetPaths{{ default:t=\"{p}\" }}\n"));
    assert_eq!(read("war_thunder", &preset("config/hotkeys/hotkey.keyboard_ver1.blk")).unwrap().preset.as_deref(), Some("keyboard_ver1"));
    for path in ["C:/Users/Ann-Secret-Name/Documents/mine.blk", "C:\\Users\\Ann\\x.blk", "D:x", &"p".repeat(65)] {
        assert_eq!(read("war_thunder", &preset(path)).unwrap().preset, None, "{path}");
    }
    // Elite's layout: a short tag or nothing.
    let layout = |l: &str| format!("<Root><KeyboardLayout>{l}</KeyboardLayout><A><Primary Device=\"Keyboard\" Key=\"Key_A\"/></A></Root>");
    assert_eq!(read("elite", &layout("de-DE")).unwrap().layout.as_deref(), Some("de-DE"));
    for bad in ["C:\\Users\\Ann", "a b", &"x".repeat(17)] {
        assert_eq!(read("elite", &layout(bad)).unwrap().layout, None, "{bad}");
    }
}
