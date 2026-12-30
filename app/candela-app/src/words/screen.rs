//! What a dashboard window says while it has no picture to show. The same words as the
//! website's page for browsers (`shell.screenWindow` in `web/js/i18n/`), but for
//! signing in, which the app does by itself.

use super::{Lang, Text, menu};
use crate::feed::Note;

const OFF: Text = [
    "Nothing to show: this screen is turned off, or has no dashboard.",
    "Nichts anzuzeigen: Dieses Display ist ausgeschaltet oder hat kein Dashboard.",
    "Rien à afficher\u{a0}: cet écran est éteint ou n’a pas de tableau de bord.",
    "Nada que mostrar: esta pantalla está apagada o no tiene panel.",
    "Nada para mostrar: esta tela está desligada ou não tem painel.",
];
const GONE: Text = [
    "This dashboard window isn't there any more. Add one again in Candela, on the Devices page.",
    "Dieses Dashboard-Fenster gibt es nicht mehr. Lege in Candela auf der Seite „Geräte“ ein neues an.",
    "Cette fenêtre de tableau de bord n’existe plus. Ajoutez-en une à nouveau dans Candela, sur la page Appareils.",
    "Esta ventana de panel ya no existe. Añade otra en Candela, en la página Dispositivos.",
    "Esta janela de painel não existe mais. Adicione outra no Candela, na página Dispositivos.",
];
const ANSWERED: Text = [
    "Candela answered HTTP {status}. Trying again…",
    "Candela hat mit HTTP {status} geantwortet. Neuer Versuch …",
    "Candela a répondu HTTP {status}. Nouvelle tentative…",
    "Candela respondió HTTP {status}. Reintentando…",
    "O Candela respondeu HTTP {status}. Tentando de novo…",
];
const WAITING: Text = [
    "Waiting for Candela…",
    "Warte auf Candela …",
    "En attente de Candela…",
    "Esperando a Candela…",
    "Aguardando o Candela…",
];
const NOT_SIGNED_IN: Text = [
    "This window isn't signed in to Candela. If it stays like this, choose \"{restart}\" in the menu of Candela's icon.",
    "Dieses Fenster ist nicht bei Candela angemeldet. Wenn das so bleibt, wähle „{restart}“ im Menü des Symbols im Infobereich.",
    "Cette fenêtre n’est pas connectée à Candela. Si cela dure, choisissez «\u{a0}{restart}\u{a0}» dans le menu de l’icône de notification.",
    "Esta ventana no ha iniciado sesión en Candela. Si sigue así, elige «{restart}» en el menú del icono de la bandeja.",
    "Esta janela não está conectada ao Candela. Se continuar assim, escolha “{restart}” no menu do ícone da bandeja.",
];

pub fn note(note: Note, lang: Lang) -> String {
    match note {
        Note::Off => lang.of_text(&OFF).to_string(),
        Note::Gone => lang.of_text(&GONE).to_string(),
        Note::NotSignedIn => lang.say(&NOT_SIGNED_IN, &[("restart", lang.of_text(&menu::RESTART))]),
        Note::Answered(status) => lang.say(&ANSWERED, &[("status", &status.to_string())]),
        Note::Waiting => lang.of_text(&WAITING).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_is_there_in_every_language() {
        crate::words::tests::whole(&[OFF, GONE, ANSWERED, WAITING, NOT_SIGNED_IN]);
        assert_eq!(note(Note::Answered(503), Lang::En), "Candela answered HTTP 503. Trying again…");
        for lang in Lang::ALL {
            let restart = lang.of_text(&menu::RESTART);
            assert!(note(Note::NotSignedIn, lang).contains(restart), "{lang:?} names the menu's item");
        }
    }

    #[test]
    fn they_are_the_words_of_the_page_for_browsers() {
        let page = include_str!("../../../../web/js/screen-window.js").replace('’', "'");
        for text in [OFF, GONE, ANSWERED, WAITING] {
            assert!(page.contains(&format!("'{}'", text[0])), "{}", text[0]);
        }
        let pages = [
            (Lang::De, include_str!("../../../../web/js/i18n/de/shell.js")),
            (Lang::Fr, include_str!("../../../../web/js/i18n/fr/shell.js")),
            (Lang::Es, include_str!("../../../../web/js/i18n/es/shell.js")),
            (Lang::Pt, include_str!("../../../../web/js/i18n/pt-BR/shell.js")),
        ];
        for (lang, page) in pages {
            for text in [OFF, GONE, ANSWERED, WAITING] {
                assert!(page.contains(&format!("'{}'", lang.of_text(&text))), "{}", lang.of_text(&text));
            }
        }
    }
}
