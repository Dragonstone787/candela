//! The words the on-screen display draws of its own, in the website's languages: row
//! labels, the volume's state, what stands in for a missing frame rate, and the samples
//! in the page's pictures. A label the user gave, a signal's name and the units stay as
//! they are, as do FPS, GPU, CPU and RAM. The notifications layer speaks with the alerts'
//! words (`alerts/words.rs`).
//!
//! Short: they stand over a game, and the longest label widens the whole block. So the
//! lows are named more tersely here than in the page's list (`web/js/i18n/*/readings.js`).

use crate::language::{Lang, Text};
use candela_osd::NoRate;

pub(crate) const LOW_1: Text = ["1% low", "1 % Low", "1 % bas", "1 % bajo", "1 % baixo"];
pub(crate) const LOW_01: Text = ["0.1% low", "0,1 % Low", "0,1 % bas", "0,1 % bajo", "0,1 % baixo"];
/// The label of the graph's row while there is a note in the graph's place.
pub(crate) const FRAME_TIMES: Text = ["Frame times", "Bildzeiten", "Temps par image", "Tiempos por fotograma", "Tempos de quadro"];
pub(crate) const VOLUME: Text = ["Volume", "Lautstärke", "Volume", "Volumen", "Volume"];
pub(crate) const MUTED: Text = ["Muted", "Stumm", "Son coupé", "Silenciado", "Sem som"];

/// In place of the lows and the graph while RTSS gives the frame rate.
pub(crate) const NOT_WITH_RTSS: Text = ["not with RTSS", "nicht mit RTSS", "pas avec RTSS", "no con RTSS", "não com o RTSS"];
const NEEDS_RIGHTS: Text = [
    "needs RTSS or admin rights",
    "braucht RTSS oder Adminrechte",
    "RTSS ou droits admin requis",
    "requiere RTSS o permisos admin",
    "requer RTSS ou direitos admin",
];
const NOT_HERE: Text = ["not on this system", "nicht auf diesem System", "pas sur ce système", "no en este sistema", "não neste sistema"];
const UNAVAILABLE: Text = ["unavailable", "nicht verfügbar", "indisponible", "no disponible", "indisponível"];

pub(crate) const SONG_TITLE: Text = ["Song title", "Songtitel", "Titre du morceau", "Título de la canción", "Título da música"];
pub(crate) const ARTIST: Text = ["Artist", "Interpret", "Artiste", "Artista", "Artista"];
pub(crate) const NOTHING_YET: Text = [
    "Nothing to show yet",
    "Noch nichts anzuzeigen",
    "Rien à afficher pour l’instant",
    "Nada que mostrar todavía",
    "Nada para mostrar ainda",
];
/// In a group's picture, over the program chosen for it.
pub(crate) const NONE_SHOWS_HERE: Text = [
    "No layer of it shows here",
    "Hier ist keine ihrer Ebenen zu sehen",
    "Aucun de ses calques ne s’affiche ici",
    "Ninguna de sus capas se muestra aquí",
    "Nenhuma de suas camadas aparece aqui",
];
pub(crate) const NO_LAYER_YET: Text = [
    "No layer in it yet",
    "Noch keine Ebene darin",
    "Pas encore de calque dedans",
    "Aún no tiene capas",
    "Ainda sem camadas",
];

/// What stands in place of the frame rate.
pub(crate) fn no_rate(lang: Lang, why: NoRate) -> &'static str {
    lang.of_text(match why {
        NoRate::NotHere => &NOT_HERE,
        NoRate::NeedsRights => &NEEDS_RIGHTS,
        NoRate::Failed => &UNAVAILABLE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The most characters of a label beside values, and of a note in their place.
    const LABEL: usize = 11;
    const NOTE: usize = 30;

    #[test]
    fn what_stands_over_a_game_is_short_in_every_language() {
        for lang in Lang::ALL {
            let length = |t: &Text| lang.of_text(t).chars().count();
            for t in [&LOW_1, &LOW_01, &VOLUME, &MUTED] {
                assert!((1..=LABEL).contains(&length(t)), "{lang:?}: {}", lang.of_text(t));
            }
            for t in [&NOT_WITH_RTSS, &NEEDS_RIGHTS, &NOT_HERE, &UNAVAILABLE, &FRAME_TIMES] {
                assert!((1..=NOTE).contains(&length(t)), "{lang:?}: {}", lang.of_text(t));
            }
        }
        // Rows are told apart by their label.
        assert!(Lang::ALL.iter().all(|l| l.of_text(&LOW_1) != l.of_text(&LOW_01)));
    }
}
