//! Nothing private gets into a problem report, whatever the configuration holds.

use super::*;
use super::settings::{Show, key_rule_for, rule_for};
use serde_json::json;

/// The report of a configuration, without a service.
fn report(config: &Config, log: &str) -> Report {
    let mut masks = known(config, Path::new("/somewhere/config.json"));
    let settings = settings::section(config, &mut masks);
    assemble(vec![("modules", parts::modules(config, None)), ("settings", settings)], log, &mut masks)
}

#[test]
fn every_text_of_the_configuration_is_decided() {
    let found = plant::plant();
    // The type was really read: deep places of several parts are there.
    for place in ["/mqtt/password", "/network_lights/*/hue/client_key", "/games/war_thunder/player_name", "/devices/*/name"] {
        assert!(found.texts.contains(place), "{place} wasn't found in the configuration's type");
    }
    let what = "say in `TEXTS` (report/settings.rs) what of it a problem report may show: SECRET for a password or token, \
                NAME for a text of the user's own, Count for a part that isn't needed";
    let open: Vec<_> = found.texts.iter().chain(&found.choices).chain(&found.unknown).filter(|p| rule_for(p).is_none()).collect();
    assert!(open.is_empty(), "new in the configuration: {open:#?}\n{what}");
    let open: Vec<_> = found.keys.iter().filter(|p| key_rule_for(p).is_none()).collect();
    assert!(open.is_empty(), "new maps in the configuration, whose keys can be anything: {open:#?}\n{what} (`KEYS`)");
}

#[test]
fn a_secret_by_name_is_never_shown() {
    let found = plant::plant();
    for place in found.texts.iter().filter(|p| {
        // The key on the keyboard (`Ctrl+Alt+L`).
        if *p == "/hotkeys/*/key" {
            return false;
        }
        let last = p.rsplit('/').find(|s| *s != "*").unwrap_or_default();
        ["token", "password", "passphrase", "secret", "key", "code", "pin"].iter().any(|w| last.split('_').any(|x| x == *w))
    }) {
        assert!(matches!(rule_for(place), Some(Show::Hidden(Kind::Secret) | Show::Count)), "{place}: {:?}", rule_for(place));
    }
}

#[test]
fn no_text_of_the_users_shows() {
    let found = plant::plant();
    assert!(found.configs.len() > 1);
    for config in &found.configs {
        let text = report(config, "").text(&[]);
        assert!(!text.contains(plant::MARK), "{text}");
        assert!(text.contains("== Settings ==\n") && text.contains("mqtt.password: [set]"), "{text}");
    }
}

/// A settings file with a real-looking value for each kind of private text.
fn private_config() -> (Config, Vec<&'static str>) {
    let config = json!({
        "bind": "192.168.7.21:7733",
        "pairing_code": "WXYZ-7788",
        "updates": { "token": concat!("gh", "p_Aa1Bb2Cc3Dd4Ee5Ff6Gg7Hh8Ii9Jj0Kk1Ll2"), "repo": "annakurz/candela-fork" },
        "mqtt": {
            "enabled": true, "host": "homeassistant.fritz.box", "username": "annas-mqtt", "password": "correct horse",
            "name": "Annas Turm", "node_id": "candela_9f3a11c2", "ca_file": "C:\\Users\\Anna Kurz\\certs\\ca.pem"
        },
        "openrgb": [{ "host": "192.168.7.40", "port": 6742 }],
        "network_lights": [{
            "id": "nanoleaf:S19124C8036", "kind": "nanoleaf", "name": "Annas Schlafzimmer", "host": "192.168.7.77",
            "port": 16021, "token": "tQ8mZk2LrX5nV9pB3cW7yD1fH6jS4aGe"
        }],
        "games": {
            // An older version's setting, which this one no longer reads.
            "star_citizen": { "passphrase": "open sesame" },
            "war_thunder": { "player_name": "xX_AnnaAce_Xx", "game_logs": "D:\\Spiele\\War Thunder" },
            "companions": [{ "name": "Trainer", "program": "C:\\Tools\\cheat.exe", "args": "--key=abc987", "games": ["witcher3.exe"] }],
            "chroma": { "blocked": ["Mein Geheimes Spiel.exe"] },
            "auto_profiles": [{ "process": "witcher3.exe", "profile": "Annas Spiele" }]
        },
        "devices": {
            "corsair_lighting_node:1b1c:0c10:0A1B2C3D4E5F": { "name": "Annas Gehäuse", "options": { "rate": 60 } }
        },
        "active_profile": "Annas Spiele",
        "profiles": { "Annas Spiele": { "layers": [] } },
        "smbus": { "pawnio_module_dir": "C:\\Users\\Anna Kurz\\Downloads\\pawnio" }
    });
    let private = vec![
        "192.168.7", "WXYZ", "ghp_", "annakurz", "fritz", "annas-mqtt", "correct horse", "Anna", "anna", "9f3a11c2", "S19124C8036",
        "tQ8mZk2L", "sesame", "AnnaAce", "Spiele", "Trainer", "cheat", "abc987", "witcher", "Geheimes", "0A1B2C3D4E5F", "Downloads",
    ];
    (serde_json::from_value(config).unwrap(), private)
}

#[test]
fn a_settings_file_full_of_secrets_gives_a_report_without_them() {
    let (config, private) = private_config();
    assert!(config.unreadable.is_empty());
    let report = report(&config, "");
    let text = report.text(&[]);
    for p in &private {
        assert!(!text.contains(p), "{p} is in the report:\n{text}");
    }
    // What a maintainer needs is there.
    for shown in [
        "bind: [address ", "]:7733\n", "pairing_code: [set]\n", "mqtt.enabled: true\n", "mqtt.password: [set]\n",
        "network_lights[0].kind: nanoleaf\n", "network_lights[0].port: 16021\n", "network_lights[0].id: nanoleaf:[serial ",
        "devices[corsair_lighting_node:1b1c:0c10:[serial ", ".options[rate]: 60\n", "games.companions: (1 entry)\n",
    ] {
        assert!(text.contains(shown), "{shown} is missing:\n{text}");
    }
}

#[test]
fn the_log_names_nothing_of_the_settings() {
    let (config, private) = private_config();
    let log = "\
2026-12-24T10:00:00.000Z  INFO candela: control website: http://192.168.7.21:7733/
2026-12-24T10:00:01.000Z  WARN candela_net::nanoleaf: Annas Schlafzimmer: http://192.168.7.77:16021/api/v1/tQ8mZk2LrX5nV9pB3cW7yD1fH6jS4aGe/state: timeout
2026-12-24T10:00:02.000Z  WARN candela::mqtt::bridge: Home Assistant: homeassistant.fritz.box refused annas-mqtt with correct horse
2026-12-24T10:00:03.000Z  INFO candela::profiles: auto-profile: witcher3 runs; profile \"Annas Spiele\"
2026-12-24T10:00:04.000Z  WARN candela::devices::worker: Annas Gehäuse (0A1B2C3D4E5F): unplugged
2026-12-24T10:00:05.000Z  INFO candela::companions: started cheat.exe with its game
2026-12-24T10:00:05.500Z  INFO candela::chroma::corsair::server: Corsair SDK: Mein Geheimes Spiel.exe (process 12) connected
2026-12-24T10:00:06.000Z  WARN candela::update: C:\\Users\\Anna Kurz\\Downloads\\x.zip could not be read (code WXYZ-7788)
";
    let text = report(&config, log).text(&["settings".to_string()]);
    for p in &private {
        assert!(!text.contains(p), "{p} is in the report:\n{text}");
    }
    assert!(text.contains("== Log ==") && !text.contains("== Settings =="));
    assert!(text.contains("unplugged") && text.contains("timeout") && text.contains("candela::companions: (text left out)"), "{text}");
}

/// The settings of somebody whose lamp, look and sensor have short or everyday names.
/// The rest of what they had is gone from the settings, but not from the log.
fn short_names() -> (Config, Vec<&'static str>) {
    let config = json!({
        "network_lights": [{ "id": "wled:mias-regal", "kind": "wled", "name": "Mia", "host": "mias-regal", "port": 80 }],
        "openrgb": [{ "host": "lenas-pc", "port": 6742 }],
        "devices": { "openrgb:lenas-pc:6742:lenas-tastatur": { "name": "Lenas Tasten" } },
        "calculated_sensors": [{ "id": "lenas_delta", "name": "Lenas Delta", "kind": "offset", "inputs": ["cpu.temp"] }],
        "profiles": { "Lenas Abend": { "layers": [] }, "Jo": { "layers": [] } },
        "active_profile": "Jo"
    });
    let config: Config = serde_json::from_value(config).unwrap();
    assert!(config.unreadable.is_empty(), "{:?}", config.unreadable);
    (config, vec!["Mia", "mia", "Lena", "lena", "Jo", "Witcher", "Kopfh", "AirPods", "broker", "localhost:9"])
}

/// What a log can hold of them, as this version writes it.
const NAMES_IN_LINES: &str = r#"
2026-12-24T10:00:00.000Z  WARN candela::devices::worker: "Mia": I/O error: "Mia" doesn't answer (connection refused)
2026-12-24T10:00:01.000Z  INFO candela::devices::worker: "Lenas Zimmer": starting it again in 1.0 s (attempt 3)
2026-12-24T10:00:02.000Z  WARN candela::mqtt: Home Assistant: cannot reach "lenas-broker.localhost:9": connection refused
2026-12-24T10:00:03.000Z  WARN candela::web::local_auth: refused "/api/profiles/Lenas%20Abend/activate" without the token
2026-12-24T10:00:04.000Z  INFO candela_audio::capture: listening to "Kopfhörer (Lenas AirPods Pro)"
2026-12-24T10:00:05.000Z  INFO candela::profiles: automatic rule: "The Witcher [program 1].exe" is running; profile "Lenas alter Abend"
2026-12-24T10:00:06.000Z  INFO candela::profiles: automatic rule: "Lenas Joystick" is plugged in; profile "Jo"
2026-12-24T10:00:07.000Z  INFO candela::web: calculated sensor "Lenas \"Delta\"" added (calc.lenas_delta), sensor:calc/lenas_alt too
2026-12-24T10:00:08.000Z  WARN candela::devices: openrgb:lenas-pc:6742:lenas-tastatur is gone; so is wled:mias-regal
2026-12-24T10:00:09.000Z  INFO candela::render: Mia follows Jo, by /api/profiles/lenas%20abend
"#;

#[test]
fn short_removed_and_encoded_names_stay_out() {
    let (config, private) = short_names();
    let text = report(&config, NAMES_IN_LINES).text(&[]);
    for p in &private {
        assert!(!text.contains(p), "{p} is in the report:\n{text}");
    }
    // What happened still shows.
    for shown in [
        "\"…\": I/O error: \"…\" doesn't answer (connection refused)", "\"…\": starting it again in 1.0 s (attempt 3)",
        "cannot reach \"…\": connection refused", "refused \"…\" without the token", "listening to \"…\"",
        "automatic rule: \"…\" is running", "sensor:calc/[name ", "openrgb:[address ",
    ] {
        assert!(text.contains(shown), "{shown} is missing:\n{text}");
    }
}

/// Up to 0.2.0-beta.2 names had no quotes, and one that isn't in the settings any more
/// can't be told from the words around it: of those lines only the hardware's show.
#[test]
fn the_lines_of_older_versions_stay_out() {
    let (config, private) = short_names();
    let older: String = NAMES_IN_LINES.lines().map(|l| l.replace("00Z ", "00123Z ").replace('"', "") + "\n").collect();
    let hardware = "2026-12-23T10:00:00.123456Z  WARN candela_drivers::nzxt: Kraken: write timed out after 12 ms\n";
    let text = report(&config, &format!("{older}{hardware}")).text(&[]);
    for p in &private {
        assert!(!text.contains(p), "{p} is in the report:\n{text}");
    }
    assert!(text.contains("candela::devices::worker: (an older version's line, left out)"), "{text}");
    assert!(text.contains("Kraken: write timed out after 12 ms"), "{text}");
}

/// A light on the network goes by the name it has at home, whatever its maker: the log
/// and the errors have it in quotes.
#[test]
fn every_light_on_the_network_is_named_by_somebody() {
    for kind in candela_net::NetKind::ALL {
        assert!(candela_core::device::named_by_somebody(&format!("{}:x", kind.id())), "{}", kind.id());
    }
}

#[test]
fn what_could_not_be_read_shows_only_by_its_setting() {
    let config: Config = serde_json::from_value(json!({
        "unreadable": [
            { "path": "/profiles/Annas Spiele/layers/0", "value": { "type": "Annas" }, "error": "unknown variant `Annas`" },
            { "path": "/Annas own/x", "value": 1 }
        ]
    }))
    .unwrap();
    let text = report(&config, "").text(&[]);
    assert!(text.contains("unreadable: (2 entries)\nunreadable in: profiles\n") && !text.contains("Annas"), "{text}");
}

#[test]
fn threads_named_after_a_light_go_by_what_they_are() {
    let used = [("dev-Annas Schla", 5.0), ("dev-UNI HUB SL-", 3.0), ("net-nanoleaf:S1", 2.0), ("render", 1.0), ("fans", 0.0)];
    let load = parts::Load::of(used.iter().map(|(name, pct)| (name.to_string(), *pct)));
    let text = parts::threads(&load, &["UNI HUB SL-INF".into()]);
    let lines: Vec<&str> = text.lines().skip(1).map(str::trim).collect();
    assert_eq!(lines, ["5.0 %  dev", "3.0 %  dev-UNI HUB SL-", "2.0 %  net", "1.0 %  render", "under 0.1 %: 1 others"]);
}

#[test]
fn the_graphics_handles_and_the_nvidia_process_are_beside_the_threads() {
    let status = candela_smbus::card_bus::client::Status { process: 77, processes: 3, failed: 1, calls: 41_000 };
    let load = parts::Load::of(std::iter::empty()).with(4_200_000, status);
    let text = parts::threads(&load, &[]);
    let lines: Vec<&str> = text.lines().skip(1).collect();
    assert_eq!(
        lines[..2],
        [
            "4200000 graphics handles of 16777216",
            "NVIDIA I2C process: process 77, 41000 calls, number 3, 1 failed"
        ]
    );
}

#[test]
fn it_fits_into_an_issue() {
    let (mut config, _) = private_config();
    for i in 0..2000 {
        config.devices.insert(format!("demo:{i}"), config.devices.values().next().unwrap().clone());
    }
    let line = "2026-12-24T10:00:00.000Z  INFO candela::fans: a line of the log that is about as long as they are\n";
    let text = report(&config, &line.repeat(5000)).text(&[]);
    let length = text.chars().count();
    assert!((40_000..62_000).contains(&length), "{length}");
    assert!(text.contains(" more lines)"));
    assert!(report(&Config::default(), "").text(&[]).contains("== Settings ==\nall at Candela's defaults\n"));
}

#[test]
fn programs_candela_knows_show_by_name() {
    assert!(known_program("iCUE") && known_program("candela-app") && known_program("svchost"));
    assert!(!known_program("witcher3") && !known_program(""));
}
