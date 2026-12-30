//! `candela do ACTION`: quick control from the command line, through the running service.
//! It is how a key does something where Candela can't register keys itself: on Linux the
//! desktop's own keyboard settings run it.

use super::catalog::{ENTRIES, Entry};
use crate::ask::{Failed, Service};
use crate::config::Config;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::time::Duration;

const USAGE: &str = "\
Usage: candela do ACTION [VALUE...] [--config PATH] [--bind ADDR]
       candela do --list

Does what a hotkey does, through the running service: set it as the command of a
shortcut in your desktop's keyboard settings, or use it in a script.

  candela do lighting_toggle
  candela do profile Gaming
  candela do brightness 30

Options:
  --list          Show every action there is on this PC, ready to copy
  --config PATH   The settings file of the service (default: <config dir>/candela/config.json)
  --bind ADDR     The address of the service (default: where this account's runs)
  -h, --help      Show this help
";

/// The longest an action takes: a graphics card's driver answers slowly.
const WITHIN: Duration = Duration::from_secs(60);

/// What the command line asks for.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    help: bool,
    list: bool,
    config: Option<PathBuf>,
    bind: Option<String>,
    /// The action and what goes with it.
    words: Vec<String>,
}

fn read(args: &[String]) -> Result<Asked, String> {
    let mut asked = Asked::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => asked.help = true,
            "--list" => asked.list = true,
            "--config" => asked.config = Some(PathBuf::from(value()?)),
            "--bind" => asked.bind = Some(value()?),
            // What follows is no option: for a name such as "-- Quiet --".
            "--" => asked.words.extend(rest.by_ref().cloned()),
            option if option.starts_with("--") => return Err(format!("unknown option {option}")),
            word => asked.words.push(word.to_string()),
        }
    }
    Ok(asked)
}

/// A percentage as the brightness is written: "30", "30%" or "30 %".
fn share(text: &str) -> Result<f64, String> {
    let number = text.trim().trim_end_matches('%').trim_end().replace(',', ".");
    let percent: f64 = number.parse().map_err(|_| format!("{text:?} is not a percentage"))?;
    if (0.0..=100.0).contains(&percent) { Ok(percent / 100.0) } else { Err(format!("{text}: 0 to 100")) }
}

/// Whether something is to be on, as the command line says it.
fn switch(text: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" | "true" => Ok(true),
        "off" | "false" => Ok(false),
        _ => Err(format!("{text:?} is neither on nor off")),
    }
}

/// The request of `ACTION [VALUE...]`.
fn request(words: &[String]) -> Result<Value, String> {
    let (id, values) = words.split_first().ok_or("an action is missing")?;
    let entry = ENTRIES.iter().find(|e| e.id == *id).ok_or_else(|| format!("{id:?} is no action"))?;
    if values.len() > entry.needs.len() {
        // A name with spaces, written without quotes, too.
        return Err(match entry.needs {
            [] => format!("{id} takes nothing after it"),
            needs => format!("{id} takes {}; put quotes around a name with spaces", needs.join(" and ")),
        });
    }
    let mut body = Map::from_iter([("action".to_string(), json!(id))]);
    for (i, field) in entry.needs.iter().enumerate() {
        match values.get(i) {
            Some(text) if *field == "value" => drop(body.insert((*field).into(), json!(share(text)?))),
            Some(text) if *field == "on" => drop(body.insert((*field).into(), json!(switch(text)?))),
            Some(text) => drop(body.insert((*field).into(), json!(text))),
            // Which of a channel's two mixes: both.
            None if *field == "mix" => {}
            None => return Err(format!("{id} needs a {field}")),
        }
    }
    Ok(Value::Object(body))
}

/// A word as a shell takes it literally, in quotes where it needs them: a name from an
/// imported file must not run anything. `None` where no way of writing it is safe: with a
/// control character, and on Windows with a sign that Command Prompt or PowerShell acts on
/// inside quotes.
fn quoted(word: &str, windows: bool) -> Option<String> {
    let acts = |c: char| c.is_control() || windows && "\"“”„$`%".contains(c);
    // A backslash at the end would hold on to the quote after it.
    if word.contains(acts) || windows && word.ends_with('\\') {
        return None;
    }
    if !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || "-_.:%".contains(c)) {
        return Some(word.to_string());
    }
    Some(if windows { format!("\"{word}\"") } else { format!("'{}'", word.replace('\'', r"'\''")) })
}

/// A text for the terminal, which would carry out a name's control characters.
fn printable(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// The commands of an action as the service lists it, each with what it does. A name that
/// can't be written ([`quoted`]) is left to be typed: `profile NAME`.
fn commands(entry: &Entry, listed: &Value, windows: bool) -> Vec<(String, String)> {
    let name = listed["name"].as_str().unwrap_or(entry.name);
    let Some(choices) = listed["choices"].as_array() else {
        let needs = if entry.needs == ["value"] { " PERCENT" } else { "" };
        return vec![(format!("{}{needs}", entry.id), name.to_string())];
    };
    let of = |choice: &Value| {
        let word = |field: &&str| match &choice["set"][*field] {
            Value::Bool(on) => Some(if *on { "on" } else { "off" }.to_string()),
            set => Some(quoted(set.as_str()?, windows).unwrap_or(field.to_uppercase())),
        };
        let mut words: Vec<String> = entry.needs.iter().filter_map(word).collect();
        if words.iter().any(|w| w.trim_start_matches(['\'', '"']).starts_with('-')) {
            words.insert(0, "--".to_string());
        }
        words.insert(0, entry.id.to_string());
        let detail = choice["detail"].as_str().map(|d| format!(" ({d})")).unwrap_or_default();
        let mix = match choice["set"]["mix"].as_str() {
            Some("stream") => " in the stream",
            Some("monitor") => " for you",
            _ => "",
        };
        let what = format!("{name}: {}{mix}{detail}", choice["label"].as_str().unwrap_or_default());
        (words.join(" "), printable(&what))
    };
    choices.iter().map(of).collect()
}

/// `candela do …`; returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let wrong = |why: String| {
        eprintln!("error: {why}\n\n{USAGE}");
        2
    };
    let asked = match read(args) {
        Ok(asked) => asked,
        Err(why) => return wrong(why),
    };
    if asked.help {
        print!("{USAGE}");
        return 0;
    }
    let body = if asked.list { Ok(Value::Null) } else { request(&asked.words) };
    let body = match body {
        Ok(body) => body,
        Err(why) => return wrong(why),
    };
    let path = asked.config.clone().unwrap_or_else(Config::default_path);
    let saved = || Config::load(&path).unwrap_or_default().bind;
    let Some(service) = Service::find(asked.config.as_deref(), asked.bind.as_deref(), saved) else {
        eprintln!("error: Candela isn't running: start it first");
        return 1;
    };
    let answer = if asked.list {
        service.ask("GET", "/api/quick/actions", None, WITHIN)
    } else {
        service.ask("POST", "/api/quick", Some(&body), WITHIN)
    };
    match answer {
        Ok(v) if asked.list => {
            let of = |id: &str| v["actions"].as_array().into_iter().flatten().find(|a| a["id"] == id);
            let there = ENTRIES.iter().filter_map(|e| Some((e, of(e.id)?))).filter(|(_, a)| a["key_only"] != true);
            let lines: Vec<(String, String)> = there.flat_map(|(e, a)| commands(e, a, cfg!(windows))).collect();
            let wide = lines.iter().map(|(c, _)| c.chars().count()).max().unwrap_or(0);
            for (command, what) in lines {
                println!("candela do {command:wide$}  {what}");
            }
            0
        }
        Ok(v) => {
            println!("{}", printable(v["done"].as_str().unwrap_or("Done")));
            0
        }
        Err(Failed::NoAnswer(why) | Failed::Refused(why)) => {
            eprintln!("error: {}", printable(&why));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick::Action;

    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn an_action_with_what_goes_with_it_reads_as_a_request() {
        let action = |line: &[&str]| request(&words(line)).map(|v| serde_json::from_value::<Action>(v).unwrap());
        assert_eq!(action(&["lighting_toggle"]), Ok(Action::LightingToggle));
        assert_eq!(action(&["profile", "Late night"]), Ok(Action::Profile { name: "Late night".into() }));
        for percent in ["30", "30%", " 30 % "] {
            assert_eq!(action(&["brightness", percent]), Ok(Action::Brightness { value: 0.3 }));
            assert_eq!(action(&["volume", percent]), Ok(Action::Volume { value: 0.3 }));
        }
        assert_eq!(action(&["cooling", "quiet"]), Ok(Action::Cooling { preset: "quiet".into() }));
        assert_eq!(["on", "Off"].map(|on| action(&["mute", on])), [true, false].map(|on| Ok(Action::Mute { on })));
        assert!(matches!(action(&["mixer_mute", "spotify"]), Ok(Action::MixerMute { .. })));
        for (line, why) in [
            (&[][..], "missing"),
            (&["dance"], "no action"),
            (&["profile"], "needs a name"),
            (&["profile", "Late", "night"], "quotes"),
            (&["gpu_stock", "now"], "nothing after it"),
            (&["brightness", "120"], "0 to 100"),
            (&["brightness", "high"], "percentage"),
            (&["mute", "maybe"], "neither on nor off"),
        ] {
            let said = action(line).unwrap_err();
            assert!(said.contains(why), "{line:?}: {said}");
        }
    }

    #[test]
    fn the_command_line_is_read() {
        let asked = read(&words(&["profile", "Gaming", "--bind", "127.0.0.1:7995"])).unwrap();
        assert_eq!((asked.words, asked.bind.as_deref()), (words(&["profile", "Gaming"]), Some("127.0.0.1:7995")));
        assert!(read(&words(&["--list"])).unwrap().list);
        assert_eq!(read(&words(&["profile", "--", "--list"])).unwrap().words, words(&["profile", "--list"]));
        assert!(read(&words(&["--colour"])).is_err() && read(&words(&["--config"])).is_err());
        assert_eq!((run(&words(&["--help"])), run(&words(&[])), run(&words(&["dance"]))), (0, 2, 2));
    }

    #[test]
    fn the_list_is_ready_to_copy() {
        let entry = |id: &str| ENTRIES.iter().find(|e| e.id == id).unwrap();
        let profiles = json!({ "name": "Profile", "choices": [
            { "set": { "name": "Gaming" }, "label": "Gaming" }, { "set": { "name": "Late night" }, "label": "Late night" }
        ] });
        let line = |a: &str, b: &str| (a.to_string(), b.to_string());
        for (windows, late) in [(true, "profile \"Late night\""), (false, "profile 'Late night'")] {
            let listed = commands(entry("profile"), &profiles, windows);
            assert_eq!(listed, [line("profile Gaming", "Profile: Gaming"), line(late, "Profile: Late night")]);
        }
        let gpu = json!({ "name": "GPU preset", "choices": [{ "set": { "card": "nvml:GPU-1", "preset": "quiet" }, "label": "Quiet", "detail": "RTX 5090" }] });
        assert_eq!(commands(entry("gpu_preset"), &gpu, true), [line("gpu_preset nvml:GPU-1 quiet", "GPU preset: Quiet (RTX 5090)")]);
        let mute = json!({ "name": "Mute", "choices": [{ "set": { "channel": "spotify", "mix": "monitor" }, "label": "Spotify" }] });
        assert_eq!(commands(entry("mixer_mute"), &mute, true), [line("mixer_mute spotify monitor", "Mute: Spotify for you")]);
        assert_eq!(commands(entry("brightness"), &json!({ "name": "Brightness" }), true), [line("brightness PERCENT", "Brightness")]);
        let sound = json!({ "name": "Sound", "choices": [{ "set": { "on": true }, "label": "Off" }] });
        assert_eq!(commands(entry("mute"), &sound, true), [line("mute on", "Sound: Off")]);
    }

    #[test]
    fn a_name_in_a_command_runs_nothing() {
        // The name, its command on Linux and macOS, and on Windows.
        for (name, elsewhere, windows) in [
            ("$(reboot) `reboot` $HOME", "'$(reboot) `reboot` $HOME'", "NAME"),
            ("a & b | c > d; e", "'a & b | c > d; e'", "\"a & b | c > d; e\""),
            ("50%", "50%", "NAME"),
            ("it's \"loud\"", r#"'it'\''s "loud"'"#, "NAME"),
            ("Abend „laut“", "'Abend „laut“'", "NAME"),
            ("C: \\", "'C: \\'", "NAME"),
            ("-- Quiet --", "-- '-- Quiet --'", "-- \"-- Quiet --\""),
            ("-h", "-- -h", "-- -h"),
            ("", "''", "\"\""),
            ("two\nlines\u{1b}[2J", "NAME", "NAME"),
        ] {
            let listed = json!({ "name": "Profile", "choices": [{ "set": { "name": name }, "label": name }] });
            let entry = ENTRIES.iter().find(|e| e.id == "profile").unwrap();
            for (on_windows, command) in [(false, elsewhere), (true, windows)] {
                let [(said, what)] = &commands(entry, &listed, on_windows)[..] else { panic!("{name:?}") };
                assert_eq!(said, &format!("profile {command}"));
                assert!(!what.contains(char::is_control), "{what:?}");
            }
        }
    }
}
