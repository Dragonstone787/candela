//! The question before an older version goes in while Candela has administrator
//! rights: a message box of this process, so only somebody at the PC can answer it
//! (`may_go_back` says why). In the website's language.

#[cfg(windows)]
use crate::language::Lang;
use crate::language::Text;
use crate::state::AppState;

#[cfg_attr(not(windows), allow(dead_code))]
const ASK: Text = [
    "Go back to Candela {v}?\n\nCandela runs with administrator rights, so it asks here as well. Older versions can have faults that were mended since.",
    "Zurück zu Candela {v}?\n\nCandela läuft mit Administratorrechten, deshalb fragt es auch hier. Ältere Versionen können Fehler haben, die seitdem behoben sind.",
    "Revenir à Candela {v} ?\n\nCandela tourne avec les droits d’administrateur, il le demande donc aussi ici. Les anciennes versions peuvent avoir des défauts corrigés depuis.",
    "¿Volver a Candela {v}?\n\nCandela se ejecuta con permisos de administrador, por eso también lo pregunta aquí. Las versiones anteriores pueden tener fallos que ya se corrigieron.",
    "Voltar para o Candela {v}?\n\nO Candela roda com direitos de administrador, por isso pergunta aqui também. Versões antigas podem ter falhas que já foram corrigidas.",
];

/// Asks and waits for the answer. "No" is the button Enter presses.
#[cfg(windows)]
pub fn go_back(state: &AppState, version: &str) -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    use windows::core::{HSTRING, w};
    let lang = Lang::of_screen(&crate::state::lock(&state.config));
    let text = HSTRING::from(lang.say(&ASK, &[("v", version)]));
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: plain MessageBoxW with valid strings; no owner window.
    Some(unsafe { MessageBoxW(None, &text, w!("Candela"), style) } == IDYES)
}

/// Elsewhere the service has no window to ask in.
#[cfg(not(windows))]
pub fn go_back(_: &AppState, _: &str) -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::Lang;

    #[test]
    fn the_question_names_the_version_in_every_language() {
        for lang in Lang::ALL {
            let said = lang.say(&ASK, &[("v", "0.1.18")]);
            assert!(said.contains("Candela 0.1.18") && !said.contains('{'), "{said}");
        }
    }
}
