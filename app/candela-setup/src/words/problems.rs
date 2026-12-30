//! Why something can't be done, for Setup and the uninstaller.

texts! {
    // The folder.
    WHOLE_DRIVE = [
        "{dir} is a whole drive; choose a folder on it.",
        "{dir} ist ein ganzes Laufwerk; wähle einen Ordner darauf.",
        "{dir} est un lecteur entier\u{a0}; choisissez un dossier dessus.",
        "{dir} es una unidad entera; elige una carpeta en ella.",
        "{dir} é uma unidade inteira; escolha uma pasta nela.",
    ];
    NOT_A_FULL_PATH = [
        "\"{dir}\" is not a full path, such as C:\\Users\\you\\Candela.",
        "„{dir}“ ist kein vollständiger Pfad wie C:\\Users\\du\\Candela.",
        "«\u{a0}{dir}\u{a0}» n’est pas un chemin complet, comme C:\\Users\\vous\\Candela.",
        "«{dir}» no es una ruta completa, como C:\\Users\\usuario\\Candela.",
        "“{dir}” não é um caminho completo, como C:\\Users\\usuario\\Candela.",
    ];
    PROTECTED = [
        "Candela can't be installed in {dir}: it updates itself, so it needs a folder your account can change without administrator rights.",
        "Candela kann nicht in {dir} installiert werden: Es aktualisiert sich selbst und braucht daher einen Ordner, den dein Konto ohne Administratorrechte ändern kann.",
        "Candela ne peut pas être installé dans {dir}\u{a0}: il se met à jour lui-même et a donc besoin d’un dossier que votre compte peut modifier sans droits d’administrateur.",
        "Candela no se puede instalar en {dir}: se actualiza solo, así que necesita una carpeta que tu cuenta pueda cambiar sin permisos de administrador.",
        "O Candela não pode ser instalado em {dir}: ele se atualiza sozinho, então precisa de uma pasta que sua conta possa alterar sem direitos de administrador.",
    ];
    NO_PROGRAM_FILES = [
        "Windows didn't say where Program Files is.",
        "Windows hat nicht gesagt, wo der Ordner „Programme“ ist.",
        "Windows n’a pas dit où se trouve «\u{a0}Programmes\u{a0}».",
        "Windows no dijo dónde está «Archivos de programa».",
        "O Windows não disse onde fica “Arquivos de Programas”.",
    ];

    // The package and its files.
    DAMAGED = [
        "The package in this setup is damaged ({why}). Download Candela-Setup.exe again.",
        "Das Paket in diesem Setup ist beschädigt ({why}). Lade Candela-Setup.exe noch einmal herunter.",
        "Le paquet de ce programme d’installation est endommagé ({why}). Téléchargez à nouveau Candela-Setup.exe.",
        "El paquete de este instalador está dañado ({why}). Descarga Candela-Setup.exe de nuevo.",
        "O pacote deste instalador está danificado ({why}). Baixe o Candela-Setup.exe de novo.",
    ];
    /// Why it is damaged.
    LACKS = [
        "it has no {file}",
        "{file} fehlt darin",
        "{file} n’y est pas",
        "le falta {file}",
        "falta {file}",
    ];
    NOT_CREATED = [
        "The folder {dir} could not be created: {why}",
        "Der Ordner {dir} konnte nicht erstellt werden: {why}",
        "Le dossier {dir} n’a pas pu être créé\u{a0}: {why}",
        "No se pudo crear la carpeta {dir}: {why}",
        "Não foi possível criar a pasta {dir}: {why}",
    ];
    NOT_WRITTEN = [
        "{file} could not be written: {why}",
        "{file} konnte nicht geschrieben werden: {why}",
        "{file} n’a pas pu être écrit\u{a0}: {why}",
        "No se pudo escribir {file}: {why}",
        "Não foi possível gravar {file}: {why}",
    ];
    NOT_DELETED = [
        "{file} could not be deleted: {why}",
        "{file} konnte nicht gelöscht werden: {why}",
        "{file} n’a pas pu être supprimé\u{a0}: {why}",
        "No se pudo eliminar {file}: {why}",
        "Não foi possível excluir {file}: {why}",
    ];
    IN_USE = [
        "{file} is in use and could not be replaced ({why}). Quit Candela and try again.",
        "{file} wird gerade benutzt und konnte nicht ersetzt werden ({why}). Beende Candela und versuche es noch einmal.",
        "{file} est utilisé et n’a pas pu être remplacé ({why}). Quittez Candela et réessayez.",
        "{file} está en uso y no se pudo reemplazar ({why}). Cierra Candela e inténtalo de nuevo.",
        "{file} está em uso e não pôde ser substituído ({why}). Encerre o Candela e tente de novo.",
    ];
    NOT_CANDELAS = [
        "{dir} holds files that aren't Candela's with the names of Candela's files ({files}), and Setup doesn't replace them. Choose an empty folder.",
        "In {dir} sind Dateien, die nicht zu Candela gehören, aber so heißen wie seine ({files}); das Setup ersetzt sie nicht. Wähle einen leeren Ordner.",
        "{dir} contient des fichiers qui ne sont pas à Candela mais portent les noms des siens ({files}), et le programme d’installation ne les remplace pas. Choisissez un dossier vide.",
        "{dir} contiene archivos que no son de Candela pero se llaman como los suyos ({files}), y el instalador no los reemplaza. Elige una carpeta vacía.",
        "{dir} contém arquivos que não são do Candela mas têm os nomes dos arquivos dele ({files}), e o instalador não os substitui. Escolha uma pasta vazia.",
    ];

    // Programs.
    NOT_STARTED = [
        "{program} could not be started: {why}",
        "{program} konnte nicht gestartet werden: {why}",
        "{program} n’a pas pu être démarré\u{a0}: {why}",
        "No se pudo iniciar {program}: {why}",
        "Não foi possível iniciar {program}: {why}",
    ];
    TOO_SLOW = [
        "{program} did not finish within {n} s.",
        "{program} war nach {n} s noch nicht fertig.",
        "{program} n’a pas terminé en {n} s.",
        "{program} no terminó en {n} s.",
        "{program} não terminou em {n} s.",
    ];
    NOT_CLOSED = [
        "{name} (process {pid}) could not be closed.",
        "{name} (Prozess {pid}) konnte nicht geschlossen werden.",
        "{name} (processus {pid}) n’a pas pu être fermé.",
        "No se pudo cerrar {name} (proceso {pid}).",
        "Não foi possível fechar {name} (processo {pid}).",
    ];
    NOT_ENDED = [
        "{name} (process {pid}) is still running and could not be ended.",
        "{name} (Prozess {pid}) läuft noch und konnte nicht beendet werden.",
        "{name} (processus {pid}) tourne encore et n’a pas pu être arrêté.",
        "{name} (proceso {pid}) sigue en marcha y no se pudo detener.",
        "{name} (processo {pid}) ainda está rodando e não pôde ser encerrado.",
    ];
    STILL_RUNNING = [
        "{name} (process {pid}) is still running.",
        "{name} (Prozess {pid}) läuft noch.",
        "{name} (processus {pid}) tourne encore.",
        "{name} (proceso {pid}) sigue en marcha.",
        "{name} (processo {pid}) ainda está rodando.",
    ];

    // The part with administrator rights.
    PART_WITHOUT_RIGHTS = [
        "Its part for all users ran without administrator rights.",
        "Sein Teil für alle Benutzer lief ohne Administratorrechte.",
        "Sa partie pour tous les utilisateurs a tourné sans droits d’administrateur.",
        "Su parte para todos los usuarios se ejecutó sin permisos de administrador.",
        "A parte dele para todos os usuários rodou sem direitos de administrador.",
    ];
    PACKAGE_DAMAGED = [
        "The package in this setup is damaged; download Candela-Setup.exe again.",
        "Das Paket in diesem Setup ist beschädigt; lade Candela-Setup.exe noch einmal herunter.",
        "Le paquet de ce programme d’installation est endommagé\u{a0}; téléchargez à nouveau Candela-Setup.exe.",
        "El paquete de este instalador está dañado; descarga Candela-Setup.exe de nuevo.",
        "O pacote deste instalador está danificado; baixe o Candela-Setup.exe de novo.",
    ];
    FILES_KEPT = [
        "Candela's files could not be put in Program Files, and the ones there were kept. The log says why: {log}",
        "Candelas Dateien konnten nicht unter „Programme“ abgelegt werden; die vorhandenen wurden behalten. Warum, steht im Protokoll: {log}",
        "Les fichiers de Candela n’ont pas pu être placés dans «\u{a0}Programmes\u{a0}», et ceux qui s’y trouvaient ont été conservés. Le journal dit pourquoi\u{a0}: {log}",
        "No se pudieron poner los archivos de Candela en «Archivos de programa», y se conservaron los que había. El motivo está en el registro: {log}",
        "Não foi possível colocar os arquivos do Candela em “Arquivos de Programas”, e os que estavam lá foram mantidos. O motivo está no log: {log}",
    ];
    WRONG_UNINSTALLER = [
        "The uninstaller is not in the folder of Candela for all users.",
        "Das Deinstallationsprogramm ist nicht im Ordner von Candela für alle Benutzer.",
        "Le programme de désinstallation n’est pas dans le dossier de Candela pour tous les utilisateurs.",
        "El desinstalador no está en la carpeta de Candela para todos los usuarios.",
        "O desinstalador não está na pasta do Candela para todos os usuários.",
    ];
    BUSY = [
        "Another Candela Setup or uninstaller is working on Candela for all users; try again once it has finished.",
        "Ein anderes Setup oder Deinstallationsprogramm arbeitet gerade an Candela für alle Benutzer; versuche es noch einmal, wenn es fertig ist.",
        "Un autre programme d’installation ou de désinstallation travaille sur Candela pour tous les utilisateurs\u{a0}; réessayez quand il aura terminé.",
        "Otro instalador o desinstalador está trabajando en Candela para todos los usuarios; inténtalo de nuevo cuando haya terminado.",
        "Outro instalador ou desinstalador está trabalhando no Candela para todos os usuários; tente de novo quando ele terminar.",
    ];
    /// A manufacturer's package writes a device's firmware: Candela isn't stopped (as its
    /// own update waits, the service's `update.rs`).
    FIRMWARE = [
        "A device's firmware is being updated: try again when that has finished.",
        "Die Firmware eines Geräts wird gerade aktualisiert: Versuche es noch einmal, wenn das fertig ist.",
        "Le firmware d’un appareil est en cours de mise à jour\u{a0}: réessayez quand ce sera terminé.",
        "Se está actualizando el firmware de un dispositivo: inténtalo de nuevo cuando haya terminado.",
        "O firmware de um dispositivo está sendo atualizado: tente de novo quando terminar.",
    ];
}
