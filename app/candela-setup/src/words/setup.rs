//! Setup's window (`page.rs` puts its pages together) and what an installation notes.
//! `&` stands before the letter that Alt presses; on one page each has its own.

texts! {
    TITLE = [
        "Candela Setup",
        "Candela-Setup",
        "Installation de Candela",
        "Instalación de Candela",
        "Instalação do Candela",
    ];
    // The README's sentence, as far as it fits in the line under the heading.
    SUBTITLE = [
        "Controls the lights, fans and screens in your PC",
        "Steuert Beleuchtung, Lüfter und Bildschirme in deinem PC",
        "Pilote l’éclairage, les ventilateurs et les écrans de votre PC",
        "Controla las luces, los ventiladores y las pantallas de tu PC",
        "Controla as luzes, as ventoinhas e as telas do seu PC",
    ];

    // The options.
    FOLDER = [
        "Install in this &folder:",
        "In diesen &Ordner installieren:",
        "Installer dans ce &dossier\u{a0}:",
        "Instalar en esta &carpeta:",
        "Instalar nesta &pasta:",
    ];
    FOLDER_MOVE = [
        "Move to this &folder:",
        "In diesen &Ordner verschieben:",
        "Déplacer dans ce &dossier\u{a0}:",
        "Mover a esta &carpeta:",
        "Mover para esta &pasta:",
    ];
    FOLDER_IS = [
        "Candela is in this &folder:",
        "Candela liegt in diesem &Ordner:",
        "Candela est dans ce &dossier\u{a0}:",
        "Candela está en esta &carpeta:",
        "O Candela está nesta &pasta:",
    ];
    BROWSE = ["&Browse…", "&Durchsuchen…", "&Parcourir…", "E&xaminar…", "P&rocurar…"];
    PICK_FOLDER = [
        "Choose where to install Candela",
        "Wähle, wohin Candela installiert wird",
        "Choisissez où installer Candela",
        "Elige dónde instalar Candela",
        "Escolha onde instalar o Candela",
    ];
    ALL_USERS = [
        "Install for &all users of this PC",
        "Für &alle Benutzer dieses PCs installieren",
        "Installer pour &tous les utilisateurs de ce PC",
        "Instalar para &todos los usuarios de este PC",
        "Instalar para &todos os usuários deste PC",
    ];
    ALL_USERS_HELP = [
        "Puts Candela in Program Files, which only administrators can change, and Windows asks for permission once. Recommended when Candela runs with administrator rights (RAM lighting, motherboard fans, CPU temperature, graphics card tuning). Every Windows account on this PC finds it in the Start menu and keeps its own settings and profiles.",
        "Legt Candela unter „Programme“ ab, wo nur Administratoren etwas ändern können; Windows fragt einmal um Erlaubnis. Empfohlen, wenn Candela mit Administratorrechten läuft (RAM-Beleuchtung, Mainboard-Lüfter, CPU-Temperatur, Grafikkarten-Tuning). Jedes Windows-Konto auf diesem PC findet es im Startmenü und behält seine eigenen Einstellungen und Profile.",
        "Place Candela dans «\u{a0}Programmes\u{a0}», que seuls les administrateurs peuvent modifier\u{a0}; Windows demande l’autorisation une fois. Conseillé si Candela a les droits d’administrateur (éclairage de la RAM, ventilateurs de la carte mère, température du CPU, réglage de la carte graphique). Chaque compte Windows du PC le trouve dans le menu Démarrer, avec ses propres paramètres et profils.",
        "Pone Candela en «Archivos de programa», que solo los administradores pueden cambiar; Windows pide permiso una vez. Recomendado si Candela se ejecuta con permisos de administrador (iluminación de la RAM, ventiladores de la placa base, temperatura de la CPU, ajuste de la tarjeta gráfica). Cada cuenta de Windows de este PC lo encuentra en el menú Inicio y conserva su propia configuración y sus perfiles.",
        "Coloca o Candela em “Arquivos de Programas”, que só administradores podem alterar; o Windows pede permissão uma vez. Recomendado se o Candela roda com direitos de administrador (iluminação da RAM, ventoinhas da placa-mãe, temperatura da CPU, ajuste da placa de vídeo). Cada conta do Windows neste PC o encontra no menu Iniciar e mantém suas próprias configurações e seus perfis.",
    ];
    ONLY_YOU = [
        "Only for your Windows account, without administrator rights.",
        "Nur für dein Windows-Konto, ohne Administratorrechte.",
        "Seulement pour votre compte Windows, sans droits d’administrateur.",
        "Solo para tu cuenta de Windows, sin permisos de administrador.",
        "Só para a sua conta do Windows, sem direitos de administrador.",
    ];
    MOVES = [
        "Your own copy in {dir} is removed afterwards. Your settings stay, and Candela starts with Windows as it does now.",
        "Deine eigene Kopie in {dir} wird danach entfernt. Deine Einstellungen bleiben, und Candela startet mit Windows so wie jetzt.",
        "Votre propre copie dans {dir} est ensuite supprimée. Vos paramètres restent, et Candela démarre avec Windows comme maintenant.",
        "Después se elimina tu propia copia en {dir}. Tu configuración se conserva, y Candela se inicia con Windows igual que ahora.",
        "Depois, sua própria cópia em {dir} é removida. Suas configurações ficam, e o Candela inicia com o Windows como agora.",
    ];
    /// `name`: "Candela 0.1.14", or "Candela" when its version isn't known.
    HERE = [
        "{name} is installed here.",
        "{name} ist hier installiert.",
        "{name} est installé ici.",
        "{name} está instalado aquí.",
        "{name} está instalado aqui.",
    ];
    HERE_ALL = [
        "{name} is installed here for all users.",
        "{name} ist hier für alle Benutzer installiert.",
        "{name} est installé ici pour tous les utilisateurs.",
        "{name} está instalado aquí para todos los usuarios.",
        "{name} está instalado aqui para todos os usuários.",
    ];
    REPLACES = [
        "Setup replaces its program files; your settings stay as they are.",
        "Das Setup ersetzt die Programmdateien; deine Einstellungen bleiben, wie sie sind.",
        "L’installation remplace les fichiers du programme\u{a0}; vos paramètres restent tels quels.",
        "La instalación reemplaza los archivos del programa; tu configuración se queda como está.",
        "A instalação substitui os arquivos do programa; suas configurações ficam como estão.",
    ];
    NEWER = [
        "That is newer than this setup; installing replaces it with {version}.",
        "Das ist neuer als dieses Setup; beim Installieren wird es durch {version} ersetzt.",
        "C’est plus récent que ce programme d’installation\u{a0}; l’installation le remplace par {version}.",
        "Es más reciente que este instalador; al instalar se reemplaza por {version}.",
        "É mais recente que este instalador; ao instalar, é substituído pela {version}.",
    ];

    // The terms: in short under the options, and whole on a page of their own with the licence after them.
    // The disclaimer on the website says the same about liability.
    TERMS_NOTE = [
        "Candela is free and comes without a warranty. It controls fans, clocks and firmware. By installing it you accept the licence and the terms on liability. It updates itself from GitHub, which you can turn off in its settings.",
        "Candela ist kostenlos und kommt ohne Garantie. Es steuert Lüfter, Taktraten und Firmware. Mit der Installation akzeptierst du die Lizenz und die Bedingungen zur Haftung. Es aktualisiert sich selbst über GitHub; das kannst du in den Einstellungen abschalten.",
        "Candela est gratuit et fourni sans garantie. Il agit sur les ventilateurs, les fréquences et le firmware. En l’installant, vous acceptez la licence et les conditions de responsabilité. Il se met à jour tout seul depuis GitHub, ce que vous pouvez désactiver dans ses paramètres.",
        "Candela es gratis y viene sin garantía. Controla ventiladores, frecuencias y firmware. Al instalarlo aceptas la licencia y las condiciones sobre la responsabilidad. Se actualiza solo desde GitHub; puedes desactivarlo en su configuración.",
        "O Candela é gratuito e vem sem garantia. Ele controla ventoinhas, frequências e firmware. Ao instalar, você aceita a licença e as condições sobre a responsabilidade. Ele se atualiza sozinho pelo GitHub; você pode desligar isso nas configurações dele.",
    ];
    TERMS = ["&Terms…", "&Bedingungen…", "&Conditions…", "Con&diciones…", "&Condições…"];
    BACK = ["&Back", "&Zurück", "&Retour", "&Volver", "&Voltar"];
    TERMS_HEADING = [
        "Licence and liability",
        "Lizenz und Haftung",
        "Licence et responsabilité",
        "Licencia y responsabilidad",
        "Licença e responsabilidade",
    ];
    TERMS_TEXT = [
        "Candela is free and you get it as it is. Nobody promises that it works on your PC, that it suits your devices or that nothing breaks. You use it at your own risk.\n\nNearly every driver has only been tried with pretend devices so far. If Candela runs your pump or your fans, watch the temperatures for the first minutes. Overclocking can crash the PC, and the maker of your card may refuse to cover it.\n\nCandela is a gift. Its author isn't liable for damage caused by slight negligence. This limit doesn't apply to injury to life, body or health, to intent or gross negligence, to faults the author knew about and kept quiet, or to claims under product liability law. For these the law's own rules hold, no more and no less.\n\nSections 7 and 8 of the licence are about this too. Where they say less in your favour, this text counts. The licence follows here.",
        "Candela ist kostenlos, und du bekommst es so, wie es ist. Niemand verspricht dir, dass es auf deinem PC läuft, zu deinen Geräten passt oder dass nichts kaputtgeht. Du nutzt es auf eigene Gefahr.\n\nFast jeder Treiber wurde bisher nur mit nachgemachten Geräten ausprobiert. Wenn Candela deine Pumpe oder deine Lüfter steuert, behalte in den ersten Minuten die Temperaturen im Auge. Übertakten kann den PC abstürzen lassen, und der Hersteller deiner Karte kann die Garantie dafür ablehnen.\n\nCandela ist ein Geschenk. Für Schäden durch leichte Fahrlässigkeit haftet der Autor nicht. Diese Grenze gilt nicht für Schäden an Leben, Körper oder Gesundheit, für Vorsatz und grobe Fahrlässigkeit, für Fehler, die der Autor kannte und verschwiegen hat, und für Ansprüche nach dem Produkthaftungsgesetz. Dafür gilt das Gesetz, nicht mehr und nicht weniger.\n\nUm die Haftung geht es auch in den Abschnitten 7 und 8 der Lizenz. Wo sie für dich ungünstiger sind, gilt dieser Text. Die Lizenz folgt hier auf Englisch.",
        "Candela est gratuit et vous le recevez tel quel. Personne ne promet qu’il marche sur votre PC, qu’il convienne à vos appareils ou que rien ne casse. Vous l’utilisez à vos risques.\n\nPresque tous les pilotes n’ont été essayés jusqu’ici qu’avec des appareils simulés. Si Candela commande votre pompe ou vos ventilateurs, surveillez les températures pendant les premières minutes. L’overclocking peut faire planter le PC, et le fabricant de votre carte peut refuser sa garantie.\n\nCandela est un cadeau. Son auteur ne répond pas des dommages causés par une négligence légère. Cette limite ne s’applique pas aux atteintes à la vie, au corps ou à la santé, à la faute intentionnelle ou à la négligence grave, aux défauts que l’auteur connaissait et a passés sous silence, ni aux demandes fondées sur la responsabilité du fait des produits défectueux. Dans ces cas, la loi s’applique, ni plus ni moins.\n\nLes sections 7 et 8 de la licence en parlent aussi. Là où elles vous sont moins favorables, c’est ce texte qui compte. La licence suit ici, en anglais.",
        "Candela es gratis y lo recibes tal como es. Nadie promete que funcione en tu PC, que vaya bien con tus dispositivos ni que no se estropee nada. Lo usas por tu cuenta y riesgo.\n\nCasi todos los controladores solo se han probado hasta ahora con dispositivos simulados. Si Candela maneja tu bomba o tus ventiladores, vigila las temperaturas los primeros minutos. El overclocking puede colgar el PC, y el fabricante de tu tarjeta puede negarse a cubrirla.\n\nCandela es un regalo. Su autor no responde de los daños causados por negligencia leve. Este límite no se aplica a los daños a la vida, al cuerpo o a la salud, al dolo o la negligencia grave, a los fallos que el autor conocía y calló, ni a las reclamaciones por productos defectuosos. En esos casos vale lo que dice la ley, ni más ni menos.\n\nLas secciones 7 y 8 de la licencia también tratan de esto. Donde te sean menos favorables, vale este texto. La licencia sigue aquí, en inglés.",
        "O Candela é gratuito e você o recebe como ele é. Ninguém promete que ele funcione no seu PC, que sirva para os seus dispositivos ou que nada quebre. Você usa por sua conta e risco.\n\nQuase todos os drivers só foram testados até agora com dispositivos simulados. Se o Candela controla sua bomba ou suas ventoinhas, fique de olho nas temperaturas nos primeiros minutos. O overclock pode travar o PC, e o fabricante da sua placa pode se recusar a cobri-la.\n\nO Candela é um presente. O autor não responde por danos causados por culpa leve. Esse limite não vale para danos à vida, ao corpo ou à saúde, para dolo ou culpa grave, para falhas que o autor conhecia e omitiu, nem para pedidos com base na lei sobre produtos defeituosos. Nesses casos vale o que a lei diz, nem mais nem menos.\n\nAs seções 7 e 8 da licença também tratam disso. Onde elas forem menos favoráveis a você, vale este texto. A licença vem a seguir, em inglês.",
    ];

    // The headings.
    INSTALL_HEADING = [
        "Install Candela {version}",
        "Candela {version} installieren",
        "Installer Candela {version}",
        "Instalar Candela {version}",
        "Instalar o Candela {version}",
    ];
    REINSTALL_HEADING = [
        "Reinstall Candela {version}",
        "Candela {version} neu installieren",
        "Réinstaller Candela {version}",
        "Reinstalar Candela {version}",
        "Reinstalar o Candela {version}",
    ];
    UPDATE_HEADING = [
        "Update Candela to {version}",
        "Candela auf {version} aktualisieren",
        "Mettre à jour Candela vers {version}",
        "Actualizar Candela a {version}",
        "Atualizar o Candela para {version}",
    ];
    MOVE_HEADING = [
        "Move Candela to all users",
        "Candela auf alle Benutzer umstellen",
        "Passer Candela à tous les utilisateurs",
        "Pasar Candela a todos los usuarios",
        "Passar o Candela para todos os usuários",
    ];
    UPDATING = [
        "Updating Candela…",
        "Candela wird aktualisiert…",
        "Mise à jour de Candela…",
        "Actualizando Candela…",
        "Atualizando o Candela…",
    ];
    INSTALLING = [
        "Installing Candela…",
        "Candela wird installiert…",
        "Installation de Candela…",
        "Instalando Candela…",
        "Instalando o Candela…",
    ];
    MOVING = [
        "Moving Candela to all users…",
        "Candela wird auf alle Benutzer umgestellt…",
        "Passage de Candela à tous les utilisateurs…",
        "Pasando Candela a todos los usuarios…",
        "Passando o Candela para todos os usuários…",
    ];
    INSTALLING_FOR_ALL = [
        "Installing Candela for all users…",
        "Candela wird für alle Benutzer installiert…",
        "Installation de Candela pour tous les utilisateurs…",
        "Instalando Candela para todos los usuarios…",
        "Instalando o Candela para todos os usuários…",
    ];
    INSTALLED = [
        "Candela is installed",
        "Candela ist installiert",
        "Candela est installé",
        "Candela está instalado",
        "O Candela está instalado",
    ];
    INSTALLED_FOR_ALL = [
        "Candela is installed for all users",
        "Candela ist für alle Benutzer installiert",
        "Candela est installé pour tous les utilisateurs",
        "Candela está instalado para todos los usuarios",
        "O Candela está instalado para todos os usuários",
    ];
    UPDATED = [
        "Candela is updated",
        "Candela ist aktualisiert",
        "Candela est à jour",
        "Candela está actualizado",
        "O Candela está atualizado",
    ];
    NOT_INSTALLED = [
        "Candela could not be installed",
        "Candela konnte nicht installiert werden",
        "Candela n’a pas pu être installé",
        "No se pudo instalar Candela",
        "Não foi possível instalar o Candela",
    ];

    // The buttons.
    INSTALL = ["&Install", "&Installieren", "&Installer", "&Instalar", "&Instalar"];
    /// Over a newer version.
    INSTALL_OLDER = [
        "&Install {version}",
        "{version} &installieren",
        "&Installer {version}",
        "&Instalar {version}",
        "&Instalar a {version}",
    ];
    REINSTALL = ["&Reinstall", "&Neu installieren", "&Réinstaller", "&Reinstalar", "R&einstalar"];
    UPDATE = ["&Update", "Akt&ualisieren", "&Mettre à jour", "&Actualizar", "&Atualizar"];
    MOVE = ["&Move", "&Verschieben", "Dép&lacer", "&Mover", "M&over"];
    CANCEL = ["Cancel", "Abbrechen", "Annuler", "Cancelar", "Cancelar"];
    FINISH = ["&Finish", "&Fertig", "&Terminer", "&Finalizar", "&Concluir"];
    CLOSE = ["&Close", "&Schließen", "&Fermer", "&Cerrar", "&Fechar"];
    OPEN_NOW = [
        "&Open Candela now",
        "Candela &jetzt öffnen",
        "&Ouvrir Candela maintenant",
        "&Abrir Candela ahora",
        "&Abrir o Candela agora",
    ];

    // What it did.
    IS_IN = [
        "Candela {version} is in:\n{dir}",
        "Candela {version} liegt in:\n{dir}",
        "Candela {version} est dans\u{a0}:\n{dir}",
        "Candela {version} está en:\n{dir}",
        "O Candela {version} está em:\n{dir}",
    ];
    OWN_REMOVED = [
        "Your own copy in {dir} was removed; your settings stay.",
        "Deine eigene Kopie in {dir} wurde entfernt; deine Einstellungen bleiben.",
        "Votre propre copie dans {dir} a été supprimée\u{a0}; vos paramètres restent.",
        "Se eliminó tu propia copia en {dir}; tu configuración se conserva.",
        "Sua própria cópia em {dir} foi removida; suas configurações ficam.",
    ];
    STARTS = [
        "It starts when you sign in to Windows.",
        "Es startet, wenn du dich bei Windows anmeldest.",
        "Il démarre quand vous ouvrez une session Windows.",
        "Se inicia cuando inicias sesión en Windows.",
        "Ele inicia quando você entra no Windows.",
    ];
    OPEN_FROM_MENU = [
        "Open it from the Start menu: Candela.",
        "Öffne es über das Startmenü: Candela.",
        "Ouvrez-le depuis le menu Démarrer\u{a0}: Candela.",
        "Ábrelo desde el menú Inicio: Candela.",
        "Abra-o pelo menu Iniciar: Candela.",
    ];
    OTHERS = [
        "Other Windows accounts find it in the Start menu too, and each sets up starting with Windows when it first opens Candela.",
        "Andere Windows-Konten finden es ebenfalls im Startmenü; jedes richtet den Start mit Windows ein, wenn es Candela zum ersten Mal öffnet.",
        "Les autres comptes Windows le trouvent aussi dans le menu Démarrer\u{a0}; chacun configure le démarrage avec Windows à la première ouverture de Candela.",
        "Las demás cuentas de Windows también lo encuentran en el menú Inicio, y cada una configura el inicio con Windows la primera vez que abre Candela.",
        "As outras contas do Windows também o encontram no menu Iniciar, e cada uma configura o início com o Windows ao abrir o Candela pela primeira vez.",
    ];
    LOG = [
        "Setup's log: {log}",
        "Das Protokoll des Setups: {log}",
        "Le journal de l’installation\u{a0}: {log}",
        "El registro de la instalación: {log}",
        "O log da instalação: {log}",
    ];
    LOGS = [
        "Setup's logs: {log} and {other}",
        "Die Protokolle des Setups: {log} und {other}",
        "Les journaux de l’installation\u{a0}: {log} et {other}",
        "Los registros de la instalación: {log} y {other}",
        "Os logs da instalação: {log} e {other}",
    ];

    // Its notes.
    AUTOSTART_FAILED = [
        "Candela could not be set up to start with Windows: {why}",
        "Candela konnte nicht so eingerichtet werden, dass es mit Windows startet: {why}",
        "Candela n’a pas pu être configuré pour démarrer avec Windows\u{a0}: {why}",
        "No se pudo configurar Candela para iniciarse con Windows: {why}",
        "Não foi possível configurar o Candela para iniciar com o Windows: {why}",
    ];
    ELSEWHERE = [
        "Windows still starts the Candela in {dir}. To start this one instead, untick and tick \"Start with Windows\" in the menu of Candela's tray icon.",
        "Windows startet weiterhin das Candela in {dir}. Damit stattdessen dieses startet, schalte „Mit Windows starten“ im Menü von Candelas Symbol im Infobereich aus und wieder ein.",
        "Windows démarre toujours le Candela de {dir}. Pour démarrer celui-ci à la place, décochez puis cochez «\u{a0}Démarrer avec Windows\u{a0}» dans le menu de l’icône de Candela, dans la zone de notification.",
        "Windows sigue iniciando el Candela de {dir}. Para iniciar este en su lugar, desmarca y vuelve a marcar «Iniciar con Windows» en el menú del icono de Candela en la bandeja.",
        "O Windows continua iniciando o Candela de {dir}. Para iniciar este no lugar dele, desmarque e marque de novo “Iniciar com o Windows” no menu do ícone do Candela na bandeja.",
    ];
    /// After a failed copy, when the Candela that ran was started again.
    OLD_RUNS_AGAIN = [
        "The version you had runs again.",
        "Die bisherige Version läuft wieder.",
        "La version précédente fonctionne de nouveau.",
        "La versión que tenías vuelve a funcionar.",
        "A versão que você tinha voltou a funcionar.",
    ];
    NOT_OPENED = [
        "Setup runs with administrator rights, so it didn't start Candela (it would run with them too). Open Candela from the Start menu.",
        "Das Setup läuft mit Administratorrechten und hat Candela deshalb nicht gestartet (es würde sonst auch damit laufen). Öffne Candela über das Startmenü.",
        "Le programme d’installation tourne avec les droits d’administrateur, il n’a donc pas démarré Candela (qui les aurait aussi). Ouvrez Candela depuis le menu Démarrer.",
        "El instalador se ejecuta con permisos de administrador, así que no inició Candela (también los tendría). Abre Candela desde el menú Inicio.",
        "O instalador está rodando com direitos de administrador, por isso não iniciou o Candela (que também os teria). Abra o Candela pelo menu Iniciar.",
    ];
    ENTRY_FAILED = [
        "Candela could not be added to Installed apps: {why}",
        "Candela konnte nicht zu „Installierte Apps“ hinzugefügt werden: {why}",
        "Candela n’a pas pu être ajouté aux Applications installées\u{a0}: {why}",
        "No se pudo añadir Candela a Aplicaciones instaladas: {why}",
        "Não foi possível adicionar o Candela a Aplicativos instalados: {why}",
    ];
    ENTRY_FAILED_LOG = [
        "Candela could not be added to Installed apps. The log says why: {log}",
        "Candela konnte nicht zu „Installierte Apps“ hinzugefügt werden. Warum, steht im Protokoll: {log}",
        "Candela n’a pas pu être ajouté aux Applications installées. Le journal dit pourquoi\u{a0}: {log}",
        "No se pudo añadir Candela a Aplicaciones instaladas. El motivo está en el registro: {log}",
        "Não foi possível adicionar o Candela a Aplicativos instalados. O motivo está no log: {log}",
    ];
    SHORTCUTS_FAILED = [
        "The Start-menu shortcuts for all users could not be created; Candela is in {dir}.",
        "Die Verknüpfungen im Startmenü für alle Benutzer konnten nicht erstellt werden; Candela liegt in {dir}.",
        "Les raccourcis du menu Démarrer pour tous les utilisateurs n’ont pas pu être créés\u{a0}; Candela est dans {dir}.",
        "No se pudieron crear los accesos directos del menú Inicio para todos los usuarios; Candela está en {dir}.",
        "Não foi possível criar os atalhos do menu Iniciar para todos os usuários; o Candela está em {dir}.",
    ];
    KEPT_RUNNING = [
        "A Candela program kept running, perhaps in another Windows account; it runs the new version from its next start.",
        "Ein Programm von Candela lief weiter, vielleicht in einem anderen Windows-Konto; ab seinem nächsten Start läuft es in der neuen Version.",
        "Un programme de Candela a continué de tourner, peut-être dans un autre compte Windows\u{a0}; il passera à la nouvelle version à son prochain démarrage.",
        "Un programa de Candela siguió en marcha, quizá en otra cuenta de Windows; usará la nueva versión la próxima vez que se inicie.",
        "Um programa do Candela continuou rodando, talvez em outra conta do Windows; ele usa a nova versão a partir do próximo início.",
    ];
    TASK_NOT_MOVED = [
        "Candela's login task, which starts it with administrator rights when you sign in, could not be moved to the new folder. Set it up again in Candela: Settings › General › Start with Windows.",
        "Candelas Anmeldeaufgabe, die es bei der Anmeldung mit Administratorrechten startet, konnte nicht auf den neuen Ordner umgestellt werden. Richte sie in Candela neu ein: Einstellungen › Allgemein › Mit Windows starten.",
        "La tâche de connexion de Candela, qui le démarre avec les droits d’administrateur à l’ouverture de session, n’a pas pu être déplacée vers le nouveau dossier. Configurez-la à nouveau dans Candela\u{a0}: Paramètres › Général › Démarrer avec Windows.",
        "La tarea de inicio de sesión de Candela, que lo inicia con permisos de administrador al iniciar sesión, no se pudo pasar a la nueva carpeta. Configúrala de nuevo en Candela: Configuración › General › Iniciar con Windows.",
        "A tarefa de logon do Candela, que o inicia com direitos de administrador quando você entra, não pôde ser passada para a nova pasta. Configure-a de novo no Candela: Configurações › Geral › Iniciar com o Windows.",
    ];
    TASK_STILL_OLD = [
        "Candela's login task, which started it with administrator rights when you sign in, still points at your removed copy. Set it up again in Candela: Settings › General › Start with Windows.",
        "Candelas Anmeldeaufgabe, die es bei der Anmeldung mit Administratorrechten gestartet hat, zeigt noch auf deine entfernte Kopie. Richte sie in Candela neu ein: Einstellungen › Allgemein › Mit Windows starten.",
        "La tâche de connexion de Candela, qui le démarrait avec les droits d’administrateur à l’ouverture de session, pointe encore vers votre copie supprimée. Configurez-la à nouveau dans Candela\u{a0}: Paramètres › Général › Démarrer avec Windows.",
        "La tarea de inicio de sesión de Candela, que lo iniciaba con permisos de administrador al iniciar sesión, sigue apuntando a tu copia eliminada. Configúrala de nuevo en Candela: Configuración › General › Iniciar con Windows.",
        "A tarefa de logon do Candela, que o iniciava com direitos de administrador quando você entrava, ainda aponta para a sua cópia removida. Configure-a de novo no Candela: Configurações › Geral › Iniciar com o Windows.",
    ];
    RUN_ENTRY_STILL_OLD = [
        "The entry \"{name}\" that starts Candela when you sign in still points at your removed copy: {why}",
        "Der Eintrag „{name}“, der Candela bei der Anmeldung startet, zeigt noch auf deine entfernte Kopie: {why}",
        "L’entrée «\u{a0}{name}\u{a0}», qui démarre Candela à l’ouverture de session, pointe encore vers votre copie supprimée\u{a0}: {why}",
        "La entrada «{name}», que inicia Candela al iniciar sesión, sigue apuntando a tu copia eliminada: {why}",
        "A entrada “{name}”, que inicia o Candela quando você entra, ainda aponta para a sua cópia removida: {why}",
    ];
    OWN_IN_USE = [
        "Some files of your own copy are in use and stay in {dir}: {files}. Delete them after a restart.",
        "Einige Dateien deiner eigenen Kopie werden gerade benutzt und bleiben in {dir}: {files}. Lösche sie nach einem Neustart.",
        "Certains fichiers de votre propre copie sont utilisés et restent dans {dir}\u{a0}: {files}. Supprimez-les après un redémarrage.",
        "Algunos archivos de tu propia copia están en uso y se quedan en {dir}: {files}. Elimínalos después de reiniciar.",
        "Alguns arquivos da sua própria cópia estão em uso e ficam em {dir}: {files}. Exclua-os depois de reiniciar.",
    ];

    // Why it can't.
    CANT_INSTALL = [
        "Candela can't be installed: {why}",
        "Candela kann nicht installiert werden: {why}",
        "Impossible d’installer Candela\u{a0}: {why}",
        "No se puede instalar Candela: {why}",
        "Não é possível instalar o Candela: {why}",
    ];
    CANT_INSTALL_ALL = [
        "Candela can't be installed for all users: {why}",
        "Candela kann nicht für alle Benutzer installiert werden: {why}",
        "Impossible d’installer Candela pour tous les utilisateurs\u{a0}: {why}",
        "No se puede instalar Candela para todos los usuarios: {why}",
        "Não é possível instalar o Candela para todos os usuários: {why}",
    ];
    NO_LOCALAPPDATA = [
        "LOCALAPPDATA is not set, so Setup doesn't know where to install.",
        "LOCALAPPDATA ist nicht gesetzt, daher weiß das Setup nicht, wohin es installieren soll.",
        "LOCALAPPDATA n’est pas défini, le programme d’installation ne sait donc pas où installer.",
        "LOCALAPPDATA no está definido, así que el instalador no sabe dónde instalar.",
        "LOCALAPPDATA não está definido, então o instalador não sabe onde instalar.",
    ];
    NO_WINDOW = [
        "Setup's window could not be shown: {why}",
        "Das Fenster des Setups konnte nicht gezeigt werden: {why}",
        "La fenêtre d’installation n’a pas pu être affichée\u{a0}: {why}",
        "No se pudo mostrar la ventana del instalador: {why}",
        "Não foi possível mostrar a janela do instalador: {why}",
    ];
    NO_FOLDER_DIALOG = [
        "The folder dialog could not be opened: {why}",
        "Die Ordnerauswahl konnte nicht geöffnet werden: {why}",
        "La fenêtre de choix du dossier n’a pas pu être ouverte\u{a0}: {why}",
        "No se pudo abrir la ventana para elegir la carpeta: {why}",
        "Não foi possível abrir a janela de escolha da pasta: {why}",
    ];
    TYPE_A_FOLDER = [
        "Type or choose the folder to install Candela in.",
        "Gib den Ordner ein, in den Candela installiert werden soll, oder wähle ihn aus.",
        "Saisissez ou choisissez le dossier où installer Candela.",
        "Escribe o elige la carpeta donde instalar Candela.",
        "Digite ou escolha a pasta onde instalar o Candela.",
    ];
    STOPPED = [
        "Setup stopped because of an internal error.",
        "Das Setup wurde wegen eines internen Fehlers abgebrochen.",
        "L’installation s’est arrêtée à cause d’une erreur interne.",
        "La instalación se detuvo por un error interno.",
        "A instalação parou por causa de um erro interno.",
    ];
    RUNNING_ALREADY = [
        "Candela Setup is already running.",
        "Das Candela-Setup läuft bereits.",
        "L’installation de Candela est déjà en cours.",
        "El instalador de Candela ya está en marcha.",
        "O instalador do Candela já está em execução.",
    ];
    START_NORMALLY = [
        "Candela Setup doesn't need to be started with administrator rights: it works in your own Windows account, and asks Windows for permission itself when installing for all users. Please start it normally (double-click it), not with \"Run as administrator\".",
        "Das Candela-Setup muss nicht mit Administratorrechten gestartet werden: Es arbeitet in deinem eigenen Windows-Konto und bittet Windows selbst um Erlaubnis, wenn es für alle Benutzer installiert. Bitte starte es normal (mit einem Doppelklick), nicht mit „Als Administrator ausführen“.",
        "Le programme d’installation de Candela n’a pas besoin d’être lancé avec les droits d’administrateur\u{a0}: il travaille dans votre propre compte Windows et demande lui-même l’autorisation à Windows quand il installe pour tous les utilisateurs. Lancez-le normalement (par un double-clic), pas avec «\u{a0}Exécuter en tant qu’administrateur\u{a0}».",
        "No hace falta iniciar el instalador de Candela con permisos de administrador: trabaja en tu propia cuenta de Windows y pide permiso a Windows él mismo cuando instala para todos los usuarios. Inícialo normalmente (con un doble clic), no con «Ejecutar como administrador».",
        "Não é preciso iniciar o instalador do Candela com direitos de administrador: ele trabalha na sua própria conta do Windows e pede ele mesmo permissão ao Windows quando instala para todos os usuários. Inicie-o normalmente (com um clique duplo), não com “Executar como administrador”.",
    ];
    OWN_FILE = [
        "Setup can't find its own file: {why}",
        "Das Setup findet seine eigene Datei nicht: {why}",
        "Le programme d’installation ne trouve pas son propre fichier\u{a0}: {why}",
        "El instalador no encuentra su propio archivo: {why}",
        "O instalador não encontra o próprio arquivo: {why}",
    ];
    DLLS_NEXT_TO_IT = [
        "The folder Setup is in also holds DLL files named like Windows' own ({files}), which Windows could load into Setup when it runs with administrator rights. Put Candela-Setup.exe in a folder of its own and start it from there.",
        "In dem Ordner, in dem das Setup liegt, sind auch DLL-Dateien, die wie die von Windows heißen ({files}). Windows könnte sie in das Setup laden, wenn es mit Administratorrechten läuft. Lege Candela-Setup.exe in einen eigenen Ordner und starte es von dort.",
        "Le dossier du programme d’installation contient aussi des fichiers DLL nommés comme ceux de Windows ({files}), que Windows pourrait charger dans le programme d’installation quand il tourne avec les droits d’administrateur. Placez Candela-Setup.exe seul dans un dossier et lancez-le de là.",
        "La carpeta donde está el instalador también contiene archivos DLL con nombres como los de Windows ({files}), que Windows podría cargar en el instalador cuando se ejecuta con permisos de administrador. Pon Candela-Setup.exe en una carpeta propia e inícialo desde allí.",
        "A pasta em que o instalador está também contém arquivos DLL com nomes iguais aos do Windows ({files}), que o Windows poderia carregar no instalador quando ele roda com direitos de administrador. Coloque o Candela-Setup.exe em uma pasta só dele e inicie-o de lá.",
    ];
    DECLINED = [
        "Windows' permission prompt was declined, so Candela was not installed for all users.",
        "Die Windows-Abfrage wurde abgelehnt, daher wurde Candela nicht für alle Benutzer installiert.",
        "La demande d’autorisation de Windows a été refusée, Candela n’a donc pas été installé pour tous les utilisateurs.",
        "Se rechazó el aviso de permiso de Windows, así que Candela no se instaló para todos los usuarios.",
        "O pedido de permissão do Windows foi recusado, então o Candela não foi instalado para todos os usuários.",
    ];
    OWN_STAYS = [
        "Your own copy in {dir} stays as it was.",
        "Deine eigene Kopie in {dir} bleibt, wie sie war.",
        "Votre propre copie dans {dir} reste telle quelle.",
        "Tu propia copia en {dir} se queda como estaba.",
        "Sua própria cópia em {dir} fica como estava.",
    ];
    NO_RIGHTS = [
        "Windows could not start Setup with administrator rights: {why}",
        "Windows konnte das Setup nicht mit Administratorrechten starten: {why}",
        "Windows n’a pas pu lancer le programme d’installation avec les droits d’administrateur\u{a0}: {why}",
        "Windows no pudo iniciar el instalador con permisos de administrador: {why}",
        "O Windows não conseguiu iniciar o instalador com direitos de administrador: {why}",
    ];
    NOT_THERE = [
        "Setup's part for all users ended, but Candela is not in {dir}. Its log: {log}",
        "Der Teil des Setups für alle Benutzer ist fertig, aber Candela ist nicht in {dir}. Sein Protokoll: {log}",
        "La partie de l’installation pour tous les utilisateurs est terminée, mais Candela n’est pas dans {dir}. Son journal\u{a0}: {log}",
        "La parte de la instalación para todos los usuarios terminó, pero Candela no está en {dir}. Su registro: {log}",
        "A parte da instalação para todos os usuários terminou, mas o Candela não está em {dir}. O log dela: {log}",
    ];
    PART_STOPPED = [
        "Setup's part for all users stopped unexpectedly (exit code {code}). Its log: {log}",
        "Der Teil des Setups für alle Benutzer wurde unerwartet beendet (Exitcode {code}). Sein Protokoll: {log}",
        "La partie de l’installation pour tous les utilisateurs s’est arrêtée de façon inattendue (code de sortie {code}). Son journal\u{a0}: {log}",
        "La parte de la instalación para todos los usuarios se detuvo de forma inesperada (código de salida {code}). Su registro: {log}",
        "A parte da instalação para todos os usuários parou de forma inesperada (código de saída {code}). O log dela: {log}",
    ];
}
