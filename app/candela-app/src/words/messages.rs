//! What the app says in its messages and on its start page.

use super::{Lang, Text, Why, menu, under};
use crate::elevation::TaskRefusal;
use std::path::Path;
use std::time::Duration;

pub const STARTING: Text = [
    "Starting Candela…",
    "Candela wird gestartet…",
    "Démarrage de Candela…",
    "Iniciando Candela…",
    "Iniciando o Candela…",
];
pub const TRY_AGAIN: Text = ["Try again", "Erneut versuchen", "Réessayer", "Reintentar", "Tentar de novo"];
/// The start page's heading, and with a full stop the message without a window.
pub const NOT_STARTED: Text = [
    "Candela Service could not be started",
    "Der Candela-Dienst konnte nicht gestartet werden",
    "Le service Candela n’a pas pu être démarré",
    "No se pudo iniciar el servicio de Candela",
    "Não foi possível iniciar o serviço do Candela",
];

pub const PROFILE_FAILED: Text = [
    "Candela could not switch to \"{name}\".",
    "Candela konnte nicht zu „{name}“ wechseln.",
    "Candela n’a pas pu passer à «\u{a0}{name}\u{a0}».",
    "Candela no pudo cambiar a «{name}».",
    "O Candela não conseguiu mudar para “{name}”.",
];
pub const COUNTDOWN_FAILED: Text = [
    "Candela could not cancel the countdown.",
    "Candela konnte den Countdown nicht abbrechen.",
    "Candela n’a pas pu annuler le compte à rebours.",
    "Candela no pudo cancelar la cuenta atrás.",
    "O Candela não conseguiu cancelar a contagem regressiva.",
];
pub const THEME_FAILED: Text = [
    "Candela could not reset the theme.",
    "Candela konnte das Theme nicht zurücksetzen.",
    "Candela n’a pas pu réinitialiser le thème.",
    "Candela no pudo restablecer el tema.",
    "O Candela não conseguiu redefinir o tema.",
];
pub const LIGHTING_FAILED: Text = [
    "Candela could not switch the lighting.",
    "Candela konnte die Beleuchtung nicht umschalten.",
    "Candela n’a pas pu allumer ou éteindre l’éclairage.",
    "Candela no pudo encender ni apagar la iluminación.",
    "O Candela não conseguiu ligar nem desligar a iluminação.",
];
pub const DASHBOARD_FAILED: Text = [
    "Candela could not show the dashboard window.",
    "Candela konnte das Dashboard-Fenster nicht zeigen.",
    "Candela n’a pas pu afficher la fenêtre de tableau de bord.",
    "Candela no pudo mostrar la ventana de panel.",
    "O Candela não conseguiu mostrar a janela de painel.",
];
pub const RESTART_FAILED: Text = [
    "Candela could not be restarted.",
    "Candela konnte nicht neu gestartet werden.",
    "Candela n’a pas pu être redémarré.",
    "No se pudo reiniciar Candela.",
    "Não foi possível reiniciar o Candela.",
];
pub const KEEPS_RUNNING: Text = [
    "Candela Service could not be stopped and keeps running.",
    "Der Candela-Dienst konnte nicht beendet werden und läuft weiter.",
    "Le service Candela n’a pas pu être arrêté et continue de tourner.",
    "No se pudo detener el servicio de Candela, que sigue en marcha.",
    "Não foi possível parar o serviço do Candela, que continua em execução.",
];

pub const NO_CARD: Text = [
    "No graphics card Candela can change was found.",
    "Candela hat keine Grafikkarte gefunden, die es ändern kann.",
    "Aucune carte graphique que Candela puisse modifier n’a été trouvée.",
    "No se encontró ninguna tarjeta gráfica que Candela pueda cambiar.",
    "Não foi encontrada nenhuma placa de vídeo que o Candela possa alterar.",
];
pub const STOCK_FAILED: Text = [
    "Candela could not put the graphics cards back to stock.",
    "Candela konnte die Grafikkarten nicht auf Standard zurücksetzen.",
    "Candela n’a pas pu remettre les cartes graphiques à l’origine.",
    "Candela no pudo devolver las tarjetas gráficas a fábrica.",
    "O Candela não conseguiu voltar as placas de vídeo à fábrica.",
];
/// Without the service the command line does it.
pub const STOCK_COMMAND: Text = [
    "In a command prompt, `candela gpu-stock` does it without the service.",
    "In einer Eingabeaufforderung macht `candela gpu-stock` das auch ohne den Dienst.",
    "Dans une invite de commandes, `candela gpu-stock` le fait sans le service.",
    "En un símbolo del sistema, `candela gpu-stock` lo hace sin el servicio.",
    "Em um prompt de comando, `candela gpu-stock` faz isso sem o serviço.",
];
pub const CARD_BACK: Text = [
    "back to its stock clocks",
    "wieder mit Standardtakt",
    "revenue à ses fréquences d’origine",
    "de nuevo con sus frecuencias de fábrica",
    "de volta às frequências de fábrica",
];
pub const CARD_NOT_BACK: Text = [
    "not back to stock",
    "nicht wieder auf Standard",
    "pas revenue à l’origine",
    "no ha vuelto a fábrica",
    "não voltou à fábrica",
];
/// What the service notes of a card (`gpu/emergency.rs`).
const CARD_NOTES: [Text; 2] = [
    [
        "already at stock",
        "schon auf Standard",
        "déjà d’origine",
        "ya está de fábrica",
        "já está de fábrica",
    ],
    [
        "the automatic tuning stops and puts stock back itself",
        "„Automatisch einstellen“ hält an und stellt den Standard selbst wieder her",
        "le réglage automatique s’arrête et remet l’origine lui-même",
        "el ajuste automático se detiene y restablece lo de fábrica él mismo",
        "o ajuste automático para e restaura os valores de fábrica sozinho",
    ],
];

const NOT_ANSWERING: Text = [
    "Candela is running but does not answer at {address}. If it stays like this, end Candela Service (candela.exe) in Task Manager and choose \"{start}\" in the tray menu.",
    "Candela läuft, antwortet aber nicht unter {address}. Wenn das so bleibt, beende Candela Service (candela.exe) im Task-Manager und wähle „{start}“ im Menü des Symbols im Infobereich.",
    "Candela est lancé mais ne répond pas à l’adresse {address}. Si cela dure, terminez Candela Service (candela.exe) dans le Gestionnaire des tâches et choisissez «\u{a0}{start}\u{a0}» dans le menu de l’icône de notification.",
    "Candela está en marcha, pero no responde en {address}. Si sigue así, finaliza Candela Service (candela.exe) en el Administrador de tareas y elige «{start}» en el menú del icono de la bandeja.",
    "O Candela está em execução, mas não responde em {address}. Se continuar assim, encerre Candela Service (candela.exe) no Gerenciador de Tarefas e escolha “{start}” no menu do ícone da bandeja.",
];
const NOT_STOPPED: Text = [
    "Candela Service did not stop within {n} seconds. If it doesn't stop soon, end Candela Service (candela.exe) in Task Manager; Candela then starts it again.",
    "Der Candela-Dienst hat sich nicht innerhalb von {n} Sekunden beendet. Wenn er nicht bald endet, beende Candela Service (candela.exe) im Task-Manager; Candela startet ihn dann neu.",
    "Le service Candela ne s’est pas arrêté en {n} secondes. S’il ne s’arrête pas bientôt, terminez Candela Service (candela.exe) dans le Gestionnaire des tâches\u{a0}; Candela le redémarre ensuite.",
    "El servicio de Candela no se detuvo en {n} segundos. Si no se detiene pronto, finaliza Candela Service (candela.exe) en el Administrador de tareas; Candela lo vuelve a iniciar después.",
    "O serviço do Candela não parou em {n} segundos. Se não parar logo, encerre Candela Service (candela.exe) no Gerenciador de Tarefas; o Candela o inicia de novo depois.",
];
/// Restart while a screen's memory is written: the service ends once it is.
const RESTARTS_AFTER_WRITE: Text = [
    "Candela Service is writing a screen's memory. It restarts once that is done, in at most {n} minutes.",
    "Der Candela-Dienst schreibt gerade den Speicher eines Bildschirms. Er startet neu, sobald das fertig ist, in höchstens {n} Minuten.",
    "Le service Candela écrit la mémoire d’un écran. Il redémarre dès que c’est fini, dans {n}\u{a0}minutes au plus.",
    "El servicio de Candela está escribiendo la memoria de una pantalla. Se reinicia en cuanto termine, en {n} minutos como máximo.",
    "O serviço do Candela está gravando a memória de uma tela. Ele reinicia assim que terminar, em no máximo {n} minutos.",
];
pub const NOT_UP: Text = [
    "Candela Service did not start within {n} seconds.",
    "Der Candela-Dienst ist nicht innerhalb von {n} Sekunden gestartet.",
    "Le service Candela n’a pas démarré en {n} secondes.",
    "El servicio de Candela no se inició en {n} segundos.",
    "O serviço do Candela não iniciou em {n} segundos.",
];
const SERVICE_LOG: Text = [
    "The service's log: {path}",
    "Das Protokoll des Dienstes: {path}",
    "Le journal du service\u{a0}: {path}",
    "El registro del servicio: {path}",
    "O log do serviço: {path}",
];
const APP_LOG: Text = [
    "The app's log: {path}",
    "Das Protokoll der App: {path}",
    "Le journal de l’app\u{a0}: {path}",
    "El registro de la app: {path}",
    "O log do app: {path}",
];
pub const NO_FOLDER: Text = [
    "Candela's folder is unknown",
    "Candelas Ordner ist unbekannt",
    "Le dossier de Candela est inconnu",
    "No se conoce la carpeta de Candela",
    "A pasta do Candela é desconhecida",
];
pub const PROGRAM_MISSING: Text = [
    "{program} is missing from {folder}; reinstall Candela",
    "{program} fehlt in {folder}; installiere Candela neu",
    "{program} est absent de {folder}\u{a0}; réinstallez Candela",
    "Falta {program} en {folder}; vuelve a instalar Candela",
    "{program} não está em {folder}; reinstale o Candela",
];
const PROGRAM_FAILED: Text = [
    "Cannot start {program}: {error}",
    "{program} lässt sich nicht starten: {error}",
    "Impossible de démarrer {program}\u{a0}: {error}",
    "No se puede iniciar {program}: {error}",
    "Não foi possível iniciar {program}: {error}",
];

const ASK_ADMIN: Text = [
    "Set Candela up to start with Windows?\n\nIt then runs in the background with administrator rights (Windows asks you once): RAM lighting, motherboard fans, the CPU temperature and graphics card tuning need them. Its icon appears in the notification area when you sign in. Click the icon for Candela's window.",
    "Soll Candela mit Windows starten?\n\nEs läuft dann im Hintergrund mit Administratorrechten (Windows fragt dich einmal): RAM-Beleuchtung, Mainboard-Lüfter, CPU-Temperatur und Grafikkarten-Tuning brauchen sie. Sein Symbol erscheint im Infobereich, wenn du dich anmeldest. Ein Klick darauf öffnet Candelas Fenster.",
    "Configurer Candela pour démarrer avec Windows\u{a0}?\n\nIl tourne alors en arrière-plan avec les droits d’administrateur (Windows vous le demande une fois)\u{a0}: l’éclairage de la RAM, les ventilateurs de la carte mère, la température du CPU et le réglage de la carte graphique en ont besoin. Son icône apparaît dans la zone de notification à l’ouverture de session. Cliquez dessus pour ouvrir la fenêtre de Candela.",
    "¿Configurar Candela para iniciarse con Windows?\n\nSe ejecuta entonces en segundo plano con permisos de administrador (Windows te lo pregunta una vez): la iluminación de la RAM, los ventiladores de la placa base, la temperatura de la CPU y el ajuste de la tarjeta gráfica los necesitan. Su icono aparece en la bandeja del sistema al iniciar sesión. Haz clic en él para abrir la ventana de Candela.",
    "Configurar o Candela para iniciar com o Windows?\n\nEle então roda em segundo plano com direitos de administrador (o Windows pergunta uma vez): a iluminação da RAM, as ventoinhas da placa-mãe, a temperatura da CPU e o ajuste da placa de vídeo precisam deles. O ícone dele aparece na bandeja do sistema quando você entra. Clique nele para abrir a janela do Candela.",
];
const ASK_PLAIN: Text = [
    "Set Candela up to start with Windows?\n\nIt then runs in the background without administrator rights, but RAM lighting, motherboard fans, the CPU temperature and graphics card tuning need them. Its icon appears in the notification area when you sign in. Click the icon for Candela's window.\n\n{why}",
    "Soll Candela mit Windows starten?\n\nEs läuft dann im Hintergrund ohne Administratorrechte, aber RAM-Beleuchtung, Mainboard-Lüfter, CPU-Temperatur und Grafikkarten-Tuning brauchen sie. Sein Symbol erscheint im Infobereich, wenn du dich anmeldest. Ein Klick darauf öffnet Candelas Fenster.\n\n{why}",
    "Configurer Candela pour démarrer avec Windows\u{a0}?\n\nIl tourne alors en arrière-plan sans droits d’administrateur, mais l’éclairage de la RAM, les ventilateurs de la carte mère, la température du CPU et le réglage de la carte graphique en ont besoin. Son icône apparaît dans la zone de notification à l’ouverture de session. Cliquez dessus pour ouvrir la fenêtre de Candela.\n\n{why}",
    "¿Configurar Candela para iniciarse con Windows?\n\nSe ejecuta entonces en segundo plano sin permisos de administrador, pero la iluminación de la RAM, los ventiladores de la placa base, la temperatura de la CPU y el ajuste de la tarjeta gráfica los necesitan. Su icono aparece en la bandeja del sistema al iniciar sesión. Haz clic en él para abrir la ventana de Candela.\n\n{why}",
    "Configurar o Candela para iniciar com o Windows?\n\nEle então roda em segundo plano sem direitos de administrador, mas a iluminação da RAM, as ventoinhas da placa-mãe, a temperatura da CPU e o ajuste da placa de vídeo precisam deles. O ícone dele aparece na bandeja do sistema quando você entra. Clique nele para abrir a janela do Candela.\n\n{why}",
];
const ANY_TIME: Text = [
    "You can change this any time with \"{item}\" in the icon's menu.",
    "Das kannst du jederzeit mit „{item}“ im Menü des Symbols ändern.",
    "Vous pouvez changer cela à tout moment avec «\u{a0}{item}\u{a0}» dans le menu de l’icône.",
    "Puedes cambiarlo cuando quieras con «{item}» en el menú del icono.",
    "Você pode mudar isso a qualquer momento com “{item}” no menu do ícone.",
];
pub const SETUP_FAILED: Text = [
    "Candela could not be set up to start with Windows.",
    "Candela konnte nicht so eingerichtet werden, dass es mit Windows startet.",
    "Candela n’a pas pu être configuré pour démarrer avec Windows.",
    "No se pudo configurar Candela para iniciarse con Windows.",
    "Não foi possível configurar o Candela para iniciar com o Windows.",
];
const AUTOSTART_FAILED: Text = [
    "Candela could not change \"{item}\".",
    "Candela konnte „{item}“ nicht ändern.",
    "Candela n’a pas pu modifier «\u{a0}{item}\u{a0}».",
    "Candela no pudo cambiar «{item}».",
    "O Candela não conseguiu alterar “{item}”.",
];
pub const NOT_AN_ADMIN: Text = [
    "This Windows account is not an administrator.",
    "Dieses Windows-Konto ist kein Administrator.",
    "Ce compte Windows n’est pas administrateur.",
    "Esta cuenta de Windows no es de administrador.",
    "Esta conta do Windows não é de administrador.",
];
/// `elevation::TaskRefusal` in the five languages; the English is its own.
const CHANGEABLE: Text = [
    "Candela can't start with administrator rights from {folder}: your Windows account can change {place} without them, so any program you run could put its own program there and have Windows start it with administrator rights when you sign in.",
    "Candela kann aus {folder} nicht mit Administratorrechten starten: Dein Windows-Konto kann {place} ohne sie ändern. Jedes Programm, das du ausführst, könnte dort ein eigenes ablegen, das Windows bei der Anmeldung mit Administratorrechten startet.",
    "Candela ne peut pas démarrer avec les droits d’administrateur depuis {folder}\u{a0}: votre compte Windows peut modifier {place} sans eux. Tout programme que vous lancez pourrait donc y placer le sien, que Windows démarrerait avec les droits d’administrateur à l’ouverture de session.",
    "Candela no puede iniciarse con permisos de administrador desde {folder}: tu cuenta de Windows puede cambiar {place} sin ellos, así que cualquier programa que ejecutes podría poner ahí el suyo y Windows lo iniciaría con permisos de administrador al iniciar sesión.",
    "O Candela não pode iniciar com direitos de administrador a partir de {folder}: sua conta do Windows pode alterar {place} sem eles. Qualquer programa que você execute poderia colocar ali o dele, e o Windows o iniciaria com direitos de administrador quando você entra.",
];
const THAT_FOLDER: Text = ["that folder", "diesen Ordner", "ce dossier", "esa carpeta", "essa pasta"];
const UNKNOWN_RIGHTS: Text = [
    "Candela can't start with administrator rights from {folder}: Windows couldn't say whether your account can change that folder ({error}).",
    "Candela kann aus {folder} nicht mit Administratorrechten starten: Windows konnte nicht sagen, ob dein Konto diesen Ordner ändern kann ({error}).",
    "Candela ne peut pas démarrer avec les droits d’administrateur depuis {folder}\u{a0}: Windows n’a pas pu dire si votre compte peut modifier ce dossier ({error}).",
    "Candela no puede iniciarse con permisos de administrador desde {folder}: Windows no pudo decir si tu cuenta puede cambiar esa carpeta ({error}).",
    "O Candela não pode iniciar com direitos de administrador a partir de {folder}: o Windows não conseguiu dizer se sua conta pode alterar essa pasta ({error}).",
];
const WAY_OUT: Text = [
    "Choose to start Candela without administrator rights, or install it for all users of this PC with Candela-Setup.exe (in Program Files, which only administrators can change).",
    "Starte Candela ohne Administratorrechte, oder installiere es mit Candela-Setup.exe für alle Benutzer dieses PCs (unter „Programme“, wo nur Administratoren etwas ändern können).",
    "Démarrez Candela sans droits d’administrateur, ou installez-le pour tous les utilisateurs de ce PC avec Candela-Setup.exe (dans «\u{a0}Programmes\u{a0}», que seuls les administrateurs peuvent modifier).",
    "Inicia Candela sin permisos de administrador, o instálalo para todos los usuarios de este PC con Candela-Setup.exe (en «Archivos de programa», que solo los administradores pueden cambiar).",
    "Inicie o Candela sem direitos de administrador, ou instale-o para todos os usuários deste PC com o Candela-Setup.exe (em “Arquivos de Programas”, que só administradores podem alterar).",
];
/// Asked under why Candela can't have administrator rights.
pub const ASK_WITHOUT_RIGHTS: Text = [
    "RAM lighting, motherboard fans, the CPU temperature and graphics card tuning need them. Start Candela with Windows without administrator rights?",
    "RAM-Beleuchtung, Mainboard-Lüfter, CPU-Temperatur und Grafikkarten-Tuning brauchen sie. Candela ohne Administratorrechte mit Windows starten?",
    "L’éclairage de la RAM, les ventilateurs de la carte mère, la température du CPU et le réglage de la carte graphique en ont besoin. Démarrer Candela avec Windows sans droits d’administrateur\u{a0}?",
    "La iluminación de la RAM, los ventiladores de la placa base, la temperatura de la CPU y el ajuste de la tarjeta gráfica los necesitan. ¿Iniciar Candela con Windows sin permisos de administrador?",
    "A iluminação da RAM, as ventoinhas da placa-mãe, a temperatura da CPU e o ajuste da placa de vídeo precisam deles. Iniciar o Candela com o Windows sem direitos de administrador?",
];
/// The user said no to Windows' question.
pub const RIGHTS_DECLINED: Text = [
    "Windows did not give Candela administrator rights.",
    "Windows hat Candela keine Administratorrechte gegeben.",
    "Windows n’a pas donné les droits d’administrateur à Candela.",
    "Windows no le dio permisos de administrador a Candela.",
    "O Windows não deu direitos de administrador ao Candela.",
];
const COMMAND_FAILED: Text = [
    "`candela {command}` did not succeed (exit code {code}). Run it in a terminal in Candela's folder to see why.",
    "`candela {command}` ist fehlgeschlagen (Exitcode {code}). Führe es in einem Terminal in Candelas Ordner aus, um zu sehen, warum.",
    "`candela {command}` a échoué (code de sortie {code}). Exécutez-la dans un terminal, dans le dossier de Candela, pour voir pourquoi.",
    "`candela {command}` no se completó (código de salida {code}). Ejecútalo en un terminal en la carpeta de Candela para ver por qué.",
    "`candela {command}` não foi concluído (código de saída {code}). Execute-o em um terminal na pasta do Candela para ver o motivo.",
];

pub const MONITOR_GONE: Text = [
    "That monitor isn't there any more.",
    "Diesen Monitor gibt es nicht mehr.",
    "Ce moniteur n’est plus là.",
    "Ese monitor ya no está.",
    "Esse monitor não está mais lá.",
];
pub const NO_ANSWER: Text = [
    "Candela Service doesn't answer.",
    "Der Candela-Dienst antwortet nicht.",
    "Le service Candela ne répond pas.",
    "El servicio de Candela no responde.",
    "O serviço do Candela não responde.",
];
pub const WINDOW_GONE: Text = [
    "This dashboard window isn't there any more.",
    "Dieses Dashboard-Fenster gibt es nicht mehr.",
    "Cette fenêtre de tableau de bord n’existe plus.",
    "Esta ventana de panel ya no existe.",
    "Esta janela de painel não existe mais.",
];
const GAVE_UP: Text = [
    "Candela closed its window: the browser engine that draws it (Microsoft Edge WebView2) kept failing.\n\nCandela Service isn't affected. Click its icon in the notification area to open the window again. If this goes on, repair Microsoft Edge WebView2 Runtime in Windows Settings, Apps, Installed apps.",
    "Candela hat sein Fenster geschlossen: Die Browser-Engine, die es zeichnet (Microsoft Edge WebView2), ist immer wieder ausgefallen.\n\nDer Candela-Dienst ist nicht betroffen. Klicke auf sein Symbol im Infobereich, um das Fenster wieder zu öffnen. Wenn das so weitergeht, repariere Microsoft Edge WebView2 Runtime in den Windows-Einstellungen unter Apps, Installierte Apps.",
    "Candela a fermé sa fenêtre\u{a0}: le moteur de navigateur qui la dessine (Microsoft Edge WebView2) a échoué plusieurs fois.\n\nLe service Candela n’est pas concerné. Cliquez sur son icône dans la zone de notification pour rouvrir la fenêtre. Si cela continue, réparez Microsoft Edge WebView2 Runtime dans les Paramètres de Windows, Applications, Applications installées.",
    "Candela cerró su ventana: el motor de navegador que la dibuja (Microsoft Edge WebView2) fallaba una y otra vez.\n\nEl servicio de Candela no se ve afectado. Haz clic en su icono en la bandeja del sistema para volver a abrir la ventana. Si sigue pasando, repara Microsoft Edge WebView2 Runtime en la Configuración de Windows, Aplicaciones, Aplicaciones instaladas.",
    "O Candela fechou a janela: o mecanismo de navegador que a desenha (Microsoft Edge WebView2) falhou repetidas vezes.\n\nO serviço do Candela não foi afetado. Clique no ícone dele na bandeja do sistema para abrir a janela de novo. Se isso continuar, repare o Microsoft Edge WebView2 Runtime nas Configurações do Windows, Aplicativos, Aplicativos instalados.",
];
/// Where the service's log is, for the user; empty when it isn't known.
pub fn service_log(lang: Lang, path: Option<&Path>) -> String {
    log_at(lang, &SERVICE_LOG, path)
}

fn log_at(lang: Lang, text: &Text, path: Option<&Path>) -> String {
    path.map(|p| lang.say(text, &[("path", &p.display().to_string())])).unwrap_or_default()
}

/// The question at the first start: whether Candela should start with Windows;
/// `refusal`: why it can't have administrator rights, if it can't.
pub fn ask_setup(lang: Lang, refusal: Option<&str>) -> String {
    let question = match refusal {
        None => lang.of_text(&ASK_ADMIN).to_string(),
        Some(why) => lang.say(&ASK_PLAIN, &[("why", why)]),
    };
    under(&question, &lang.say(&ANY_TIME, &[("item", lang.of_text(&menu::AUTOSTART))]))
}

/// "Candela could not change "Start with Windows"."
pub fn autostart_failed(lang: Lang) -> String {
    lang.say(&AUTOSTART_FAILED, &[("item", lang.of_text(&menu::AUTOSTART))])
}

/// Why the login task can't start Candela from its folder with administrator rights.
pub fn refusal(lang: Lang, why: &TaskRefusal) -> String {
    let what = match why {
        TaskRefusal::Changeable { dir, place } => {
            let place = if place == dir { lang.of_text(&THAT_FOLDER).to_string() } else { place.display().to_string() };
            lang.say(&CHANGEABLE, &[("folder", &dir.display().to_string()), ("place", &place)])
        }
        TaskRefusal::Unknown { dir, error } => {
            lang.say(&UNKNOWN_RIGHTS, &[("folder", &dir.display().to_string()), ("error", error)])
        }
    };
    format!("{what} {}", lang.of_text(&WAY_OUT))
}

impl From<&TaskRefusal> for Why {
    fn from(why: &TaskRefusal) -> Self {
        Self { said: refusal(super::speaks(), why), log: why.to_string() }
    }
}

/// Why `program` didn't start.
pub fn program_failed(program: &Path, error: &str) -> Why {
    Why::new(&PROGRAM_FAILED, &[("program", &program.display().to_string()), ("error", error)])
}

/// `candela <command>` ended with exit code `code`.
pub fn command_failed(command: &str, code: u32) -> Why {
    Why::new(&COMMAND_FAILED, &[("command", command), ("code", &code.to_string())])
}

/// The service runs at `address` and says nothing.
pub fn not_answering(address: &str) -> Why {
    with_start(&NOT_ANSWERING, ("address", address))
}

/// The service didn't stop within `seconds` (the app waits on).
pub fn not_stopped(seconds: u64) -> Why {
    Why::new(&NOT_STOPPED, &[("n", &seconds.to_string())])
}

/// The service waits up to `wait` for a screen's memory before it ends.
pub fn restarts_after_write(wait: Duration) -> Why {
    Why::new(&RESTARTS_AFTER_WRITE, &[("n", &wait.as_secs().div_ceil(60).to_string())])
}

/// `text` with `value`, and "Start Candela Service" as the menu has it.
fn with_start(text: &Text, value: (&str, &str)) -> Why {
    let say = |lang: Lang| lang.say(text, &[value, ("start", lang.of_text(&menu::START))]);
    Why { said: say(super::speaks()), log: say(Lang::En) }
}

/// What the service noted of a graphics card, as it came when the app doesn't know it.
pub fn card_note(lang: Lang, note: &str) -> &str {
    CARD_NOTES.iter().find(|t| t[0] == note).map_or(note, |t| lang.of_text(t))
}

/// What the app says when it gave its main window up, which somebody had open.
pub fn gave_up(lang: Lang, log: Option<&Path>) -> String {
    let text = lang.of_text(&GAVE_UP);
    match log_at(lang, &APP_LOG, log) {
        log if log.is_empty() => text.to_string(),
        log => under(text, &log),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_is_there_in_every_language() {
        crate::words::tests::whole(&[
            STARTING, TRY_AGAIN, NOT_STARTED, PROFILE_FAILED, COUNTDOWN_FAILED, THEME_FAILED, LIGHTING_FAILED, DASHBOARD_FAILED,
            RESTART_FAILED, KEEPS_RUNNING, NO_CARD, STOCK_FAILED, STOCK_COMMAND, CARD_BACK, CARD_NOT_BACK, NOT_ANSWERING, NOT_STOPPED, RESTARTS_AFTER_WRITE,
            NOT_UP, SERVICE_LOG, APP_LOG, NO_FOLDER, PROGRAM_MISSING, PROGRAM_FAILED, ASK_ADMIN, ASK_PLAIN, ANY_TIME, SETUP_FAILED,
            AUTOSTART_FAILED, NOT_AN_ADMIN, CHANGEABLE, THAT_FOLDER, UNKNOWN_RIGHTS, WAY_OUT, ASK_WITHOUT_RIGHTS, RIGHTS_DECLINED,
            COMMAND_FAILED, MONITOR_GONE, NO_ANSWER, WINDOW_GONE, GAVE_UP,
        ]);
        crate::words::tests::whole(&CARD_NOTES);
    }

    #[test]
    fn messages_name_the_menus_item() {
        for lang in Lang::ALL {
            let item = lang.of_text(&menu::AUTOSTART);
            assert!(ask_setup(lang, None).contains(item) && autostart_failed(lang).contains(item));
        }
        let stuck = not_answering("127.0.0.1:7733");
        assert!(stuck.said.contains(menu::START[0]) && stuck.log.contains("at 127.0.0.1:7733. If"), "{stuck}");
        let asked = ask_setup(Lang::De, Some("Darum."));
        assert!(asked.contains("ohne Administratorrechte") && asked.contains("\n\nDarum.\n\nDas kannst du"), "{asked}");
    }

    #[test]
    fn a_refusal_in_english_is_the_one_every_program_says() {
        let dir = Path::new("/home/jo/Candela").to_path_buf();
        let reasons = [
            TaskRefusal::Changeable { dir: dir.clone(), place: dir.clone() },
            TaskRefusal::Changeable { dir: dir.clone(), place: dir.join("candela.exe") },
            TaskRefusal::Unknown { dir, error: "access denied".into() },
        ];
        for why in &reasons {
            assert_eq!(refusal(Lang::En, why), why.to_string());
            assert!(refusal(Lang::De, why).contains("/home/jo/Candela"));
        }
        assert!(refusal(Lang::De, &reasons[0]).contains("kann diesen Ordner ohne sie ändern"));
        assert!(refusal(Lang::Fr, &reasons[2]).contains("(access denied)"));
    }

    #[test]
    fn the_services_notes_of_a_card_are_the_ones_it_says() {
        let service = include_str!("../../../../crates/candela-daemon/src/gpu/emergency.rs");
        for note in &CARD_NOTES {
            assert!(service.contains(&format!("\"note\": \"{}\"", note[0])), "the service doesn't say {:?}", note[0]);
            assert_eq!(card_note(Lang::De, note[0]), note[1]);
        }
        assert_eq!(card_note(Lang::De, "something new"), "something new");
    }

    #[test]
    fn a_window_given_up_says_the_way_back() {
        let main = gave_up(Lang::En, Some(Path::new("candela-app.log")));
        assert!(main.starts_with("Candela closed its window: the browser engine that draws it (Microsoft Edge WebView2) kept failing."));
        assert!(main.contains("Click its icon"));
        assert!(main.ends_with("\n\nThe app's log: candela-app.log"));
        assert!(gave_up(Lang::En, None).ends_with("Installed apps."));
    }
}
