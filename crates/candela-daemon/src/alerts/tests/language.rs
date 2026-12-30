//! The alerts in the language on the screen: whole messages as the notification, the
//! history and the website show them, and the log, which stays English.

use super::*;

const NBSP: &str = "\u{a0}";

fn speak(rig: &Rig, language: &str) {
    lock(&rig.state.config).appearance.language = language.into();
}

fn active(rig: &Rig) -> Vec<(String, String)> {
    let live = live_view(&rig.state);
    let said = |a: &Value, key: &str| a[key].as_str().unwrap().replace(NBSP, "_");
    live["active"].as_array().unwrap().iter().map(|a| (said(a, "name"), said(a, "text"))).collect()
}

fn log_texts(rig: &Rig) -> Vec<String> {
    lock(&rig.state.alerts.log).iter().map(|e| e.text.replace(NBSP, "_")).collect()
}

#[test]
fn a_german_alert_from_its_start_to_its_end() {
    let hot = AlertRule { signal: "cpu.temp".into(), limit: 89.5, power: PowerAction::Shutdown, profile: Some("Red".into()), ..hot_rule(PowerAction::None) };
    let rig = Rig::new("german", false, vec![hot]);
    speak(&rig, "de");
    let round = |s, v| {
        lock(&rig.state.signals).set("cpu.temp", v);
        rig.round(s, None);
    };
    for s in 0..=5 {
        round(s, 91.5);
    }
    let live = live_view(&rig.state);
    assert_eq!(live["language"], "de");
    assert_eq!(active(&rig), [("Loop too warm".to_string(), "CPU-Temperatur: 91,5_°C, seit 5_s über 89,5_°C".to_string())]);
    assert!(cancel(&rig.state, Canceller::AnotherComputer));
    // (A temperature that jumps so far is believed after a few readings.)
    for s in 6..=12 {
        round(s, 60.0);
    }
    assert_eq!(
        log_texts(&rig),
        [
            "CPU-Temperatur: 91,5_°C, seit 5_s über 89,5_°C; solange gilt Profil „Red“",
            "Der PC fährt in 10_s herunter, wenn du nicht abbrichst",
            "abgebrochen (anderer Computer): Der PC bleibt an, solange diese Warnung anhält (kein Herunterfahren, bis sie endet und neu beginnt)",
            "CPU-Temperatur wieder bei 60_°C",
        ]
    );
    let events: Vec<String> = rig.state.history.queued().into_iter().map(|e| e.text.replace(NBSP, "_")).collect();
    assert!(events.iter().any(|t| t == "Loop too warm (beendet): CPU-Temperatur wieder bei 60_°C"), "{events:?}");
    // Another language: what was said stays as it was, what is on is said anew.
    speak(&rig, "fr");
    for s in 13..=25 {
        round(s, 95.0);
    }
    assert_eq!(active(&rig)[0].1, "Température du CPU_: 95_°C, au-dessus de 89,5_°C depuis 5_s");
    assert_eq!(log_texts(&rig)[3], "CPU-Temperatur wieder bei 60_°C");
}

#[test]
fn whole_messages_in_every_language() {
    let rig = Rig::new("languages", false, Vec::new());
    let fault = engine::Fault {
        device: "hub".into(),
        channel: "top".into(),
        name: "Top".into(),
        device_name: "Hub".into(),
        why: "device disconnected".into(),
    };
    let rule = |when| AlertRule { for_s: 0.0, when, ..hot_rule(PowerAction::None) };
    let say = |when, seen: engine::Seen| {
        Lang::ALL[1..].iter().map(|lang| started_text(&rig.state, *lang, &rule(when), &seen).replace(NBSP, "_")).collect::<Vec<_>>()
    };
    assert_eq!(
        say(Condition::Stalled, engine::Seen::Channels(vec!["Pump (AIO)".into(), "Rear (Hub)".into()])),
        [
            "steht still: Pump (AIO), Rear (Hub)",
            "à l’arrêt_: Pump (AIO), Rear (Hub)",
            "sin girar: Pump (AIO), Rear (Hub)",
            "sem girar: Pump (AIO), Rear (Hub)",
        ]
    );
    assert_eq!(
        say(Condition::NoControl, engine::Seen::Faults(vec![fault])),
        [
            "keine Kontrolle über Top (Hub): Gerät getrennt",
            "impossible de contrôler Top (Hub)_: appareil déconnecté",
            "no se puede controlar Top (Hub): dispositivo desconectado",
            "não é possível controlar Top (Hub): dispositivo desconectado",
        ]
    );
    assert_eq!(
        say(Condition::Critical, engine::Seen::TooHot(vec![(Part::Cpu, 96.5), (Part::Coolant, 61.0)])),
        [
            "zu heiß (CPU 96,5_°C, Kühlmittel 61_°C)",
            "trop chaud (CPU 96,5_°C, Liquide de refroidissement 61_°C)",
            "demasiado caliente (CPU 96,5_°C, Líquido refrigerante 61_°C)",
            "quente demais (CPU 96,5_°C, Líquido de arrefecimento 61_°C)",
        ]
    );
    let battery = AlertRule { signal: crate::batteries::LOWEST.into(), limit: 15.0, ..rule(Condition::Below) };
    let said = |f: &dyn Fn(Lang) -> String| Lang::ALL.iter().map(|lang| f(*lang).replace(NBSP, "_")).collect::<Vec<_>>();
    assert_eq!(
        said(&|lang| started_text(&rig.state, lang, &battery, &engine::Seen::Value(12.0))),
        ["a battery at 12 %", "ein Akku: 12_%", "une batterie_: 12_%", "una batería: 12_%", "uma bateria: 12_%"]
    );
    assert_eq!(
        said(&|lang| ended_text(&rig.state, lang, &battery, Some(100.0))),
        [
            "no battery in use is low any more",
            "kein Akku in Gebrauch ist mehr schwach",
            "plus aucune batterie utilisée n’est faible",
            "ya no hay ninguna batería en uso baja",
            "nenhuma bateria em uso está fraca agora",
        ]
    );
}

/// `/api/alerts` keeps the name as it is saved, for whoever changes the rule.
#[test]
fn a_default_alert_has_its_own_name_on_the_screen_only() {
    let rig = Rig::new("titles", false, default_rules());
    speak(&rig, "es");
    lock(&rig.state.signals).set("wireview.fault", 1.0);
    rig.round(0, None);
    let advice = "Cierra el juego, apaga el PC y comprueba que el conector de alimentación está encajado hasta el fondo.";
    let text = format!("fallo en el conector de alimentación de la tarjeta gráfica. {advice}");
    assert_eq!(active(&rig), [("Fallo del WireView".to_string(), text)]);
    let events = rig.state.history.queued();
    assert_eq!(events.last().unwrap().text, "Fallo del WireView: fallo en el conector de alimentación de la tarjeta gráfica");
    assert_eq!(lock(&rig.state.alerts.log)[0].name, "Fallo del WireView");
    assert_eq!(lock(&rig.state.config).alerts, default_rules(), "what is saved stays");
}
