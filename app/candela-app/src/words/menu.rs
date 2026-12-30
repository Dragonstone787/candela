//! The tray menu's words. The website and the guide quote some of them:
//! `web/test/tray-words.test.js` fails when they say something else.
//!
//! Short: Windows' menus don't wrap, the longest item makes the menu as wide.

use super::{Lang, Text};

pub const OPEN: Text = ["Open Candela", "Candela öffnen", "Ouvrir Candela", "Abrir Candela", "Abrir o Candela"];
pub const LIGHTING: Text = ["Lighting", "Beleuchtung", "Éclairage", "Iluminación", "Iluminação"];
pub const PROFILES: Text = ["Profiles", "Profile", "Profils", "Perfiles", "Perfis"];
pub const SCREENS: Text = [
    "Dashboard windows",
    "Dashboard-Fenster",
    "Fenêtres de tableau de bord",
    "Ventanas de panel",
    "Janelas de painel",
];
pub const AUTOSTART: Text = [
    "Start with Windows",
    "Mit Windows starten",
    "Démarrer avec Windows",
    "Iniciar con Windows",
    "Iniciar com o Windows",
];
pub const RESTART: Text = [
    "Restart Candela Service",
    "Candela-Dienst neu starten",
    "Redémarrer le service Candela",
    "Reiniciar el servicio de Candela",
    "Reiniciar o serviço do Candela",
];
pub const START: Text = [
    "Start Candela Service",
    "Candela-Dienst starten",
    "Démarrer le service Candela",
    "Iniciar el servicio de Candela",
    "Iniciar o serviço do Candela",
];
pub const STARTING: Text = ["Starting…", "Wird gestartet…", "Démarrage…", "Iniciando…", "Iniciando…"];
pub const RESTARTING: Text = ["Restarting…", "Wird neu gestartet…", "Redémarrage…", "Reiniciando…", "Reiniciando…"];
pub const RESET_THEME: Text = [
    "Reset theme",
    "Theme zurücksetzen",
    "Réinitialiser le thème",
    "Restablecer el tema",
    "Redefinir o tema",
];
pub const GPU_STOCK: Text = ["GPU to stock", "GPU auf Standard", "GPU aux réglages d’origine", "GPU de fábrica", "GPU de fábrica"];
pub const QUIT: Text = ["Quit", "Beenden", "Quitter", "Salir", "Sair"];
pub const QUIT_ALL: Text = [
    "Quit Candela (hand devices back)",
    "Candela beenden (Geräte zurückgeben)",
    "Quitter Candela (rendre les appareils)",
    "Cerrar Candela (devolver los dispositivos)",
    "Encerrar o Candela (devolver os dispositivos)",
];
const CANCEL_SHUTDOWN: Text = [
    "Cancel the shutdown ({time})",
    "Herunterfahren abbrechen ({time})",
    "Annuler l’arrêt ({time})",
    "Cancelar el apagado ({time})",
    "Cancelar o desligamento ({time})",
];
const CANCEL_SLEEP: Text = [
    "Cancel the sleep ({time})",
    "Energiesparmodus abbrechen ({time})",
    "Annuler la mise en veille ({time})",
    "Cancelar la suspensión ({time})",
    "Cancelar a suspensão ({time})",
];
const MAIN_DISPLAY: Text = ["Main display", "Hauptbildschirm", "Écran principal", "Pantalla principal", "Tela principal"];
const DISPLAY: Text = ["Display {n}", "Bildschirm {n}", "Écran {n}", "Pantalla {n}", "Tela {n}"];
const WAITING_FOR: Text = [
    "Waiting for {monitor}",
    "Wartet auf {monitor}",
    "En attente\u{a0}: {monitor}",
    "En espera: {monitor}",
    "Aguardando: {monitor}",
];
pub const CLOSE_WINDOW: Text = [
    "Close the window",
    "Fenster schließen",
    "Fermer la fenêtre",
    "Cerrar la ventana",
    "Fechar a janela",
];
pub const ADD_WINDOW: Text = [
    "Add a dashboard window…",
    "Dashboard-Fenster hinzufügen…",
    "Ajouter une fenêtre de tableau de bord…",
    "Añadir una ventana de panel…",
    "Adicionar uma janela de painel…",
];
pub const CHANGE_WINDOWS: Text = [
    "Add or change dashboard windows…",
    "Dashboard-Fenster hinzufügen oder ändern…",
    "Ajouter ou modifier des fenêtres…",
    "Añadir o cambiar ventanas de panel…",
    "Adicionar ou alterar janelas de painel…",
];
/// In the icon's tooltip, after "Candela – ".
pub const NOT_RUNNING: Text = [
    "Candela Service isn't running",
    "Der Candela-Dienst läuft nicht",
    "Le service Candela n’est pas lancé",
    "El servicio de Candela no está en marcha",
    "O serviço do Candela não está em execução",
];

impl Lang {
    /// "Cancel the shutdown (0:45)".
    pub fn cancel(self, sleep: bool, clock: &str) -> String {
        self.say(if sleep { &CANCEL_SLEEP } else { &CANCEL_SHUTDOWN }, &[("time", clock)])
    }

    /// A monitor's name: "Main display", or "Display 2" as Windows numbers it.
    pub fn display(self, main: bool, number: Option<u32>) -> String {
        if main {
            return self.of_text(&MAIN_DISPLAY).to_string();
        }
        let n = number.map(|n| n.to_string()).unwrap_or_default();
        self.say(&DISPLAY, &[("n", &n)]).trim_end().to_string()
    }

    /// "Waiting for Display 2 – 1920 × 480".
    pub fn waiting_for(self, monitor: &str) -> String {
        self.say(&WAITING_FOR, &[("monitor", monitor)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_is_there_and_short() {
        let items = [
            OPEN, LIGHTING, PROFILES, SCREENS, AUTOSTART, RESTART, START, STARTING, RESTARTING, RESET_THEME, GPU_STOCK, QUIT, QUIT_ALL,
            CANCEL_SHUTDOWN, CANCEL_SLEEP, MAIN_DISPLAY, DISPLAY, WAITING_FOR, CLOSE_WINDOW, ADD_WINDOW, CHANGE_WINDOWS,
        ];
        crate::words::tests::whole(&items);
        crate::words::tests::whole(&[NOT_RUNNING]);
        for item in items.iter().flatten() {
            assert!(item.chars().count() <= 45, "{item} makes the menu too wide");
        }
    }

    #[test]
    fn items_with_something_in_them() {
        assert_eq!(Lang::En.cancel(false, "0:45"), "Cancel the shutdown (0:45)");
        assert_eq!(Lang::De.cancel(true, "0:45"), "Energiesparmodus abbrechen (0:45)");
        assert_eq!((Lang::Fr.display(true, Some(1)), Lang::Pt.display(false, Some(2))), ("Écran principal".into(), "Tela 2".into()));
        assert_eq!(Lang::De.display(false, None), "Bildschirm");
        assert_eq!(Lang::Es.waiting_for("Pantalla 2"), "En espera: Pantalla 2");
    }
}
