//! The uninstaller's window and what it notes: what goes, what stays and why.

texts! {
    TITLE = [
        "Uninstall Candela",
        "Candela deinstallieren",
        "Désinstaller Candela",
        "Desinstalar Candela",
        "Desinstalar o Candela",
    ];
    QUESTION = [
        "Uninstall Candela?",
        "Candela deinstallieren?",
        "Désinstaller Candela\u{a0}?",
        "¿Desinstalar Candela?",
        "Desinstalar o Candela?",
    ];
    FOR_ME = [
        "This removes Candela from:\n{dir}\nand from the Start menu, and it no longer starts with Windows.\n\nYour settings stay, unless you tick the box below.",
        "Candela wird entfernt aus:\n{dir}\nund aus dem Startmenü, und es startet nicht mehr mit Windows.\n\nDeine Einstellungen bleiben, außer du setzt unten das Häkchen.",
        "Candela est supprimé de\u{a0}:\n{dir}\net du menu Démarrer, et il ne démarre plus avec Windows.\n\nVos paramètres restent, sauf si vous cochez la case ci-dessous.",
        "Candela se elimina de:\n{dir}\ny del menú Inicio, y ya no se inicia con Windows.\n\nTu configuración se conserva, a menos que marques la casilla de abajo.",
        "O Candela é removido de:\n{dir}\ne do menu Iniciar, e não inicia mais com o Windows.\n\nSuas configurações ficam, a menos que você marque a caixa abaixo.",
    ];
    FOR_ALL = [
        "This removes Candela for all users of this PC from:\n{dir}\nand from the Start menu, and it no longer starts with Windows for any account. Windows asks for permission once.\n\nYour settings stay, unless you tick the box below; other accounts keep theirs.",
        "Candela wird für alle Benutzer dieses PCs entfernt aus:\n{dir}\nund aus dem Startmenü, und es startet für kein Konto mehr mit Windows. Windows fragt einmal um Erlaubnis.\n\nDeine Einstellungen bleiben, außer du setzt unten das Häkchen; andere Konten behalten ihre.",
        "Candela est supprimé pour tous les utilisateurs de ce PC de\u{a0}:\n{dir}\net du menu Démarrer, et il ne démarre plus avec Windows pour aucun compte. Windows demande l’autorisation une fois.\n\nVos paramètres restent, sauf si vous cochez la case ci-dessous\u{a0}; les autres comptes gardent les leurs.",
        "Candela se elimina para todos los usuarios de este PC de:\n{dir}\ny del menú Inicio, y ya no se inicia con Windows en ninguna cuenta. Windows pide permiso una vez.\n\nTu configuración se conserva, a menos que marques la casilla de abajo; las demás cuentas conservan la suya.",
        "O Candela é removido para todos os usuários deste PC de:\n{dir}\ne do menu Iniciar, e não inicia mais com o Windows em nenhuma conta. O Windows pede permissão uma vez.\n\nSuas configurações ficam, a menos que você marque a caixa abaixo; as outras contas mantêm as delas.",
    ];
    /// Started with administrator rights: no box for the settings.
    FOR_ALL_HERE = [
        "This removes Candela for all users of this PC from:\n{dir}\nand from the Start menu, and it no longer starts with Windows for any account.\n\nEvery account keeps its settings.",
        "Candela wird für alle Benutzer dieses PCs entfernt aus:\n{dir}\nund aus dem Startmenü, und es startet für kein Konto mehr mit Windows.\n\nJedes Konto behält seine Einstellungen.",
        "Candela est supprimé pour tous les utilisateurs de ce PC de\u{a0}:\n{dir}\net du menu Démarrer, et il ne démarre plus avec Windows pour aucun compte.\n\nChaque compte garde ses paramètres.",
        "Candela se elimina para todos los usuarios de este PC de:\n{dir}\ny del menú Inicio, y ya no se inicia con Windows en ninguna cuenta.\n\nCada cuenta conserva su configuración.",
        "O Candela é removido para todos os usuários deste PC de:\n{dir}\ne do menu Iniciar, e não inicia mais com o Windows em nenhuma conta.\n\nCada conta mantém suas configurações.",
    ];
    /// Why the settings stay when the uninstaller runs with administrator rights.
    SETTINGS_STAY = [
        "Your settings stay: with administrator rights, the uninstaller leaves your account's files alone. To remove them as well, delete the candela folders in %APPDATA% and %LOCALAPPDATA%.",
        "Deine Einstellungen bleiben: Mit Administratorrechten rührt das Deinstallationsprogramm die Dateien deines Kontos nicht an. Um sie auch zu entfernen, lösche die Ordner candela in %APPDATA% und %LOCALAPPDATA%.",
        "Vos paramètres restent\u{a0}: avec les droits d’administrateur, le programme de désinstallation ne touche pas aux fichiers de votre compte. Pour les supprimer aussi, supprimez les dossiers candela dans %APPDATA% et %LOCALAPPDATA%.",
        "Tu configuración se conserva: con permisos de administrador, el desinstalador no toca los archivos de tu cuenta. Para eliminarla también, borra las carpetas candela de %APPDATA% y %LOCALAPPDATA%.",
        "Suas configurações ficam: com direitos de administrador, o desinstalador não mexe nos arquivos da sua conta. Para removê-las também, exclua as pastas candela em %APPDATA% e %LOCALAPPDATA%.",
    ];
    REMOVE_SETTINGS = [
        "Also remove my settings",
        "Auch meine Einstellungen entfernen",
        "Supprimer aussi mes paramètres",
        "Eliminar también mi configuración",
        "Remover também minhas configurações",
    ];
    UNINSTALL = ["Uninstall", "Deinstallieren", "Désinstaller", "Desinstalar", "Desinstalar"];
    UNINSTALLING = [
        "Uninstalling Candela…",
        "Candela wird deinstalliert…",
        "Désinstallation de Candela…",
        "Desinstalando Candela…",
        "Desinstalando o Candela…",
    ];

    // How it ended.
    GONE = [
        "Candela is uninstalled",
        "Candela ist deinstalliert",
        "Candela est désinstallé",
        "Candela está desinstalado",
        "O Candela está desinstalado",
    ];
    STILL_INSTALLED = [
        "Candela is still installed",
        "Candela ist noch installiert",
        "Candela est toujours installé",
        "Candela sigue instalado",
        "O Candela continua instalado",
    ];
    PARTLY_GONE = [
        "Candela is partly uninstalled",
        "Candela ist teilweise deinstalliert",
        "Candela est en partie désinstallé",
        "Candela está desinstalado en parte",
        "O Candela está parcialmente desinstalado",
    ];
    GONE_TEXT = [
        "Candela was removed from your PC.",
        "Candela wurde von deinem PC entfernt.",
        "Candela a été supprimé de votre PC.",
        "Candela se ha eliminado de tu PC.",
        "O Candela foi removido do seu PC.",
    ];
    STILL_INSTALLED_TEXT = [
        "Candela was stopped and no longer starts with Windows for you, but it stays installed for all users.",
        "Candela wurde beendet und startet für dich nicht mehr mit Windows, bleibt aber für alle Benutzer installiert.",
        "Candela a été arrêté et ne démarre plus avec Windows pour vous, mais il reste installé pour tous les utilisateurs.",
        "Candela se detuvo y ya no se inicia con Windows para ti, pero sigue instalado para todos los usuarios.",
        "O Candela foi parado e não inicia mais com o Windows para você, mas continua instalado para todos os usuários.",
    ];
    PARTLY_GONE_TEXT = [
        "Candela was stopped and no longer starts with Windows, but not all of its files could be deleted.",
        "Candela wurde beendet und startet nicht mehr mit Windows, aber nicht alle seine Dateien konnten gelöscht werden.",
        "Candela a été arrêté et ne démarre plus avec Windows, mais tous ses fichiers n’ont pas pu être supprimés.",
        "Candela se detuvo y ya no se inicia con Windows, pero no se pudieron eliminar todos sus archivos.",
        "O Candela foi parado e não inicia mais com o Windows, mas não foi possível excluir todos os arquivos dele.",
    ];
    SETTINGS_KEPT = [
        "Your settings stay, for when you install it again, and so do the backups, logs, history and device captures.",
        "Deine Einstellungen bleiben, falls du es wieder installierst, ebenso die Sicherungen, Logs, der Verlauf und die Geräte-Mitschnitte.",
        "Vos paramètres restent, au cas où vous le réinstalleriez, tout comme les sauvegardes, les journaux, l’historique et les captures d’appareils.",
        "Tu configuración se conserva, por si vuelves a instalarlo, igual que las copias de seguridad, los registros, el historial y las capturas de dispositivos.",
        "Suas configurações ficam, para quando você o instalar de novo, assim como os backups, os logs, o histórico e as capturas de dispositivos.",
    ];
    OTHER_ACCOUNTS = [
        "Other Windows accounts keep their settings, and what started Candela for them does nothing now that it is gone.",
        "Andere Windows-Konten behalten ihre Einstellungen, und was Candela für sie gestartet hat, tut nichts mehr, seit es weg ist.",
        "Les autres comptes Windows gardent leurs paramètres, et ce qui démarrait Candela pour eux ne fait plus rien maintenant qu’il n’est plus là.",
        "Las demás cuentas de Windows conservan su configuración, y lo que iniciaba Candela en ellas ya no hace nada.",
        "As outras contas do Windows mantêm suas configurações, e o que iniciava o Candela nelas não faz mais nada agora que ele se foi.",
    ];
    STAYS_SO_SETTINGS_STAY = [
        "Your settings stay too, since Candela stays installed.",
        "Auch deine Einstellungen bleiben, da Candela installiert bleibt.",
        "Vos paramètres restent aussi, puisque Candela reste installé.",
        "Tu configuración también se conserva, ya que Candela sigue instalado.",
        "Suas configurações também ficam, já que o Candela continua instalado.",
    ];

    // Its notes.
    SETTINGS_LEFT = [
        "Some settings could not be deleted: {files}",
        "Einige Einstellungen konnten nicht gelöscht werden: {files}",
        "Certains paramètres n’ont pas pu être supprimés\u{a0}: {files}",
        "No se pudo eliminar parte de la configuración: {files}",
        "Não foi possível excluir algumas configurações: {files}",
    ];
    OTHER_FILES = [
        "Files that aren't Candela's stay in {dir}: {files}",
        "Dateien, die nicht zu Candela gehören, bleiben in {dir}: {files}",
        "Des fichiers qui ne sont pas à Candela restent dans {dir}\u{a0}: {files}",
        "Los archivos que no son de Candela se quedan en {dir}: {files}",
        "Os arquivos que não são do Candela ficam em {dir}: {files}",
    ];
    IN_USE = [
        "These files are in use and stay in {dir}: {files}.\nRestart Windows, then uninstall Candela again from Installed apps.",
        "Diese Dateien werden gerade benutzt und bleiben in {dir}: {files}.\nStarte Windows neu und deinstalliere Candela dann noch einmal unter „Installierte Apps“.",
        "Ces fichiers sont utilisés et restent dans {dir}\u{a0}: {files}.\nRedémarrez Windows, puis désinstallez à nouveau Candela dans Applications installées.",
        "Estos archivos están en uso y se quedan en {dir}: {files}.\nReinicia Windows y vuelve a desinstalar Candela en Aplicaciones instaladas.",
        "Estes arquivos estão em uso e ficam em {dir}: {files}.\nReinicie o Windows e desinstale o Candela de novo em Aplicativos instalados.",
    ];
    IN_USE_LOG = [
        "Some files are in use and stay in {dir}.\nRestart Windows, then uninstall Candela again from Installed apps. The log says which: {log}",
        "Einige Dateien werden gerade benutzt und bleiben in {dir}.\nStarte Windows neu und deinstalliere Candela dann noch einmal unter „Installierte Apps“. Welche es sind, steht im Protokoll: {log}",
        "Certains fichiers sont utilisés et restent dans {dir}.\nRedémarrez Windows, puis désinstallez à nouveau Candela dans Applications installées. Le journal dit lesquels\u{a0}: {log}",
        "Algunos archivos están en uso y se quedan en {dir}.\nReinicia Windows y vuelve a desinstalar Candela en Aplicaciones instaladas. El registro dice cuáles: {log}",
        "Alguns arquivos estão em uso e ficam em {dir}.\nReinicie o Windows e desinstale o Candela de novo em Aplicativos instalados. O log diz quais: {log}",
    ];
    KEPT_RUNNING = [
        "A Candela program kept running, perhaps in another Windows account.",
        "Ein Programm von Candela lief weiter, vielleicht in einem anderen Windows-Konto.",
        "Un programme de Candela a continué de tourner, peut-être dans un autre compte Windows.",
        "Un programa de Candela siguió en marcha, quizá en otra cuenta de Windows.",
        "Um programa do Candela continuou rodando, talvez em outra conta do Windows.",
    ];
    ENTRY_STAYS = [
        "Candela's entry in Installed apps could not be deleted.",
        "Candelas Eintrag unter „Installierte Apps“ konnte nicht gelöscht werden.",
        "L’entrée de Candela dans Applications installées n’a pas pu être supprimée.",
        "No se pudo eliminar la entrada de Candela en Aplicaciones instaladas.",
        "Não foi possível excluir a entrada do Candela em Aplicativos instalados.",
    ];
    ENTRY_STAYS_WHY = [
        "Candela's entry in Installed apps could not be deleted: {why}",
        "Candelas Eintrag unter „Installierte Apps“ konnte nicht gelöscht werden: {why}",
        "L’entrée de Candela dans Applications installées n’a pas pu être supprimée\u{a0}: {why}",
        "No se pudo eliminar la entrada de Candela en Aplicaciones instaladas: {why}",
        "Não foi possível excluir a entrada do Candela em Aplicativos instalados: {why}",
    ];
    SHORTCUTS_STAY = [
        "Candela's Start-menu shortcuts for all users could not all be deleted.",
        "Candelas Verknüpfungen im Startmenü für alle Benutzer konnten nicht alle gelöscht werden.",
        "Les raccourcis de Candela dans le menu Démarrer pour tous les utilisateurs n’ont pas tous pu être supprimés.",
        "No se pudieron eliminar todos los accesos directos de Candela en el menú Inicio para todos los usuarios.",
        "Não foi possível excluir todos os atalhos do Candela no menu Iniciar para todos os usuários.",
    ];
    TASKS_STAY = [
        "Some of Candela's login tasks stay. Without the program they do nothing; Task Scheduler can delete them.",
        "Einige von Candelas Anmeldeaufgaben bleiben. Ohne das Programm tun sie nichts; in der Aufgabenplanung kannst du sie löschen.",
        "Certaines tâches de connexion de Candela restent. Sans le programme, elles ne font rien\u{a0}; vous pouvez les supprimer dans le Planificateur de tâches.",
        "Quedan algunas tareas de inicio de sesión de Candela. Sin el programa no hacen nada; puedes eliminarlas en el Programador de tareas.",
        "Algumas tarefas de logon do Candela ficam. Sem o programa, elas não fazem nada; você pode excluí-las no Agendador de Tarefas.",
    ];
    RUN_ENTRY_STAYS = [
        "The entry \"{name}\" that started Candela when you signed in stays: {why}",
        "Der Eintrag „{name}“, der Candela bei der Anmeldung gestartet hat, bleibt: {why}",
        "L’entrée «\u{a0}{name}\u{a0}», qui démarrait Candela à l’ouverture de session, reste\u{a0}: {why}",
        "La entrada «{name}», que iniciaba Candela al iniciar sesión, se queda: {why}",
        "A entrada “{name}”, que iniciava o Candela quando você entrava, fica: {why}",
    ];
    TASK_STAYS_NO_TOOL = [
        "The login task \"{name}\" stays: Windows' schtasks.exe wasn't found.",
        "Die Anmeldeaufgabe „{name}“ bleibt: schtasks.exe von Windows wurde nicht gefunden.",
        "La tâche de connexion «\u{a0}{name}\u{a0}» reste\u{a0}: schtasks.exe de Windows est introuvable.",
        "La tarea de inicio de sesión «{name}» se queda: no se encontró schtasks.exe de Windows.",
        "A tarefa de logon “{name}” fica: o schtasks.exe do Windows não foi encontrado.",
    ];
    TASK_STAYS_CODE = [
        "The login task \"{name}\" could not be removed (exit code {code}).",
        "Die Anmeldeaufgabe „{name}“ konnte nicht entfernt werden (Exitcode {code}).",
        "La tâche de connexion «\u{a0}{name}\u{a0}» n’a pas pu être supprimée (code de sortie {code}).",
        "No se pudo quitar la tarea de inicio de sesión «{name}» (código de salida {code}).",
        "Não foi possível remover a tarefa de logon “{name}” (código de saída {code}).",
    ];
    TASK_STAYS_DECLINED = [
        "The login task \"{name}\" stays, since Windows' permission prompt was declined. Without the program it does nothing; you can delete it in Task Scheduler.",
        "Die Anmeldeaufgabe „{name}“ bleibt, da die Windows-Abfrage abgelehnt wurde. Ohne das Programm tut sie nichts; du kannst sie in der Aufgabenplanung löschen.",
        "La tâche de connexion «\u{a0}{name}\u{a0}» reste, car la demande d’autorisation de Windows a été refusée. Sans le programme, elle ne fait rien\u{a0}; vous pouvez la supprimer dans le Planificateur de tâches.",
        "La tarea de inicio de sesión «{name}» se queda, porque se rechazó el aviso de permiso de Windows. Sin el programa no hace nada; puedes eliminarla en el Programador de tareas.",
        "A tarefa de logon “{name}” fica, porque o pedido de permissão do Windows foi recusado. Sem o programa, ela não faz nada; você pode excluí-la no Agendador de Tarefas.",
    ];
    TASK_STAYS_WHY = [
        "The login task \"{name}\" could not be removed: {why}",
        "Die Anmeldeaufgabe „{name}“ konnte nicht entfernt werden: {why}",
        "La tâche de connexion «\u{a0}{name}\u{a0}» n’a pas pu être supprimée\u{a0}: {why}",
        "No se pudo quitar la tarea de inicio de sesión «{name}»: {why}",
        "Não foi possível remover a tarefa de logon “{name}”: {why}",
    ];
    /// The files of the game libraries that stay.
    LIBRARIES_STAY = [
        "Candela's game libraries stay in Windows' system folders ({files}). A game may be using them, or Windows' permission prompt was declined; delete the files after a restart.",
        "Candelas Spielebibliotheken bleiben in den Systemordnern von Windows ({files}). Vielleicht benutzt sie gerade ein Spiel, oder die Windows-Abfrage wurde abgelehnt; lösche die Dateien nach einem Neustart.",
        "Les bibliothèques de jeu de Candela restent dans les dossiers système de Windows ({files}). Un jeu les utilise peut-être, ou la demande d’autorisation de Windows a été refusée\u{a0}; supprimez les fichiers après un redémarrage.",
        "Las bibliotecas de juegos de Candela se quedan en las carpetas del sistema de Windows ({files}). Puede que un juego las esté usando, o se rechazó el aviso de permiso de Windows; elimina los archivos después de reiniciar.",
        "As bibliotecas de jogos do Candela ficam nas pastas do sistema do Windows ({files}). Talvez um jogo as esteja usando, ou o pedido de permissão do Windows foi recusado; exclua os arquivos depois de reiniciar.",
    ];
    LIBRARY_NAMED = [
        "The registry still names Candela's library for Logitech games: Windows' permission prompt was declined, or it couldn't be changed. Without Candela, such games just get no lighting. To put it right, install Candela again and remove the library on the Games page, under Game lighting.",
        "Die Registrierung nennt noch Candelas Bibliothek für Logitech-Spiele: Die Windows-Abfrage wurde abgelehnt, oder der Eintrag ließ sich nicht ändern. Ohne Candela haben solche Spiele nur keine Beleuchtung. Um das zu beheben, installiere Candela wieder und entferne die Bibliothek auf der Seite Spiele unter Spielbeleuchtung.",
        "Le registre nomme encore la bibliothèque de Candela pour les jeux Logitech\u{a0}: la demande d’autorisation de Windows a été refusée, ou l’entrée n’a pas pu être modifiée. Sans Candela, ces jeux n’ont simplement pas d’éclairage. Pour y remédier, réinstallez Candela et retirez la bibliothèque sur la page Jeux, sous Éclairage des jeux.",
        "El registro de Windows aún nombra la biblioteca de Candela para juegos de Logitech: se rechazó el aviso de permiso de Windows o no se pudo cambiar. Sin Candela, esos juegos simplemente se quedan sin iluminación. Para arreglarlo, vuelve a instalar Candela y quita la biblioteca en la página Juegos, en Iluminación de juegos.",
        "O registro do Windows ainda aponta para a biblioteca do Candela para jogos da Logitech: o pedido de permissão do Windows foi recusado, ou não foi possível alterá-lo. Sem o Candela, esses jogos só ficam sem iluminação. Para corrigir, instale o Candela de novo e remova a biblioteca na página Jogos, em Iluminação de jogos.",
    ];
    PLUGIN_STAYS = [
        "Candela's audio plugin stays on your microphones or outputs: Windows' permission prompt was declined, or it couldn't be taken off. To take it off, install Candela again and choose \"Remove from this device\" on each device's page under Audio. An output's sound comes back without Candela when you turn its \"Audio enhancements\" off in Windows' sound settings.",
        "Candelas Audio-Plugin bleibt auf deinen Mikrofonen oder Ausgängen: Die Windows-Abfrage wurde abgelehnt, oder es ließ sich nicht entfernen. Um es zu entfernen, installiere Candela wieder und wähle unter Audio auf der Seite jedes Geräts „Von diesem Gerät entfernen“. Der Ton eines Ausgangs kommt auch ohne Candela zurück, wenn du seine „Audioverbesserungen“ in den Sound-Einstellungen von Windows ausschaltest.",
        "Le plugin audio de Candela reste sur vos microphones ou vos sorties\u{a0}: la demande d’autorisation de Windows a été refusée, ou il n’a pas pu être retiré. Pour le retirer, réinstallez Candela et choisissez «\u{a0}Retirer de cet appareil\u{a0}» sur la page de chaque appareil, sous Audio. Le son d’une sortie revient sans Candela si vous désactivez ses «\u{a0}Améliorations audio\u{a0}» dans les paramètres de son de Windows.",
        "El plugin de audio de Candela se queda en tus micrófonos o salidas: se rechazó el aviso de permiso de Windows o no se pudo quitar. Para quitarlo, vuelve a instalar Candela y elige «Quitar de este dispositivo» en la página de cada dispositivo, en Audio. El sonido de una salida vuelve sin Candela si desactivas sus «Mejoras de audio» en la configuración de sonido de Windows.",
        "O plugin de áudio do Candela fica nos seus microfones ou saídas: o pedido de permissão do Windows foi recusado, ou não foi possível removê-lo. Para removê-lo, instale o Candela de novo e escolha “Remover deste dispositivo” na página de cada dispositivo, em Áudio. O som de uma saída volta sem o Candela se você desligar os “Aprimoramentos de áudio” dela nas configurações de som do Windows.",
    ];
    LAYOUTS_STAY = [
        "The keyboard layouts you made with Candela stay in Windows: its permission prompt was declined, or they couldn't be taken away. They work without Candela. To take them away, install Candela again and remove them under Keybinds › Layouts.",
        "Die Tastaturlayouts, die du mit Candela erstellt hast, bleiben in Windows: Die Windows-Abfrage wurde abgelehnt, oder sie ließen sich nicht entfernen. Sie funktionieren ohne Candela. Um sie zu entfernen, installiere Candela wieder und entferne sie unter Tastenbelegung › Layouts.",
        "Les dispositions de clavier créées avec Candela restent dans Windows\u{a0}: sa demande d’autorisation a été refusée, ou elles n’ont pas pu être retirées. Elles fonctionnent sans Candela. Pour les retirer, réinstallez Candela et supprimez-les sous Touches et boutons › Dispositions.",
        "Las distribuciones de teclado que creaste con Candela se quedan en Windows: se rechazó su aviso de permiso o no se pudieron quitar. Funcionan sin Candela. Para quitarlas, vuelve a instalar Candela y quítalas en Teclas y botones › Distribuciones.",
        "Os layouts de teclado que você criou com o Candela ficam no Windows: o pedido de permissão foi recusado, ou não foi possível removê-los. Eles funcionam sem o Candela. Para removê-los, instale o Candela de novo e remova-os em Teclas e botões › Layouts.",
    ];
    VOLUMES_STAY = [
        "The volumes Candela's audio mixes gave some programs couldn't be put back. Set them in Windows' Volume mixer (Settings › System › Sound) when those programs run.",
        "Die Lautstärken, die Candelas Audio-Mixe einigen Programmen gegeben haben, ließen sich nicht zurücksetzen. Stelle sie im Lautstärkemixer von Windows ein (Einstellungen › System › Sound), wenn diese Programme laufen.",
        "Les volumes que les mixages audio de Candela ont donnés à certains programmes n’ont pas pu être rétablis. Réglez-les dans le Mélangeur de volume de Windows (Paramètres › Système › Son) quand ces programmes sont lancés.",
        "No se pudieron restablecer los volúmenes que las mezclas de audio de Candela dieron a algunos programas. Ajústalos en el Mezclador de volumen de Windows (Configuración › Sistema › Sonido) cuando esos programas estén abiertos.",
        "Não foi possível restaurar os volumes que as mixagens de áudio do Candela deram a alguns programas. Ajuste-os no Mixer de volume do Windows (Configurações › Sistema › Som) quando esses programas estiverem abertos.",
    ];
    VOLUMES_MAY_STAY = [
        "Programs that weren't running when Candela stopped may still have the volume its audio mixes gave them. Set it in Windows' Volume mixer (Settings › System › Sound) when they run.",
        "Programme, die nicht liefen, als Candela beendet wurde, haben vielleicht noch die Lautstärke, die Candelas Audio-Mixe ihnen gegeben haben. Stelle sie im Lautstärkemixer von Windows ein (Einstellungen › System › Sound), wenn sie laufen.",
        "Les programmes qui n’étaient pas lancés à l’arrêt de Candela ont peut-être encore le volume que ses mixages audio leur ont donné. Réglez-le dans le Mélangeur de volume de Windows (Paramètres › Système › Son) quand ils sont lancés.",
        "Los programas que no estaban abiertos cuando Candela se detuvo pueden conservar el volumen que les dieron sus mezclas de audio. Ajústalo en el Mezclador de volumen de Windows (Configuración › Sistema › Sonido) cuando estén abiertos.",
        "Programas que não estavam abertos quando o Candela parou ainda podem ter o volume que as mixagens de áudio dele deram a eles. Ajuste-o no Mixer de volume do Windows (Configurações › Sistema › Som) quando estiverem abertos.",
    ];
    STARTUPS_STAY = [
        "Some programs that Candela kept from starting with Windows couldn't be turned back on. Turn them on in Task Manager › Startup apps, or in Services.",
        "Einige Programme, die Candela am Start mit Windows gehindert hat, ließen sich nicht wieder einschalten. Schalte sie im Task-Manager unter „Autostart von Apps“ oder unter „Dienste“ ein.",
        "Certains programmes que Candela empêchait de démarrer avec Windows n’ont pas pu être réactivés. Activez-les dans le Gestionnaire des tâches › Applications de démarrage, ou dans Services.",
        "Algunos programas que Candela impedía iniciar con Windows no se pudieron volver a activar. Actívalos en el Administrador de tareas › Aplicaciones de arranque, o en Servicios.",
        "Alguns programas que o Candela impedia de iniciar com o Windows não puderam ser reativados. Ative-os no Gerenciador de Tarefas › Aplicativos de inicialização, ou em Serviços.",
    ];
    STARTUPS_STAY_OF = [
        "These stay off at the start of Windows: {entries}. Turn them on in Task Manager › Startup apps, or in Services.",
        "Diese starten weiterhin nicht mit Windows: {entries}. Schalte sie im Task-Manager unter „Autostart von Apps“ oder unter „Dienste“ ein.",
        "Ceux-ci ne démarrent toujours pas avec Windows\u{a0}: {entries}. Activez-les dans le Gestionnaire des tâches › Applications de démarrage, ou dans Services.",
        "Estos siguen sin iniciarse con Windows: {entries}. Actívalos en el Administrador de tareas › Aplicaciones de arranque, o en Servicios.",
        "Estes continuam sem iniciar com o Windows: {entries}. Ative-os no Gerenciador de Tarefas › Aplicativos de inicialização, ou em Serviços.",
    ];
    VOLUMES_STAY_OF = [
        "These programs keep the volume Candela's audio mixes gave them, as they weren't running to put it back: {programs}. Set it in Windows' Volume mixer (Settings › System › Sound) when they run.",
        "Diese Programme behalten die Lautstärke, die Candelas Audio-Mixe ihnen gegeben haben, da sie nicht liefen und sie so nicht zurückgesetzt werden konnte: {programs}. Stelle sie im Lautstärkemixer von Windows ein (Einstellungen › System › Sound), wenn sie laufen.",
        "Ces programmes gardent le volume que les mixages audio de Candela leur ont donné, car il fallait qu’ils soient lancés pour le rétablir\u{a0}: {programs}. Réglez-le dans le Mélangeur de volume de Windows (Paramètres › Système › Son) quand ils sont lancés.",
        "Estos programas conservan el volumen que les dieron las mezclas de audio de Candela, porque no estaban abiertos para restablecerlo: {programs}. Ajústalo en el Mezclador de volumen de Windows (Configuración › Sistema › Sonido) cuando estén abiertos.",
        "Estes programas mantêm o volume que as mixagens de áudio do Candela deram a eles, porque não estavam abertos para restaurá-lo: {programs}. Ajuste-o no Mixer de volume do Windows (Configurações › Sistema › Som) quando estiverem abertos.",
    ];

    // Why it can't.
    STAYS_INSTALLED = [
        "Candela stays installed for all users.",
        "Candela bleibt für alle Benutzer installiert.",
        "Candela reste installé pour tous les utilisateurs.",
        "Candela sigue instalado para todos los usuarios.",
        "O Candela continua instalado para todos os usuários.",
    ];
    DECLINED = [
        "Windows' permission prompt was declined, so Candela stays installed for all users.",
        "Die Windows-Abfrage wurde abgelehnt, daher bleibt Candela für alle Benutzer installiert.",
        "La demande d’autorisation de Windows a été refusée, Candela reste donc installé pour tous les utilisateurs.",
        "Se rechazó el aviso de permiso de Windows, así que Candela sigue instalado para todos los usuarios.",
        "O pedido de permissão do Windows foi recusado, então o Candela continua instalado para todos os usuários.",
    ];
    NO_RIGHTS = [
        "The uninstaller could not start with administrator rights ({why}), so Candela stays installed for all users.",
        "Das Deinstallationsprogramm konnte nicht mit Administratorrechten starten ({why}), daher bleibt Candela für alle Benutzer installiert.",
        "Le programme de désinstallation n’a pas pu démarrer avec les droits d’administrateur ({why}), Candela reste donc installé pour tous les utilisateurs.",
        "El desinstalador no pudo iniciarse con permisos de administrador ({why}), así que Candela sigue instalado para todos los usuarios.",
        "O desinstalador não conseguiu iniciar com direitos de administrador ({why}), então o Candela continua instalado para todos os usuários.",
    ];
    PART_STOPPED = [
        "The uninstaller's part for all users stopped unexpectedly (exit code {code}). Its log: {log}",
        "Der Teil des Deinstallationsprogramms für alle Benutzer wurde unerwartet beendet (Exitcode {code}). Sein Protokoll: {log}",
        "La partie de la désinstallation pour tous les utilisateurs s’est arrêtée de façon inattendue (code de sortie {code}). Son journal\u{a0}: {log}",
        "La parte de la desinstalación para todos los usuarios se detuvo de forma inesperada (código de salida {code}). Su registro: {log}",
        "A parte da desinstalação para todos os usuários parou de forma inesperada (código de saída {code}). O log dela: {log}",
    ];
    STILL_THERE = [
        "The uninstaller's part for all users ended, but Candela is still in {dir}.",
        "Der Teil des Deinstallationsprogramms für alle Benutzer ist fertig, aber Candela ist noch in {dir}.",
        "La partie de la désinstallation pour tous les utilisateurs est terminée, mais Candela est encore dans {dir}.",
        "La parte de la desinstalación para todos los usuarios terminó, pero Candela sigue en {dir}.",
        "A parte da desinstalação para todos os usuários terminou, mas o Candela ainda está em {dir}.",
    ];
    STOPPED = [
        "The uninstaller stopped because of an internal error.",
        "Das Deinstallationsprogramm wurde wegen eines internen Fehlers abgebrochen.",
        "La désinstallation s’est arrêtée à cause d’une erreur interne.",
        "El desinstalador se detuvo por un error interno.",
        "O desinstalador parou por causa de um erro interno.",
    ];
    NOT_IN = [
        "Candela is not installed in {dir}.",
        "Candela ist in {dir} nicht installiert.",
        "Candela n’est pas installé dans {dir}.",
        "Candela no está instalado en {dir}.",
        "O Candela não está instalado em {dir}.",
    ];
    NO_WINDOW = [
        "The uninstaller's window could not be shown: {why}",
        "Das Fenster des Deinstallationsprogramms konnte nicht gezeigt werden: {why}",
        "La fenêtre de désinstallation n’a pas pu être affichée\u{a0}: {why}",
        "No se pudo mostrar la ventana del desinstalador: {why}",
        "Não foi possível mostrar a janela do desinstalador: {why}",
    ];
    START_NORMALLY = [
        "Candela's uninstaller doesn't need to be started with administrator rights: it works in your own Windows account, and asks Windows for permission itself when it needs it. Please start it normally (double-click it), not with \"Run as administrator\".",
        "Candelas Deinstallationsprogramm muss nicht mit Administratorrechten gestartet werden: Es arbeitet in deinem eigenen Windows-Konto und bittet Windows selbst um Erlaubnis, wenn es sie braucht. Bitte starte es normal (mit einem Doppelklick), nicht mit „Als Administrator ausführen“.",
        "Le programme de désinstallation de Candela n’a pas besoin d’être lancé avec les droits d’administrateur\u{a0}: il travaille dans votre propre compte Windows et demande lui-même l’autorisation à Windows quand il en a besoin. Lancez-le normalement (par un double-clic), pas avec «\u{a0}Exécuter en tant qu’administrateur\u{a0}».",
        "No hace falta iniciar el desinstalador de Candela con permisos de administrador: trabaja en tu propia cuenta de Windows y pide permiso a Windows él mismo cuando lo necesita. Inícialo normalmente (con un doble clic), no con «Ejecutar como administrador».",
        "Não é preciso iniciar o desinstalador do Candela com direitos de administrador: ele trabalha na sua própria conta do Windows e pede ele mesmo permissão ao Windows quando precisa. Inicie-o normalmente (com um clique duplo), não com “Executar como administrador”.",
    ];
}
