//! What quick control did, in words: the note a hotkey leaves on the screen, its last
//! result on the Keybinds page, and what `candela do` prints. The note is on the user's
//! screen as the website is, so it speaks the website's five languages; the words are
//! those of `web/js/i18n/`.
//!
//! A refusal's own sentence is English ([`Refused`]); the ones a key press can bring are
//! in [`REFUSALS`], and any other is shown as it is.

use super::microphone::NO_MICROPHONE;
use super::{DEMO_MICROPHONES, DEMO_SONGS, Display, Done, NO_ANSWER, NO_COUNTDOWN, Refused};
use crate::fans::cooling;
use crate::gpu::refusals;
use crate::hotkeys::send;
use crate::language::Text;
pub use crate::language::Lang;
use crate::monitor_light;
use candela_audio::MediaCommand;

const LIGHTING_ON: Text = ["Lighting on", "Beleuchtung an", "Éclairage allumé", "Iluminación encendida", "Iluminação ligada"];
const LIGHTING_OFF: Text = ["Lighting off", "Beleuchtung aus", "Éclairage éteint", "Iluminación apagada", "Iluminação desligada"];
const BRIGHTNESS: Text = ["Brightness {} %", "Helligkeit {} %", "Luminosité {} %", "Brillo {} %", "Brilho {} %"];
const PROFILE: Text = ["Profile: {}", "Profil: {}", "Profil : {}", "Perfil: {}", "Perfil: {}"];
const COOLING: Text = ["Cooling: {}", "Kühlung: {}", "Refroidissement : {}", "Refrigeración: {}", "Resfriamento: {}"];
const QUIET: Text = ["Quiet", "Leise", "Silencieux", "Silencioso", "Silencioso"];
const BALANCED: Text = ["Balanced", "Ausgewogen", "Équilibré", "Equilibrado", "Equilibrado"];
const PERFORMANCE: Text = ["Performance", "Leistung", "Performances", "Rendimiento", "Desempenho"];
const CUSTOM: Text = ["Custom", "Benutzerdefiniert", "Personnalisé", "Personalizado", "Personalizado"];
/// The channels the running profile kept as they were: `{profile}`, `{channels}`.
const KEPT: Text = [
    "“{profile}” keeps {channels}",
    "„{profile}“ behält {channels}",
    "« {profile} » garde {channels}",
    "«{profile}» mantiene {channels}",
    "“{profile}” mantém {channels}",
];
const WAVE_LINK: Text = [
    "Wave Link: effects switched on again",
    "Wave Link: Effekte wieder eingeschaltet",
    "Wave Link : effets réactivés",
    "Wave Link: efectos activados de nuevo",
    "Wave Link: efeitos ligados de novo",
];
const STOCK: Text = [
    "Graphics cards back at stock clocks",
    "Grafikkarten wieder mit Standardtakt",
    "Cartes graphiques revenues à leurs fréquences d’origine",
    "Tarjetas gráficas de nuevo con sus frecuencias de fábrica",
    "Placas de vídeo de volta às frequências de fábrica",
];
const NOT_STOCK: Text = [
    "Not back at stock clocks: {}",
    "Nicht wieder mit Standardtakt: {}",
    "Pas revenu aux fréquences d’origine : {}",
    "Sin sus frecuencias de fábrica: {}",
    "Ainda fora das frequências de fábrica: {}",
];
const LOOK: Text = ["Look: {}", "Look: {}", "Ambiance : {}", "Estilo: {}", "Visual: {}"];
const NO_LOOK: Text = [
    "The profile’s own lighting again",
    "Wieder die Beleuchtung des Profils",
    "De nouveau l’éclairage du profil",
    "De nuevo la iluminación del perfil",
    "De volta à iluminação do perfil",
];
const PRESET: Text = ["GPU preset: {}", "GPU-Preset: {}", "Préréglage GPU : {}", "Preajuste de GPU: {}", "Predefinição da GPU: {}"];
const DISPLAY: Text = [
    "On-screen display on",
    "Bildschirmanzeige an",
    "Affichage à l’écran activé",
    "Superposición en pantalla activada",
    "Sobreposição na tela ligada",
];
const NO_DISPLAY: Text = [
    "On-screen display off",
    "Bildschirmanzeige aus",
    "Affichage à l’écran désactivé",
    "Superposición en pantalla desactivada",
    "Sobreposição na tela desligada",
];
const DISPLAY_WAITS: Text = [
    "On-screen display on, but not over this program",
    "Bildschirmanzeige an, aber nicht über diesem Programm",
    "Affichage à l’écran activé, mais pas sur ce programme",
    "Superposición en pantalla activada, pero no sobre este programa",
    "Sobreposição na tela ligada, mas não sobre este programa",
];
const STAYS_ON: Text = [
    "Cancelled: the PC stays on",
    "Abgebrochen: Der PC bleibt an",
    "Annulé : le PC reste allumé",
    "Cancelado: el PC sigue encendido",
    "Cancelado: o PC continua ligado",
];
const KEY_PRESSED: Text = ["Key pressed", "Taste gedrückt", "Touche enfoncée", "Tecla pulsada", "Tecla pressionada"];
const MUTED: Text = ["{}: muted", "{}: stumm", "{} : son coupé", "{}: silenciado", "{}: sem som"];
const NOT_MUTED: Text = ["{}: on", "{}: an", "{} : son activé", "{}: activado", "{}: com som"];
const MICROPHONE: Text = ["Microphone on", "Mikrofon an", "Microphone activé", "Micrófono activado", "Microfone ligado"];
const NO_MIC: Text = ["Microphone muted", "Mikrofon stumm", "Microphone coupé", "Micrófono silenciado", "Microfone mudo"];
const VOLUME: Text = ["Volume {} %", "Lautstärke {} %", "Volume {} %", "Volumen {} %", "Volume {} %"];
const NO_SOUND: Text = ["Sound off", "Ton aus", "Son coupé", "Sonido desactivado", "Som desligado"];
const PLAY: Text = ["Play/Pause", "Wiedergabe/Pause", "Lecture/Pause", "Reproducir/Pausa", "Reproduzir/Pausar"];
const NEXT: Text = ["Next track", "Nächster Titel", "Piste suivante", "Pista siguiente", "Próxima faixa"];
const PREVIOUS: Text = ["Previous track", "Voriger Titel", "Piste précédente", "Pista anterior", "Faixa anterior"];
const MONITORS: Text = [
    "Monitor brightness {} %",
    "Monitorhelligkeit {} %",
    "Luminosité des écrans {} %",
    "Brillo de los monitores {} %",
    "Brilho dos monitores {} %",
];
const HOLD: Text = [
    "Microphone muted: hold the key to talk",
    "Mikrofon stumm: Halte die Taste, um zu sprechen",
    "Microphone coupé : maintenez la touche pour parler",
    "Micrófono silenciado: mantén pulsada la tecla para hablar",
    "Microfone mudo: segure a tecla para falar",
];

const TALK_SWITCH: Text = [
    "Windows hides this key while you hold it (a window with administrator rights is in front): this press turned the microphone on; press it again to mute",
    "Windows verbirgt diese Taste, solange du sie hältst (ein Fenster mit Administratorrechten ist vorn): Dieser Druck hat das Mikrofon eingeschaltet; drück sie noch einmal, um es stummzuschalten",
    "Windows cache cette touche tant que vous la maintenez (une fenêtre avec les droits d’administrateur est au premier plan) : cet appui a allumé le micro ; appuyez de nouveau pour le couper",
    "Windows oculta esta tecla mientras la mantienes (hay delante una ventana con derechos de administrador): esta pulsación encendió el micrófono; púlsala otra vez para silenciarlo",
    "O Windows esconde esta tecla enquanto você a segura (uma janela com direitos de administrador está na frente): este toque ligou o microfone; toque de novo para silenciá-lo",
];

const TALK_NO_KEY: Text = [
    "The microphone is muted; its key isn't connected",
    "Das Mikrofon ist stumm; seine Taste ist nicht angeschlossen",
    "Le micro est coupé ; sa touche n’est pas branchée",
    "El micrófono está silenciado; su tecla no está conectada",
    "O microfone está mudo; a tecla dele não está conectada",
];

/// The refusals a key press can bring, each after its English sentence.
const REFUSALS: &[(&str, [&str; 4])] = &[
    (send::OWN, [
        "Diese Taste ist selbst ein Hotkey von Candela, deshalb kann Candela sie nicht drücken",
        "Cette touche est elle-même un raccourci de Candela : Candela ne peut pas l’enfoncer",
        "Esa tecla es un atajo del propio Candela, así que Candela no puede pulsarla",
        "Essa tecla é um atalho do próprio Candela, por isso o Candela não pode pressioná-la",
    ]),
    (send::NOT_TAKEN, [
        "Windows hat den Tastendruck nicht angenommen",
        "Windows n’a pas accepté l’appui sur la touche",
        "Windows no aceptó la pulsación",
        "O Windows não aceitou o pressionamento da tecla",
    ]),
    (cooling::NOTHING_BEFORE, [
        "Kein Lüfter und keine Pumpe lief vor einem Kühlprofil anders",
        "Aucun ventilateur ni aucune pompe ne tournait autrement avant un profil de refroidissement",
        "Ningún ventilador ni bomba funcionaba de otra forma antes de un perfil de refrigeración",
        "Nenhuma ventoinha ou bomba rodava de outro jeito antes de um perfil de resfriamento",
    ]),
    (cooling::NONE_CONTROLLED, [
        "Candela steuert noch keinen Lüfter und keine Pumpe: Richte sie zuerst auf der Seite Kühlung ein",
        "Candela ne pilote encore ni ventilateur ni pompe : configurez-les d’abord sur la page Refroidissement",
        "Candela aún no controla ningún ventilador ni bomba: configúralos primero en la página Refrigeración",
        "O Candela ainda não controla nenhuma ventoinha ou bomba: configure-as primeiro na página Resfriamento",
    ]),
    (NO_COUNTDOWN, [
        "Es läuft kein Countdown",
        "Aucun compte à rebours n’est en cours",
        "No hay ninguna cuenta atrás en marcha",
        "Não há nenhuma contagem regressiva em andamento",
    ]),
    (NO_MICROPHONE, [
        "Dieser PC hat kein Mikrofon",
        "Ce PC n’a pas de microphone",
        "Este PC no tiene micrófono",
        "Este PC não tem microfone",
    ]),
    (candela_audio::NO_OUTPUT, [
        "Dieser PC hat kein Wiedergabegerät",
        "Ce PC n’a aucun périphérique de sortie audio",
        "Este PC no tiene ningún dispositivo de salida de audio",
        "Este PC não tem nenhum dispositivo de saída de áudio",
    ]),
    (candela_audio::NOTHING_PLAYS, [
        "Kein Programm spielt gerade etwas ab",
        "Aucun programme ne lit quoi que ce soit",
        "Ningún programa está reproduciendo nada",
        "Nenhum programa está reproduzindo nada",
    ]),
    (candela_audio::NOT_TAKEN, [
        "Das Programm, das gerade abspielt, kann das jetzt nicht",
        "Le programme en cours de lecture ne peut pas le faire maintenant",
        "El programa que reproduce no puede hacerlo ahora",
        "O programa que está reproduzindo não pode fazer isso agora",
    ]),
    (NO_ANSWER, [
        "Der Player hat nicht geantwortet",
        "Le lecteur n’a pas répondu",
        "El reproductor no ha respondido",
        "O player não respondeu",
    ]),
    (DEMO_SONGS, [
        "Die Titel der Demo lassen sich nicht steuern",
        "Les morceaux de la démo ne se commandent pas",
        "Las canciones de la demostración no se pueden controlar",
        "As músicas da demonstração não podem ser controladas",
    ]),
    (monitor_light::NONE_ANSWERS, [
        "Kein Monitor lässt Candela seine Helligkeit einstellen",
        "Aucun écran ne laisse Candela régler sa luminosité",
        "Ningún monitor deja que Candela ajuste su brillo",
        "Nenhum monitor deixa o Candela ajustar seu brilho",
    ]),
    (monitor_light::NOT_HERE, [
        "Die Helligkeit von Monitoren lässt sich auf diesem System nicht einstellen",
        "La luminosité des écrans ne se règle pas sur ce système",
        "En este sistema no se puede ajustar el brillo de los monitores",
        "Neste sistema não dá para ajustar o brilho dos monitores",
    ]),
    (DEMO_MICROPHONES, [
        "Die Demo lässt die Mikrofone dieses PCs in Ruhe",
        "La démo ne touche pas aux microphones de ce PC",
        "La demostración no toca los micrófonos de este PC",
        "A demonstração não mexe nos microfones deste PC",
    ]),
    (candela_audio::wavelink::NOT_RUNNING, [
        "Wave Link läuft nicht.",
        "Wave Link n’est pas lancé.",
        "Wave Link no se está ejecutando.",
        "O Wave Link não está em execução.",
    ]),
    (refusals::CARD_GONE, [
        "Diese Grafikkarte ist gerade nicht da",
        "Cette carte graphique n’est pas là pour le moment",
        "Esta tarjeta gráfica no está disponible ahora",
        "Esta placa de vídeo não está disponível agora",
    ]),
    (refusals::NOT_BEFORE, [
        "Wende dieses Preset zuerst auf der Seite Leistung an: Mit diesem Treiber war es noch nicht auf der Karte",
        "Appliquez d’abord ce préréglage sur la page Performances : la carte ne l’a pas encore eu avec ce pilote",
        "Aplica primero este preajuste en la página Rendimiento: la tarjeta aún no lo ha tenido con este controlador",
        "Aplique primeiro esta predefinição na página Desempenho: a placa ainda não a usou com este driver",
    ]),
    (refusals::ASKS_FIRST, [
        "Die Seite Leistung hat eine Frage zu dieser Karte: Beantworte sie dort zuerst",
        "La page Performances a une question sur cette carte : répondez-y d’abord",
        "La página Rendimiento tiene una pregunta sobre esta tarjeta: respóndela primero allí",
        "A página Desempenho tem uma pergunta sobre esta placa: responda primeiro lá",
    ]),
    (refusals::AFTER_CRASH, [
        "Der PC ging nicht sauber aus, während GPU-Werte galten: Wende zuerst Werte auf der Seite Leistung an",
        "Le PC ne s’est pas arrêté correctement avec des valeurs GPU appliquées : appliquez d’abord des valeurs sur la page Performances",
        "El PC no se apagó bien mientras había valores de GPU aplicados: aplica primero valores en la página Rendimiento",
        "O PC não foi desligado corretamente com valores de GPU aplicados: aplique primeiro valores na página Desempenho",
    ]),
    (refusals::START_SWITCH, [
        "Candela ist ohne GPU-Werte gestartet: Bis zum nächsten Start wendet es keine an",
        "Candela a démarré sans valeurs GPU : il n’en applique aucune avant son prochain démarrage",
        "Candela se inició sin valores de GPU: no aplica ninguno hasta su próximo inicio",
        "O Candela iniciou sem valores de GPU: não aplica nenhum até o próximo início",
    ]),
];

/// The short names of the friendly signals ([`super::short_name`]), as the website's
/// readings say them; the first of each is the English one.
const SHORT_NAMES: [Text; 20] = [
    ["CPU", "CPU", "CPU", "CPU", "CPU"],
    ["CPU load", "CPU-Auslastung", "Charge du CPU", "Carga de la CPU", "Carga da CPU"],
    ["CPU power", "CPU-Leistung", "Puissance du CPU", "Potencia de la CPU", "Potência da CPU"],
    ["CPU clock", "CPU-Takt", "Fréquence du CPU", "Frecuencia de la CPU", "Frequência da CPU"],
    ["GPU", "GPU", "GPU", "GPU", "GPU"],
    ["GPU hot spot", "GPU-Hotspot", "Point chaud du GPU", "Punto caliente de la GPU", "Ponto quente da GPU"],
    ["GPU memory", "GPU-Speicher", "Mémoire du GPU", "Memoria de la GPU", "Memória da GPU"],
    ["GPU load", "GPU-Auslastung", "Charge du GPU", "Carga de la GPU", "Carga da GPU"],
    ["GPU power", "GPU-Leistung", "Puissance du GPU", "Potencia de la GPU", "Potência da GPU"],
    ["GPU clock", "GPU-Takt", "Fréquence du GPU", "Frecuencia de la GPU", "Frequência da GPU"],
    ["GPU fan", "GPU-Lüfter", "Ventilateur du GPU", "Ventilador de la GPU", "Ventoinha da GPU"],
    ["Memory", "Arbeitsspeicher", "Mémoire vive", "Memoria", "Memória"],
    ["Drives", "Laufwerke", "Disques", "Unidades", "Unidades"],
    ["Fullest volume", "Vollstes Volume", "Volume le plus rempli", "Volumen más lleno", "Volume mais cheio"],
    ["Disk read", "Laufwerke: Lesen", "Disques : lecture", "Unidades: lectura", "Unidades: leitura"],
    ["Disk write", "Laufwerke: Schreiben", "Disques : écriture", "Unidades: escritura", "Unidades: gravação"],
    ["Download", "Download", "Réception", "Descarga", "Download"],
    ["Upload", "Upload", "Envoi", "Subida", "Upload"],
    ["Battery", "Akku", "Batterie", "Batería", "Bateria"],
    ["Coolant", "Kühlmittel", "Liquide", "Líquido", "Líquido"],
];

/// A friendly signal's short name in `lang`, from its English one; `None` for others.
pub(crate) fn short_name(english: &str, lang: Lang) -> Option<&'static str> {
    SHORT_NAMES.iter().find(|t| t[0] == english).map(|t| lang.of_text(t))
}

/// What an action did: "Profile: Gaming".
pub fn done(lang: Lang, done: &Done) -> String {
    let say = |text: &Text| lang.of_text(text).to_string();
    let with = |text: &Text, what: &str| lang.of_text(text).replace("{}", what);
    match done {
        Done::Lighting(on) => say(if *on { &LIGHTING_ON } else { &LIGHTING_OFF }),
        Done::Brightness(percent) => with(&BRIGHTNESS, &percent.to_string()),
        Done::Profile(name) => with(&PROFILE, name),
        Done::Cooling(preset, kept) => {
            let name = match preset.as_str() {
                "quiet" => lang.of_text(&QUIET),
                "balanced" => lang.of_text(&BALANCED),
                "performance" => lang.of_text(&PERFORMANCE),
                "custom" => lang.of_text(&CUSTOM),
                other => other,
            };
            let said = with(&COOLING, name);
            match kept {
                Some(k) => {
                    let keeps = lang.of_text(&KEPT).replace("{profile}", &k.profile).replace("{channels}", &k.channels.join(", "));
                    format!("{said}; {keeps}")
                }
                None => said,
            }
        }
        Done::WaveLink => say(&WAVE_LINK),
        Done::GpuStock(left) if left.is_empty() => say(&STOCK),
        Done::GpuStock(left) => with(&NOT_STOCK, &left.join(", ")),
        Done::Look(Some(name)) => with(&LOOK, name),
        Done::Look(None) => say(&NO_LOOK),
        Done::GpuPreset(name) => with(&PRESET, name),
        Done::Display(Display::Shown) => say(&DISPLAY),
        Done::Display(Display::Hidden) => say(&NO_DISPLAY),
        Done::Display(Display::Waiting) => say(&DISPLAY_WAITS),
        Done::ShutdownCancelled => say(&STAYS_ON),
        Done::Key => say(&KEY_PRESSED),
        Done::Channel { name, muted } => with(if *muted { &MUTED } else { &NOT_MUTED }, name),
        Done::Microphone(on) => say(if *on { &MICROPHONE } else { &NO_MIC }),
        Done::Volume(Some(percent)) => with(&VOLUME, &percent.to_string()),
        Done::Volume(None) => say(&NO_SOUND),
        Done::Media(MediaCommand::PlayPause) => say(&PLAY),
        Done::Media(MediaCommand::Next) => say(&NEXT),
        Done::Media(MediaCommand::Previous) => say(&PREVIOUS),
        // One number where they are all the same.
        Done::MonitorBrightness(levels) => {
            let mut levels: Vec<String> = levels.iter().map(u32::to_string).collect();
            levels.dedup();
            with(&MONITORS, &levels.join(" / "))
        }
    }
}

/// What the first use of hold to talk leaves behind.
pub fn hold_to_talk(lang: Lang) -> String {
    lang.of_text(&HOLD).to_string()
}

/// Hold to talk works as a switch: Windows hides its key while it is held.
pub fn talk_switch(lang: Lang) -> String {
    lang.of_text(&TALK_SWITCH).to_string()
}

/// Hold to talk keeps the microphone muted, and the device with its key is gone.
pub fn talk_without_key(lang: Lang) -> String {
    lang.of_text(&TALK_NO_KEY).to_string()
}

/// Why an action wasn't done.
pub fn refused(lang: Lang, why: &Refused) -> String {
    let english = why.to_string();
    let others = REFUSALS.iter().find(|(said, _)| *said == english).map(|(_, others)| others);
    match (lang, others) {
        (Lang::En, _) | (_, None) => english,
        (_, Some(others)) => others[lang as usize - 1].to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_done_is_said_in_each_language() {
        assert_eq!(done(Lang::En, &Done::Profile("Gaming".into())), "Profile: Gaming");
        assert_eq!(done(Lang::De, &Done::Cooling("quiet".into(), None)), "Kühlung: Leise");
        let kept = cooling::Kept { profile: "Gaming".into(), channels: vec!["Pump".into(), "Fan 1".into()] };
        assert_eq!(done(Lang::En, &Done::Cooling("custom".into(), Some(kept))), "Cooling: Custom; “Gaming” keeps Pump, Fan 1");
        assert_eq!(done(Lang::Fr, &Done::Brightness(30)), "Luminosité 30\u{a0}%");
        assert_eq!(done(Lang::En, &Done::GpuStock(vec!["RTX 5090".into(), "Arc B580".into()])), "Not back at stock clocks: RTX 5090, Arc B580");
        assert_eq!(done(Lang::Es, &Done::Channel { name: "Spotify".into(), muted: true }), "Spotify: silenciado");
        assert_eq!(done(Lang::En, &Done::MonitorBrightness(vec![70, 70])), "Monitor brightness 70\u{a0}%");
        assert_eq!(done(Lang::De, &Done::MonitorBrightness(vec![70, 40])), "Monitorhelligkeit 70 / 40\u{a0}%");
        assert_eq!(hold_to_talk(Lang::Pt), "Microfone mudo: segure a tecla para falar");
        assert_eq!(talk_without_key(Lang::En), "The microphone is muted; its key isn't connected");
    }

    #[test]
    fn a_refusal_keeps_its_own_words_where_there_are_no_others() {
        let known = Refused::NotFound(cooling::NONE_CONTROLLED.into());
        assert!(refused(Lang::De, &known).starts_with("Candela steuert noch keinen"));
        assert_eq!(refused(Lang::En, &known), cooling::NONE_CONTROLLED);
        assert_eq!(refused(Lang::De, &Refused::Invalid("odd".into())), "odd");
        for (english, others) in REFUSALS {
            assert!(others.iter().all(|o| !o.is_empty() && o != english), "{english}");
        }
    }
}
