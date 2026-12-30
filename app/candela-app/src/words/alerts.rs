//! What the app says around an alert: its notification, the introduction of those and
//! the tooltip.

use super::{Lang, Text};

const LASTED: Text = ["it lasted {time}", "Dauer: {time}", "durée\u{a0}: {time}", "duró {time}", "durou {time}"];
const INTRO_TITLE: Text = [
    "Alerts show up here",
    "Warnungen erscheinen hier",
    "Les alertes s’affichent ici",
    "Las alertas aparecen aquí",
    "Os alertas aparecem aqui",
];
const INTRO_TEXT: Text = [
    "Choose Allow when Windows asks, and they show in games too.",
    "Wähle „Zulassen“, wenn Windows fragt, dann erscheinen sie auch in Spielen.",
    "Choisissez «\u{a0}Autoriser\u{a0}» quand Windows le demande, et elles s’affichent aussi dans les jeux.",
    "Elige «Permitir» cuando Windows pregunte, y aparecerán también en los juegos.",
    "Escolha “Permitir” quando o Windows perguntar, e eles aparecem também nos jogos.",
];
const ONE_ALERT: Text = ["alert: {name}", "Warnung: {name}", "alerte\u{a0}: {name}", "alerta: {name}", "alerta: {name}"];
const ALERTS_ON: Text = [
    "{n} alerts are on",
    "{n} Warnungen aktiv",
    "{n} alertes actives",
    "{n} alertas activas",
    "{n} alertas ativos",
];
const LIGHTS_OFF: Text = ["lighting off", "Beleuchtung aus", "éclairage éteint", "iluminación apagada", "iluminação desligada"];
const SHUTS_DOWN: Text = [
    "the PC shuts down in {time}",
    "der PC fährt in {time} herunter",
    "le PC s’éteint dans {time}",
    "el PC se apaga en {time}",
    "o PC desliga em {time}",
];
const SLEEPS: Text = [
    "the PC goes to sleep in {time}",
    "der PC wechselt in {time} in den Energiesparmodus",
    "le PC se met en veille dans {time}",
    "el PC se suspende en {time}",
    "o PC entra em suspensão em {time}",
];

impl Lang {
    /// "it lasted 3 s".
    pub fn lasted(self, seconds: f64) -> String {
        let space = if self == Lang::En { ' ' } else { '\u{a0}' };
        self.say(&LASTED, &[("time", &format!("{seconds:.0}{space}s"))])
    }

    /// The title and the text of the alerts' introduction.
    pub fn introduction(self) -> (&'static str, &'static str) {
        (self.of_text(&INTRO_TITLE), self.of_text(&INTRO_TEXT))
    }

    pub fn one_alert(self, name: &str) -> String {
        self.say(&ONE_ALERT, &[("name", name)])
    }

    pub fn lights_off(self) -> &'static str {
        self.of_text(&LIGHTS_OFF)
    }

    pub fn alerts_on(self, n: usize) -> String {
        self.say(&ALERTS_ON, &[("n", &n.to_string())])
    }

    /// "the PC shuts down in 0:45: Pump stopped".
    pub fn countdown(self, sleep: bool, clock: &str, alert: &str) -> String {
        let what = self.say(if sleep { &SLEEPS } else { &SHUTS_DOWN }, &[("time", clock)]);
        format!("{what}{} {alert}", self.colon())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_has_its_places_to_fill_in_in_every_language() {
        crate::words::tests::whole(&[LASTED, INTRO_TITLE, INTRO_TEXT, ONE_ALERT, ALERTS_ON, LIGHTS_OFF, SHUTS_DOWN, SLEEPS]);
    }

    #[test]
    fn the_texts_fit_windows_notifications() {
        for lang in Lang::ALL {
            let (title, text) = lang.introduction();
            assert!(title.chars().count() <= 63 && text.chars().count() <= 255, "{title}");
        }
        assert_eq!(Lang::De.lasted(3.0), "Dauer: 3\u{a0}s");
        assert_eq!(Lang::Fr.countdown(false, "0:45", "Pompe"), "le PC s’éteint dans 0:45\u{a0}: Pompe");
    }
}
