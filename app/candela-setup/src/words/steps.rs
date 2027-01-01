//! What Setup or the uninstaller is doing, under the moving bar. Setup's window makes
//! room for the longest (`layout.rs`).

texts! {
    GETTING_READY = ["Getting ready…", "Wird vorbereitet…", "Préparation…", "Preparando…", "Preparando…"];
    CLOSING_APP = [
        "Closing Candela's tray app…",
        "Candelas Symbol im Infobereich wird geschlossen…",
        "Fermeture de l’app Candela de la zone de notification…",
        "Cerrando la app de Candela de la bandeja…",
        "Fechando o app do Candela na bandeja…",
    ];
    STOPPING_SERVICE = [
        "Stopping Candela (it hands the devices back first)…",
        "Candela wird beendet (es gibt zuerst die Geräte zurück)…",
        "Arrêt de Candela (il rend d’abord les appareils)…",
        "Deteniendo Candela (primero devuelve los dispositivos)…",
        "Parando o Candela (ele devolve os dispositivos antes)…",
    ];
    /// Uninstalling, after a service that had to be ended by force.
    HANDING_FANS_BACK = [
        "Handing the fans back to the board (up to 90 seconds)…",
        "Die Lüfter werden ans Mainboard zurückgegeben (bis zu 90 Sekunden)…",
        "Rétrocession des ventilateurs à la carte mère (jusqu’à 90 secondes)…",
        "Devolviendo los ventiladores a la placa base (hasta 90 segundos)…",
        "Devolvendo as ventoinhas à placa-mãe (até 90 segundos)…",
    ];
    WAITING_FOR_SCREEN = [
        "Candela is writing a screen's memory, which must not be cut off. Waiting up to 5 minutes…",
        "Candela schreibt gerade den Speicher eines Displays, das darf nicht abbrechen. Bis zu 5 Minuten Wartezeit…",
        "Candela écrit la mémoire d’un écran, ce qui ne doit pas être interrompu. Attente de 5 minutes au plus…",
        "Candela está escribiendo la memoria de una pantalla y no se debe interrumpir. Espera de hasta 5 minutos…",
        "O Candela está gravando a memória de uma tela e não pode ser interrompido. Espera de até 5 minutos…",
    ];
    STOPPING = [
        "Stopping Candela…",
        "Candela wird beendet…",
        "Arrêt de Candela…",
        "Deteniendo Candela…",
        "Parando o Candela…",
    ];

    // Installing.
    COPYING = [
        "Copying Candela's files…",
        "Candelas Dateien werden kopiert…",
        "Copie des fichiers de Candela…",
        "Copiando los archivos de Candela…",
        "Copiando os arquivos do Candela…",
    ];
    ADDING_START = [
        "Adding Candela to the Start menu and to what starts with Windows…",
        "Candela wird zum Startmenü und zu dem, was mit Windows startet, hinzugefügt…",
        "Ajout de Candela au menu Démarrer et à ce qui démarre avec Windows…",
        "Añadiendo Candela al menú Inicio y a lo que se inicia con Windows…",
        "Adicionando o Candela ao menu Iniciar e ao que inicia com o Windows…",
    ];
    STARTING = [
        "Starting Candela…",
        "Candela wird gestartet…",
        "Démarrage de Candela…",
        "Iniciando Candela…",
        "Iniciando o Candela…",
    ];
    INSTALLING_ALL = [
        "Installing Candela for all users (Windows asks for permission)…",
        "Candela wird für alle Benutzer installiert (Windows fragt um Erlaubnis)…",
        "Installation de Candela pour tous les utilisateurs (Windows demande l’autorisation)…",
        "Instalando Candela para todos los usuarios (Windows pide permiso)…",
        "Instalando o Candela para todos os usuários (o Windows pede permissão)…",
    ];
    INSTALLING_ALL_WAITS = [
        "Installing Candela for all users (Windows asks for permission). First a screen's memory is written, up to 5 minutes…",
        "Candela wird für alle Benutzer installiert (Windows fragt um Erlaubnis). Vorher wird der Speicher eines Displays fertig geschrieben, bis zu 5 Minuten…",
        "Installation de Candela pour tous les utilisateurs (Windows demande l’autorisation). Avant, la mémoire d’un écran finit d’être écrite, 5 minutes au plus…",
        "Instalando Candela para todos los usuarios (Windows pide permiso). Antes se termina de escribir la memoria de una pantalla, hasta 5 minutos…",
        "Instalando o Candela para todos os usuários (o Windows pede permissão). Antes termina a gravação da memória de uma tela, até 5 minutos…",
    ];
    STOPPING_OWN = [
        "Stopping your own copy of Candela…",
        "Deine eigene Kopie von Candela wird beendet…",
        "Arrêt de votre propre copie de Candela…",
        "Deteniendo tu propia copia de Candela…",
        "Parando sua própria cópia do Candela…",
    ];
    REMOVING_OWN = [
        "Removing your own copy of Candela…",
        "Deine eigene Kopie von Candela wird entfernt…",
        "Suppression de votre propre copie de Candela…",
        "Quitando tu propia copia de Candela…",
        "Removendo sua própria cópia do Candela…",
    ];

    // Uninstalling.
    REMOVING_START = [
        "Removing Candela from the Start menu and from what starts with Windows…",
        "Candela wird aus dem Startmenü und aus dem, was mit Windows startet, entfernt…",
        "Retrait de Candela du menu Démarrer et de ce qui démarre avec Windows…",
        "Quitando Candela del menú Inicio y de lo que se inicia con Windows…",
        "Removendo o Candela do menu Iniciar e do que inicia com o Windows…",
    ];
    REMOVING_TASK = [
        "Removing Candela's login task (Windows asks for permission)…",
        "Candelas Anmeldeaufgabe wird entfernt (Windows fragt um Erlaubnis)…",
        "Suppression de la tâche de connexion de Candela (Windows demande l’autorisation)…",
        "Quitando la tarea de inicio de sesión de Candela (Windows pide permiso)…",
        "Removendo a tarefa de logon do Candela (o Windows pede permissão)…",
    ];
    REMOVING_TASKS = [
        "Removing every account's login task and the Start-menu shortcuts…",
        "Die Anmeldeaufgaben aller Konten und die Verknüpfungen im Startmenü werden entfernt…",
        "Suppression de la tâche de connexion de chaque compte et des raccourcis du menu Démarrer…",
        "Quitando la tarea de inicio de sesión de cada cuenta y los accesos directos del menú Inicio…",
        "Removendo a tarefa de logon de cada conta e os atalhos do menu Iniciar…",
    ];
    RESTORING_STARTUPS = [
        "Turning back on the programs Candela kept from starting with Windows…",
        "Die Programme, die Candela am Start mit Windows gehindert hat, werden wieder eingeschaltet…",
        "Réactivation des programmes que Candela empêchait de démarrer avec Windows…",
        "Volviendo a activar los programas que Candela impedía iniciar con Windows…",
        "Reativando os programas que o Candela impedia de iniciar com o Windows…",
    ];
    RESTORING_VOLUMES = [
        "Putting back the volumes Candela's audio mixes gave your programs…",
        "Die Lautstärken, die Candelas Audio-Mixe deinen Programmen gegeben haben, werden zurückgesetzt…",
        "Rétablissement des volumes que les mixages audio de Candela ont donnés à vos programmes…",
        "Restableciendo los volúmenes que las mezclas de audio de Candela dieron a tus programas…",
        "Restaurando os volumes que as mixagens de áudio do Candela deram aos seus programas…",
    ];
    REMOVING_LIBRARIES = [
        "Removing Candela's game libraries from Windows' system folders (Windows asks for permission)…",
        "Candelas Spielebibliotheken werden aus den Systemordnern von Windows entfernt (Windows fragt um Erlaubnis)…",
        "Suppression des bibliothèques de jeu de Candela des dossiers système de Windows (Windows demande l’autorisation)…",
        "Quitando las bibliotecas de juegos de Candela de las carpetas del sistema de Windows (Windows pide permiso)…",
        "Removendo as bibliotecas de jogos do Candela das pastas do sistema do Windows (o Windows pede permissão)…",
    ];
    REMOVING_PLUGIN = [
        "Taking Candela's audio plugin off your microphones and outputs (Windows asks for permission, and Windows Audio restarts)…",
        "Candelas Audio-Plugin wird von deinen Mikrofonen und Ausgängen entfernt (Windows fragt um Erlaubnis, und Windows-Audio startet neu)…",
        "Retrait du plugin audio de Candela de vos microphones et sorties (Windows demande l’autorisation, et Audio Windows redémarre)…",
        "Quitando el plugin de audio de Candela de tus micrófonos y salidas (Windows pide permiso y Audio de Windows se reinicia)…",
        "Removendo o plugin de áudio do Candela dos seus microfones e saídas (o Windows pede permissão, e o Áudio do Windows reinicia)…",
    ];
    /// With the rights already there.
    REMOVING_PLUGIN_ALL = [
        "Taking Candela's audio plugin off the microphones and outputs (Windows Audio restarts)…",
        "Candelas Audio-Plugin wird von den Mikrofonen und Ausgängen entfernt (Windows-Audio startet neu)…",
        "Retrait du plugin audio de Candela des microphones et des sorties (Audio Windows redémarre)…",
        "Quitando el plugin de audio de Candela de los micrófonos y las salidas (Audio de Windows se reinicia)…",
        "Removendo o plugin de áudio do Candela dos microfones e das saídas (o Áudio do Windows reinicia)…",
    ];
    LAYOUTS_OFF = [
        "Taking the keyboard layouts you made with Candela out of your list of keyboards…",
        "Die Tastaturlayouts, die du mit Candela erstellt hast, werden aus deiner Tastaturliste genommen…",
        "Retrait des dispositions de clavier créées avec Candela de votre liste de claviers…",
        "Quitando de tu lista de teclados las distribuciones que creaste con Candela…",
        "Tirando da sua lista de teclados os layouts que você criou com o Candela…",
    ];
    REMOVING_LAYOUTS = [
        "Removing the keyboard layouts you made with Candela (Windows asks for permission)…",
        "Die Tastaturlayouts, die du mit Candela erstellt hast, werden entfernt (Windows fragt um Erlaubnis)…",
        "Suppression des dispositions de clavier créées avec Candela (Windows demande l’autorisation)…",
        "Quitando las distribuciones de teclado que creaste con Candela (Windows pide permiso)…",
        "Removendo os layouts de teclado que você criou com o Candela (o Windows pede permissão)…",
    ];
    /// With the rights already there.
    REMOVING_LAYOUTS_ALL = [
        "Removing the keyboard layouts made with Candela…",
        "Die mit Candela erstellten Tastaturlayouts werden entfernt…",
        "Suppression des dispositions de clavier créées avec Candela…",
        "Quitando las distribuciones de teclado creadas con Candela…",
        "Removendo os layouts de teclado criados com o Candela…",
    ];
    REMOVING_ALL = [
        "Removing Candela for all users (Windows asks for permission)…",
        "Candela wird für alle Benutzer entfernt (Windows fragt um Erlaubnis)…",
        "Suppression de Candela pour tous les utilisateurs (Windows demande l’autorisation)…",
        "Quitando Candela para todos los usuarios (Windows pide permiso)…",
        "Removendo o Candela para todos os usuários (o Windows pede permissão)…",
    ];
    DELETING_FILES = [
        "Deleting Candela's files…",
        "Candelas Dateien werden gelöscht…",
        "Suppression des fichiers de Candela…",
        "Eliminando los archivos de Candela…",
        "Excluindo os arquivos do Candela…",
    ];
    DELETING_SETTINGS = [
        "Deleting your settings…",
        "Deine Einstellungen werden gelöscht…",
        "Suppression de vos paramètres…",
        "Eliminando tu configuración…",
        "Excluindo suas configurações…",
    ];
}
