//! What the alerts say, in the website's five languages: Windows' notifications, the
//! message over a game, the history and the website all show these texts as they are.
//! English is also what the log gets, whatever the language ([`Lang::En`]).
//!
//! A message is a whole sentence with `{placeholders}`: other languages have another
//! order. It starts small where the language allows, as it stands after the alert's
//! name ("Drive too hot: …"). Names of devices, sensors and programs stay as they are.

use super::{AlertRule, Condition, WIREVIEW_FAULT};
use crate::language::{Lang, Text};

macro_rules! messages {
    ($($(#[$doc:meta])* $name:ident = $texts:expr;)*) => {
        $($(#[$doc])* pub const $name: Text = $texts;)*
        /// Every message above, for the tests.
        #[cfg(test)]
        pub const ALL: &[(&str, Text)] = &[$((stringify!($name), $name)),*];
    };
}

messages! {
    /* ─── The names of the alerts Candela offers ─── */
    STOPPED = [
        "A fan or pump stopped",
        "Lüfter oder Pumpe steht",
        "Ventilateur ou pompe à l’arrêt",
        "Ventilador o bomba sin girar",
        "Ventoinha ou bomba parada",
    ];
    CRITICAL = [
        "Critical temperature",
        "Kritische Temperatur",
        "Température critique",
        "Temperatura crítica",
        "Temperatura crítica",
    ];
    WIREVIEW = ["WireView fault", "WireView-Fehler", "Défaut du WireView", "Fallo del WireView", "Falha do WireView"];
    DANGER = [
        "A device warns of danger",
        "Ein Gerät warnt vor Gefahr",
        "Un appareil signale un danger",
        "Un dispositivo avisa de un peligro",
        "Um dispositivo avisa de perigo",
    ];
    CONTROL_LOST = [
        "Fan control lost",
        "Lüftersteuerung verloren",
        "Contrôle des ventilateurs perdu",
        "Control de ventiladores perdido",
        "Controle das ventoinhas perdido",
    ];
    PIN_CURRENT = [
        "Power pin current high",
        "Strom an einem Pin zu hoch",
        "Courant élevé sur une broche",
        "Corriente alta en un pin",
        "Corrente alta em um pino",
    ];
    PIN_IDLE = [
        "Power pin without current",
        "Pin ohne Strom",
        "Broche sans courant",
        "Pin sin corriente",
        "Pino sem corrente",
    ];
    DRIVE_TEMP = [
        "Drive too hot",
        "Laufwerk zu heiß",
        "Disque trop chaud",
        "Unidad demasiado caliente",
        "Unidade quente demais",
    ];
    DRIVE_HEALTH = [
        "Drive health warning",
        "Laufwerk meldet Probleme",
        "Alerte d’état d’un disque",
        "Aviso de estado de una unidad",
        "Aviso de integridade de uma unidade",
    ];
    VOLUME_NEARLY_FULL = [
        "Volume nearly full",
        "Volume fast voll",
        "Volume presque plein",
        "Volumen casi lleno",
        "Volume quase cheio",
    ];
    LOW_BATTERY = ["Low battery", "Akku schwach", "Batterie faible", "Batería baja", "Bateria fraca"];

    /* ─── It came on ─── */
    ABOVE = [
        "{name} at {value}, above {limit}",
        "{name}: {value}, über {limit}",
        "{name} : {value}, au-dessus de {limit}",
        "{name}: {value}, por encima de {limit}",
        "{name}: {value}, acima de {limit}",
    ];
    ABOVE_FOR = [
        "{name} at {value}, above {limit} for {time}",
        "{name}: {value}, seit {time} über {limit}",
        "{name} : {value}, au-dessus de {limit} depuis {time}",
        "{name}: {value}, por encima de {limit} desde hace {time}",
        "{name}: {value}, acima de {limit} há {time}",
    ];
    BELOW = [
        "{name} at {value}, below {limit}",
        "{name}: {value}, unter {limit}",
        "{name} : {value}, en dessous de {limit}",
        "{name}: {value}, por debajo de {limit}",
        "{name}: {value}, abaixo de {limit}",
    ];
    BELOW_FOR = [
        "{name} at {value}, below {limit} for {time}",
        "{name}: {value}, seit {time} unter {limit}",
        "{name} : {value}, en dessous de {limit} depuis {time}",
        "{name}: {value}, por debajo de {limit} desde hace {time}",
        "{name}: {value}, abaixo de {limit} há {time}",
    ];
    NO_VALUE = [
        "no value from {name}",
        "kein Wert: {name}",
        "aucune valeur : {name}",
        "sin valor: {name}",
        "sem valor: {name}",
    ];
    NO_VALUE_FOR = [
        "no value from {name} for {time}",
        "seit {time} kein Wert: {name}",
        "aucune valeur depuis {time} : {name}",
        "sin valor desde hace {time}: {name}",
        "sem valor há {time}: {name}",
    ];
    STANDS = [
        "{fans} stopped",
        "steht still: {fans}",
        "à l’arrêt : {fans}",
        "sin girar: {fans}",
        "sem girar: {fans}",
    ];
    SLOWER = [
        "slower than measured at the same duty: {fans}",
        "langsamer als bei gleicher Leistung gemessen: {fans}",
        "plus lent que mesuré à la même puissance : {fans}",
        "más lento que lo medido a la misma potencia: {fans}",
        "mais lento que o medido na mesma potência: {fans}",
    ];
    NO_CONTROL = [
        "can't control {fans}",
        "keine Kontrolle über {fans}",
        "impossible de contrôler {fans}",
        "no se puede controlar {fans}",
        "não é possível controlar {fans}",
    ];
    /// One device in [`NO_CONTROL`]: "Front, Rear (SL-INF Hub): device disconnected".
    FANS_OF = [
        "{fans} ({device}): {why}",
        "{fans} ({device}): {why}",
        "{fans} ({device}) : {why}",
        "{fans} ({device}): {why}",
        "{fans} ({device}): {why}",
    ];
    TOO_HOT = [
        "too hot ({parts}): every fan and pump Candela controls runs at full speed",
        "zu heiß ({parts}): Alle Lüfter und Pumpen, die Candela steuert, laufen mit voller Drehzahl",
        "trop chaud ({parts}) : tous les ventilateurs et pompes que Candela contrôle tournent à pleine vitesse",
        "demasiado caliente ({parts}): todos los ventiladores y bombas que controla Candela funcionan a toda velocidad",
        "quente demais ({parts}): todas as ventoinhas e bombas que o Candela controla giram na velocidade máxima",
    ];
    TOO_HOT_ONLY = [
        "too hot ({parts})",
        "zu heiß ({parts})",
        "trop chaud ({parts})",
        "demasiado caliente ({parts})",
        "quente demais ({parts})",
    ];
    COOLANT = ["Coolant", "Kühlmittel", "Liquide de refroidissement", "Líquido refrigerante", "Líquido de arrefecimento"];
    ON = ["on", "aktiv", "active", "activa", "ativo"];
    /// What an alert saw, then what to do now (one of the `DO_` below).
    ADVISED = ["{text}. {advice}", "{text}. {advice}", "{text}. {advice}", "{text}. {advice}", "{text}. {advice}"];
    WITH_PROFILE = [
        "{text}; profile “{profile}” while it lasts",
        "{text}; solange gilt Profil „{profile}“",
        "{text} ; profil « {profile} » tant que ça dure",
        "{text}; perfil “{profile}” mientras dure",
        "{text}; perfil “{profile}” enquanto durar",
    ];

    /* ─── What to do now, after what an alert saw ─── */
    /// A power pin's current, or the WireView's fault.
    DO_PLUG = [
        "Close the game, shut the PC down and check that the power plug sits fully home.",
        "Beende das Spiel, fahre den PC herunter und prüfe, ob der Stromstecker ganz eingesteckt ist.",
        "Fermez le jeu, éteignez le PC et vérifiez que le connecteur d’alimentation est enfoncé à fond.",
        "Cierra el juego, apaga el PC y comprueba que el conector de alimentación está encajado hasta el fondo.",
        "Feche o jogo, desligue o PC e verifique se o conector de energia está totalmente encaixado.",
    ];
    DO_STOPPED = [
        "Check its plug and that nothing blocks it. If it is the pump, shut the PC down.",
        "Prüfe den Stecker und ob etwas im Weg ist. Ist es die Pumpe, fahre den PC herunter.",
        "Vérifiez son connecteur et que rien ne le bloque. Si c’est la pompe, éteignez le PC.",
        "Comprueba su conector y que nada lo bloquee. Si es la bomba, apaga el PC.",
        "Verifique o conector e se algo o está bloqueando. Se for a bomba, desligue o PC.",
    ];
    DO_COOL = [
        "Close what loads the PC. If it stays hot, shut it down.",
        "Beende, was den PC auslastet. Bleibt er heiß, fahre ihn herunter.",
        "Fermez ce qui charge le PC. S’il reste chaud, éteignez-le.",
        "Cierra lo que esté cargando el PC. Si sigue caliente, apágalo.",
        "Feche o que estiver exigindo do PC. Se ele continuar quente, desligue-o.",
    ];
    /// The processor alone: it may be its normal limit under full load.
    DO_CPU = [
        "Some processors run this hot at full load. Otherwise, check the cooler and the pump.",
        "Manche Prozessoren werden unter Volllast so heiß. Sonst prüfe Kühler und Pumpe.",
        "Certains processeurs atteignent cette température à pleine charge. Sinon, vérifiez le refroidisseur et la pompe.",
        "Algunos procesadores llegan a esta temperatura a plena carga. Si no es el caso, revisa el disipador y la bomba.",
        "Alguns processadores chegam a essa temperatura em carga máxima. Se não for o caso, verifique o cooler e a bomba.",
    ];
    DO_BACK_UP = [
        "Back up its files now.",
        "Sichere jetzt die Daten darauf.",
        "Sauvegardez ses fichiers dès maintenant.",
        "Haz ahora una copia de seguridad de sus archivos.",
        "Faça backup dos arquivos dela agora.",
    ];
    DO_RECONNECT = [
        "Press “Reconnect” on the device’s page.",
        "Klicke auf der Seite des Geräts auf „Neu verbinden“.",
        "Cliquez sur « Reconnecter » sur la page de l’appareil.",
        "Pulsa “Reconectar” en la página del dispositivo.",
        "Clique em “Reconectar” na página do dispositivo.",
    ];

    /* ─── The WireView and the graphics card's power connector ─── */
    AT_CONNECTOR = [
        "{faults} at the graphics card's power connector",
        "{faults} am Stromstecker der Grafikkarte",
        "{faults} au connecteur d’alimentation de la carte graphique",
        "{faults} en el conector de alimentación de la tarjeta gráfica",
        "{faults} no conector de energia da placa de vídeo",
    ];
    A_FAULT = ["a fault", "Fehler", "défaut", "fallo", "falha"];
    PIN_OF = [
        "{pins} of the graphics card's power connector",
        "{pins} am Stromstecker der Grafikkarte",
        "{pins} du connecteur d’alimentation de la carte graphique",
        "{pins} del conector de alimentación de la tarjeta gráfica",
        "{pins} do conector de energia da placa de vídeo",
    ];
    A_PIN = ["a pin", "ein Pin", "une broche", "un pin", "um pino"];
    ONE_PIN = ["pin {pin}", "Pin {pin}", "broche {pin}", "pin {pin}", "pino {pin}"];
    PINS = [
        "pins {pins} and {last}",
        "Pins {pins} und {last}",
        "broches {pins} et {last}",
        "pines {pins} y {last}",
        "pinos {pins} e {last}",
    ];
    NO_CURRENT = [
        "no current through {pins} while the others carry {value} each",
        "ohne Strom: {pins}; die anderen führen je {value}",
        "sans courant : {pins} ; les autres portent {value} chacune",
        "sin corriente: {pins}; los demás llevan {value} cada uno",
        "sem corrente: {pins}; os outros levam {value} cada",
    ];
    NO_CURRENT_MUCH = [
        "no current through {pins} while the others carry much",
        "ohne Strom: {pins}; die anderen führen viel",
        "sans courant : {pins} ; les autres en portent beaucoup",
        "sin corriente: {pins}; los demás llevan mucha",
        "sem corrente: {pins}; os outros levam muita",
    ];

    /* ─── The drives ─── */
    OWN_LIMIT = [
        "its limit of {limit}",
        "seinem Limit von {limit}",
        "sa limite de {limit}",
        "su límite de {limit}",
        "seu limite de {limit}",
    ];
    PART_OF_LIMIT = [
        "{percent} of its limit of {limit}",
        "{percent} seines Limits von {limit}",
        "{percent} de sa limite de {limit}",
        "{percent} de su límite de {limit}",
        "{percent} de seu limite de {limit}",
    ];
    DRIVE_HOT = [
        "a drive is too hot",
        "ein Laufwerk ist zu heiß",
        "un disque est trop chaud",
        "una unidad está demasiado caliente",
        "uma unidade está quente demais",
    ];
    DRIVE_HOT_FOR = [
        "a drive is too hot for {time}",
        "ein Laufwerk ist seit {time} zu heiß",
        "un disque est trop chaud depuis {time}",
        "una unidad está demasiado caliente desde hace {time}",
        "uma unidade está quente demais há {time}",
    ];
    BAD_HEALTH = [
        "a drive reports bad health",
        "ein Laufwerk meldet Probleme",
        "un disque signale un mauvais état",
        "una unidad informa de mal estado",
        "uma unidade informa mau estado",
    ];
    VOLUME_FULL_FREE = [
        "{volume} is {value} full, {free} free",
        "{volume} ist zu {value} voll, {free} frei",
        "{volume} est plein à {value}, {free} libres",
        "{volume} está lleno al {value}, {free} libres",
        "{volume} está {value} cheio, {free} livres",
    ];
    VOLUME_FULL = [
        "{volume} is {value} full",
        "{volume} ist zu {value} voll",
        "{volume} est plein à {value}",
        "{volume} está lleno al {value}",
        "{volume} está {value} cheio",
    ];
    A_VOLUME = ["a volume", "ein Volume", "un volume", "un volumen", "um volume"];

    /* ─── The batteries of wireless devices ─── */
    BATTERY_AT = ["{name} at {value}", "{name}: {value}", "{name} : {value}", "{name}: {value}", "{name}: {value}"];
    A_BATTERY = ["a battery", "ein Akku", "une batterie", "una batería", "uma bateria"];

    /* ─── What an alert's reading is now, in the list of alerts ─── */
    NAMED_VALUE = ["{name}, {value}", "{name}, {value}", "{name}, {value}", "{name}, {value}", "{name}, {value}"];
    VALUE_OF_LIMIT = [
        "{name}, {value} of {limit}",
        "{name}, {value} von {limit}",
        "{name}, {value} sur {limit}",
        "{name}, {value} de {limit}",
        "{name}, {value} de {limit}",
    ];
    ALL_DRIVES_FINE = ["All drives fine", "Alle Laufwerke in Ordnung", "Tous les disques vont bien", "Todas las unidades bien", "Todas as unidades bem"];
    ALL_PINS_CARRY = [
        "All {n} pins carry current",
        "Alle {n} Pins führen Strom",
        "Les {n} broches conduisent du courant",
        "Los {n} pines llevan corriente",
        "Os {n} pinos conduzem corrente",
    ];

    /* ─── It ended ─── */
    /// An event in the history; `text` is one of those below.
    ENDED = [
        "{name} ended: {text}",
        "{name} (beendet): {text}",
        "{name} (terminée) : {text}",
        "{name} (terminada): {text}",
        "{name} (encerrado): {text}",
    ];
    CHANGED = [
        "its rule was changed or turned off",
        "Regel geändert oder ausgeschaltet",
        "règle modifiée ou désactivée",
        "regla cambiada o desactivada",
        "regra alterada ou desativada",
    ];
    BACK_AT = [
        "{name} back at {value}",
        "{name} wieder bei {value}",
        "{name} : de retour à {value}",
        "{name}: de nuevo en {value}",
        "{name}: de volta a {value}",
    ];
    BACK = [
        "{name} back",
        "{name} wieder normal",
        "{name} : de retour à la normale",
        "{name}: de nuevo normal",
        "{name}: de volta ao normal",
    ];
    VALUE_AGAIN = [
        "{name} has a value again",
        "{name} hat wieder einen Wert",
        "{name} a de nouveau une valeur",
        "{name} vuelve a tener un valor",
        "{name} tem um valor novamente",
    ];
    NOT_WATCHED = [
        "{name} isn't watched while its device is handed back",
        "{name} wird nicht überwacht, solange das Gerät zurückgegeben ist",
        "{name} : pas de surveillance tant que l’appareil est rendu",
        "{name}: sin vigilancia mientras el dispositivo esté devuelto",
        "{name}: sem monitoramento enquanto o dispositivo estiver devolvido",
    ];
    NO_DANGER = [
        "no device warns of danger any more",
        "kein Gerät warnt mehr vor Gefahr",
        "plus aucun appareil ne signale de danger",
        "ningún dispositivo avisa ya de peligro",
        "nenhum dispositivo avisa mais de perigo",
    ];
    TURNS_AGAIN = ["running again", "dreht sich wieder", "tourne de nouveau", "vuelve a girar", "girando novamente"];
    AS_MEASURED = [
        "as fast as measured again",
        "wieder so schnell wie gemessen",
        "de nouveau aussi rapide que mesuré",
        "de nuevo tan rápido como lo medido",
        "novamente tão rápido quanto o medido",
    ];
    IN_CONTROL = [
        "every fan and pump Candela controls follows its settings again",
        "alle Lüfter und Pumpen, die Candela steuert, folgen wieder ihren Einstellungen",
        "tous les ventilateurs et pompes que Candela contrôle suivent de nouveau leurs réglages",
        "todos los ventiladores y bombas que controla Candela vuelven a seguir sus ajustes",
        "todas as ventoinhas e bombas que o Candela controla voltaram a seguir suas configurações",
    ];
    COOLED = [
        "cooled down: the fans follow their settings again",
        "abgekühlt: Die Lüfter folgen wieder ihren Einstellungen",
        "refroidi : les ventilateurs suivent de nouveau leurs réglages",
        "enfriado: los ventiladores vuelven a seguir sus ajustes",
        "resfriado: as ventoinhas voltaram a seguir suas configurações",
    ];
    COOLED_ONLY = ["cooled down", "abgekühlt", "refroidi", "enfriado", "resfriado"];
    NO_FAULT = [
        "it reports no fault any more",
        "meldet keinen Fehler mehr",
        "ne signale plus de défaut",
        "ya no informa de ningún fallo",
        "não informa mais nenhuma falha",
    ];
    PIN_BACK = [
        "the busiest pin is back at {value}",
        "der Pin mit dem meisten Strom ist wieder bei {value}",
        "la broche la plus chargée est revenue à {value}",
        "el pin con más corriente vuelve a {value}",
        "o pino com mais corrente voltou a {value}",
    ];
    PINS_EVEN = [
        "no pin stands out any more",
        "kein Pin weicht mehr ab",
        "plus aucune broche ne se distingue",
        "ya no destaca ningún pin",
        "nenhum pino se destaca mais",
    ];
    DRIVES_COOL = [
        "every drive is below its limit again",
        "alle Laufwerke sind wieder unter ihrem Limit",
        "tous les disques sont repassés sous leur limite",
        "todas las unidades están de nuevo por debajo de su límite",
        "todas as unidades voltaram a ficar abaixo do limite",
    ];
    DRIVES_WELL = [
        "no drive reports a warning any more",
        "kein Laufwerk meldet mehr eine Warnung",
        "plus aucun disque ne signale d’avertissement",
        "ninguna unidad informa ya de una advertencia",
        "nenhuma unidade informa mais um aviso",
    ];
    FULLEST = [
        "the fullest volume is at {value}",
        "das vollste Volume ist bei {value}",
        "le volume le plus rempli est à {value}",
        "el volumen más lleno está al {value}",
        "o volume mais cheio está em {value}",
    ];
    BATTERIES_WELL = [
        "no battery in use is low any more",
        "kein Akku in Gebrauch ist mehr schwach",
        "plus aucune batterie utilisée n’est faible",
        "ya no hay ninguna batería en uso baja",
        "nenhuma bateria em uso está fraca agora",
    ];

    /* ─── The countdown, in the log of the Alerts page ─── */
    SHUTDOWN_IN = [
        "Shuts the PC down in {time} unless cancelled",
        "Der PC fährt in {time} herunter, wenn du nicht abbrichst",
        "Le PC s’éteint dans {time}, sauf annulation",
        "El PC se apaga en {time} si no se cancela",
        "O PC desliga em {time} se não for cancelado",
    ];
    SLEEP_IN = [
        "Puts the PC to sleep in {time} unless cancelled",
        "Der PC wechselt in {time} in den Energiesparmodus, wenn du nicht abbrichst",
        "Le PC se met en veille dans {time}, sauf annulation",
        "El PC se suspende en {time} si no se cancela",
        "O PC entra em suspensão em {time} se não for cancelado",
    ];
    SHUTDOWN_NOW = [
        "Shuts the PC down now",
        "Der PC fährt jetzt herunter",
        "Le PC s’éteint maintenant",
        "El PC se apaga ahora",
        "O PC desliga agora",
    ];
    SLEEP_NOW = [
        "Puts the PC to sleep now",
        "Der PC wechselt jetzt in den Energiesparmodus",
        "Le PC se met en veille maintenant",
        "El PC se suspende ahora",
        "O PC entra em suspensão agora",
    ];
    DEMO_ONLY = [
        "{text} (demo mode: only logged)",
        "{text} (Demo: nur protokolliert)",
        "{text} (démo : seulement noté)",
        "{text} (demostración: solo se anota)",
        "{text} (demonstração: apenas registrado)",
    ];
    WOKE = [
        "the PC woke up: the countdown stops and starts over if the alert is still on with fresh readings",
        "Der PC ist aufgewacht: Der Countdown stoppt und beginnt neu, wenn die Warnung mit frischen Messwerten noch anhält",
        "le PC s’est réveillé : le compte à rebours s’arrête et reprend du début si l’alerte dure encore avec de nouvelles mesures",
        "el PC se ha reactivado: la cuenta atrás se detiene y vuelve a empezar si la alerta sigue activa con lecturas nuevas",
        "o PC foi reativado: a contagem regressiva para e recomeça se o alerta continuar ativo com leituras novas",
    ];
    STAYS_ON = [
        "the alert ended or its rule changed before the countdown ran out: the PC stays on",
        "Die Warnung endete oder ihre Regel wurde geändert, bevor der Countdown ablief: Der PC bleibt an",
        "l’alerte s’est terminée ou sa règle a changé avant la fin du compte à rebours : le PC reste allumé",
        "la alerta terminó o su regla cambió antes de acabar la cuenta atrás: el PC sigue encendido",
        "o alerta terminou ou sua regra mudou antes do fim da contagem regressiva: o PC continua ligado",
    ];
    ONLY_CPU = [
        "only the CPU is still too hot, which alone never turns the PC off: the countdown stops",
        "Nur noch die CPU ist zu heiß, und sie allein schaltet den PC nie aus: Der Countdown stoppt",
        "seul le CPU est encore trop chaud, et lui seul n’éteint jamais le PC : le compte à rebours s’arrête",
        "solo la CPU sigue demasiado caliente, y ella sola nunca apaga el PC: la cuenta atrás se detiene",
        "só a CPU continua quente demais, e ela sozinha nunca desliga o PC: a contagem regressiva para",
    ];
    SHUTDOWN_CANCELLED = [
        "cancelled from {from}: the PC stays on while this alert lasts (no shutdown until it ends and starts again)",
        "abgebrochen ({from}): Der PC bleibt an, solange diese Warnung anhält (kein Herunterfahren, bis sie endet und neu beginnt)",
        "annulé ({from}) : le PC reste allumé tant que cette alerte dure (pas d’arrêt avant qu’elle se termine et recommence)",
        "cancelado ({from}): el PC sigue encendido mientras dure esta alerta (sin apagado hasta que termine y vuelva a empezar)",
        "cancelado ({from}): o PC continua ligado enquanto este alerta durar (sem desligamento até ele terminar e recomeçar)",
    ];
    SLEEP_CANCELLED = [
        "cancelled from {from}: the PC stays on while this alert lasts (no sleep until it ends and starts again)",
        "abgebrochen ({from}): Der PC bleibt an, solange diese Warnung anhält (kein Energiesparmodus, bis sie endet und neu beginnt)",
        "annulé ({from}) : le PC reste allumé tant que cette alerte dure (pas de mise en veille avant qu’elle se termine et recommence)",
        "cancelado ({from}): el PC sigue encendido mientras dure esta alerta (sin suspensión hasta que termine y vuelva a empezar)",
        "cancelado ({from}): o PC continua ligado enquanto este alerta durar (sem suspensão até ele terminar e recomeçar)",
    ];
    THIS_PC = ["this PC", "dieser PC", "ce PC", "este PC", "este PC"];
    ANOTHER_COMPUTER = ["another computer", "anderer Computer", "autre ordinateur", "otro equipo", "outro computador"];
    QUICK_CONTROL = ["quick control", "Schnellsteuerung", "contrôle rapide", "control rápido", "controle rápido"];
    /// A shutdown waits for a screen's memory (a forced end would cut it off).
    WAITS_FOR_SCREEN = [
        "Waits until a screen's memory is written (at most {time}): cut off, the screen could stop working. Then shuts the PC down if the alert is still on",
        "Wartet, bis der Speicher eines Displays geschrieben ist (höchstens {time}): Abgebrochen könnte das Display ausfallen. Dann fährt der PC herunter, wenn die Warnung noch anhält",
        "Attend la fin de l’écriture de la mémoire d’un écran ({time} au plus)\u{a0}: interrompue, l’écran pourrait ne plus marcher. Puis éteint le PC si l’alerte dure encore",
        "Espera a que se escriba la memoria de una pantalla (máximo {time}): si se corta, la pantalla podría dejar de funcionar. Luego apaga el PC si la alerta sigue activa",
        "Aguarda a gravação da memória de uma tela (no máximo {time}): interrompida, a tela pode parar de funcionar. Depois desliga o PC se o alerta continuar ativo",
    ];
    HELD_ENDED = [
        "the alert ended while the shutdown waited for the screen's memory: the PC stays on",
        "Die Warnung endete, während das Herunterfahren auf den Speicher des Displays wartete: Der PC bleibt an",
        "l’alerte s’est terminée pendant que l’arrêt attendait la mémoire de l’écran\u{a0}: le PC reste allumé",
        "la alerta terminó mientras el apagado esperaba a la memoria de la pantalla: el PC sigue encendido",
        "o alerta terminou enquanto o desligamento aguardava a memória da tela: o PC continua ligado",
    ];
    /// The PC still runs a while after the order to shut down.
    STILL_ON = [
        "The PC is still on {time} after the order to shut down, which was accepted",
        "Der PC ist {time} nach dem Befehl zum Herunterfahren noch an, obwohl er angenommen wurde",
        "Le PC est toujours allumé {time} après l’ordre d’arrêt, qui a pourtant été accepté",
        "El PC sigue encendido {time} después de la orden de apagado, que fue aceptada",
        "O PC continua ligado {time} depois da ordem de desligar, que foi aceita",
    ];
    STILL_ON_REFUSED = [
        "The PC is still on {time} after the order to shut down: {answer}",
        "Der PC ist {time} nach dem Befehl zum Herunterfahren noch an: {answer}",
        "Le PC est toujours allumé {time} après l’ordre d’arrêt\u{a0}: {answer}",
        "El PC sigue encendido {time} después de la orden de apagado: {answer}",
        "O PC continua ligado {time} depois da ordem de desligar: {answer}",
    ];

    /* ─── The message over a game (`osd/notifications.rs`) ─── */
    SHUTDOWN_HEAD = [
        "The PC shuts down in {time}",
        "Der PC fährt in {time} herunter",
        "Le PC s’éteint dans {time}",
        "El PC se apaga en {time}",
        "O PC desliga em {time}",
    ];
    SLEEP_HEAD = [
        "The PC goes to sleep in {time}",
        "Der PC wechselt in {time} in den Energiesparmodus",
        "Le PC se met en veille dans {time}",
        "El PC se suspende en {time}",
        "O PC entra em suspensão em {time}",
    ];
    SAVE_WORK = [
        "Save your work, or cancel it in Candela.",
        "Speichere deine Arbeit, oder brich es in Candela ab.",
        "Enregistrez votre travail, ou annulez dans Candela.",
        "Guarda tu trabajo, o cancélalo en Candela.",
        "Salve seu trabalho, ou cancele no Candela.",
    ];
    LASTED = ["it lasted {time}", "Dauer: {time}", "durée : {time}", "duró {time}", "durou {time}"];
    MORE = ["and {n} more", "und {n} weitere", "et {n} autres", "y {n} más", "e mais {n}"];
    /// The page's picture of a layer with nothing chosen.
    NOTHING_CHOSEN = [
        "Nothing chosen to show",
        "Nichts zum Anzeigen gewählt",
        "Rien à afficher choisi",
        "Nada elegido para mostrar",
        "Nada escolhido para mostrar",
    ];
    NAMED = ["{name}: {text}", "{name}: {text}", "{name} : {text}", "{name}: {text}", "{name}: {text}"];
    /// The fan in the layer's preview.
    SAMPLE_FAN = [
        "Pump (CPU cooler)",
        "Pumpe (CPU-Kühler)",
        "Pompe (refroidisseur du CPU)",
        "Bomba (refrigeración de la CPU)",
        "Bomba (cooler da CPU)",
    ];
    /// The friend's message in the layer's preview.
    SAMPLE_NOTE = [
        "Are you coming online tonight?",
        "Kommst du heute Abend online?",
        "Tu te connectes ce soir ?",
        "¿Te conectas esta noche?",
        "Você vai entrar hoje à noite?",
    ];
    /// One of Windows' notifications in letters the display's font hasn't.
    NEW_NOTE = [
        "New notification",
        "Neue Benachrichtigung",
        "Nouvelle notification",
        "Nueva notificación",
        "Nova notificação",
    ];
    /// Under a shutdown's head: open programs are closed without saving.
    SAVE_WORK_SHUTDOWN = [
        "Save your work: open programs close without saving. Or cancel it in Candela.",
        "Speichere deine Arbeit: Offene Programme schließen ohne Speichern. Oder brich es in Candela ab.",
        "Enregistrez votre travail\u{a0}: les programmes ouverts se ferment sans enregistrer. Ou annulez dans Candela.",
        "Guarda tu trabajo: los programas abiertos se cierran sin guardar. O cancélalo en Candela.",
        "Salve seu trabalho: os programas abertos fecham sem salvar. Ou cancele no Candela.",
    ];
}

/// Sentences other parts of Candela make for these messages, each after its English:
/// why a fan can't be controlled (`DeviceError`, `fans::ChannelStatus::fault`), the
/// WireView's faults and the drives' warnings. One that isn't here stays as it is.
const REASONS: &[(&str, [&str; 4])] = &[
    ("device disconnected", ["Gerät getrennt", "appareil déconnecté", "dispositivo desconectado", "dispositivo desconectado"]),
    ("timed out waiting for the device", [
        "das Gerät antwortet nicht",
        "l’appareil ne répond pas",
        "el dispositivo no responde",
        "o dispositivo não responde",
    ]),
    (crate::fans::NOT_FOUND, [
        "das Gerät wird nicht gefunden",
        "l’appareil est introuvable",
        "no se encuentra el dispositivo",
        "o dispositivo não foi encontrado",
    ]),
    (crate::fans::NOT_RUNNING, [
        "das Gerät läuft nicht",
        "l’appareil n’est pas actif",
        "el dispositivo no está en marcha",
        "o dispositivo não está em execução",
    ]),
    ("chip over-temperature", ["Chip zu heiß", "puce trop chaude", "chip demasiado caliente", "chip quente demais"]),
    ("thermistor over-temperature", [
        "Temperaturfühler zu heiß",
        "sonde de température trop chaude",
        "sonda de temperatura demasiado caliente",
        "sensor de temperatura quente demais",
    ]),
    ("over-current", ["Überstrom", "surintensité", "sobrecorriente", "sobrecorrente"]),
    ("wire over-current", ["Überstrom auf einer Ader", "surintensité sur un fil", "sobrecorriente en un cable", "sobrecorrente em um fio"]),
    ("over-power", ["Leistung zu hoch", "puissance trop élevée", "potencia demasiado alta", "potência alta demais"]),
    ("current imbalance", ["Strom ungleich verteilt", "courant mal réparti", "corriente mal repartida", "corrente mal distribuída"]),
    ("it expects to fail soon", ["fällt wohl bald aus", "panne probable sous peu", "prevé fallar pronto", "prevê falhar em breve"]),
    ("it reports errors and isn't reliable any more", [
        "meldet Fehler und ist nicht mehr zuverlässig",
        "signale des erreurs et n’est plus fiable",
        "informa de errores y ya no es fiable",
        "informa erros e não é mais confiável",
    ]),
    ("it can only be read any more", [
        "lässt sich nur noch lesen",
        "n’est plus accessible qu’en lecture",
        "ya solo se puede leer",
        "agora só pode ser lida",
    ]),
    ("its spare blocks are nearly used up", [
        "Reserveblöcke fast aufgebraucht",
        "blocs de réserve presque épuisés",
        "bloques de reserva casi agotados",
        "blocos de reserva quase esgotados",
    ]),
    ("its protection against power loss failed", [
        "Schutz bei Stromausfall defekt",
        "protection contre les coupures de courant défaillante",
        "protección contra cortes de corriente averiada",
        "proteção contra queda de energia com defeito",
    ]),
    ("its persistent memory isn't reliable any more", [
        "persistenter Speicher nicht mehr zuverlässig",
        "mémoire persistante devenue peu fiable",
        "memoria persistente ya no fiable",
        "memória persistente não é mais confiável",
    ]),
    ("it reports a warning", ["meldet eine Warnung", "signale un avertissement", "informa de una advertencia", "informa um aviso"]),
];

/// The PC's own readings (`candela_sensors::alias_catalog`, `lcd::reading_desc`), by
/// their signal; English has the catalogue's names.
const SIGNALS: &[(&str, [&str; 4])] = &[
    ("cpu.temp", ["CPU-Temperatur", "Température du CPU", "Temperatura de la CPU", "Temperatura da CPU"]),
    ("cpu.load", ["CPU-Auslastung", "Charge du CPU", "Carga de la CPU", "Carga da CPU"]),
    ("cpu.power", ["CPU-Leistung", "Puissance du CPU", "Potencia de la CPU", "Potência da CPU"]),
    ("cpu.clock", ["CPU-Takt", "Fréquence du CPU", "Frecuencia de la CPU", "Frequência da CPU"]),
    ("gpu.temp", ["GPU-Temperatur", "Température du GPU", "Temperatura de la GPU", "Temperatura da GPU"]),
    ("gpu.hotspot", ["GPU-Hotspot", "Point chaud du GPU", "Punto caliente de la GPU", "Ponto quente da GPU"]),
    ("gpu.vram_temp", [
        "VRAM-Temperatur",
        "Température de la mémoire GPU",
        "Temperatura de la memoria de la GPU",
        "Temperatura da memória da GPU",
    ]),
    ("gpu.load", ["GPU-Auslastung", "Charge du GPU", "Carga de la GPU", "Carga da GPU"]),
    ("gpu.power", ["GPU-Leistung", "Puissance du GPU", "Potencia de la GPU", "Potência da GPU"]),
    ("gpu.power_load", [
        "GPU-Leistung (vom Limit)",
        "Puissance du GPU (de sa limite)",
        "Potencia de la GPU (de su límite)",
        "Potência da GPU (do limite)",
    ]),
    ("gpu.clock", ["GPU-Takt", "Fréquence du GPU", "Frecuencia de la GPU", "Frequência da GPU"]),
    ("gpu.vram_load", ["VRAM belegt", "Mémoire GPU utilisée", "Memoria de la GPU en uso", "Memória da GPU em uso"]),
    ("gpu.fan", ["GPU-Lüfter", "Ventilateur du GPU", "Ventilador de la GPU", "Ventoinha da GPU"]),
    ("mem.load", ["Arbeitsspeicher belegt", "Mémoire utilisée", "Memoria en uso", "Memória em uso"]),
    ("wireview.power", ["WireView: Leistung", "WireView : puissance", "WireView: potencia", "WireView: potência"]),
    ("wireview.current", ["WireView: Strom gesamt", "WireView : courant total", "WireView: corriente total", "WireView: corrente total"]),
    ("wireview.current_max", [
        "WireView: höchster Strom an einem Pin",
        "WireView : courant le plus élevé d’une broche",
        "WireView: corriente más alta de un pin",
        "WireView: maior corrente de um pino",
    ]),
    ("wireview.imbalance", [
        "WireView: stärkster Pin über dem Mittel",
        "WireView : broche la plus chargée au-dessus de la moyenne",
        "WireView: pin más cargado sobre la media",
        "WireView: pino mais carregado acima da média",
    ]),
    ("wireview.voltage", ["WireView: Spannung", "WireView : tension", "WireView: voltaje", "WireView: tensão"]),
    ("wireview.temp", ["WireView: Temperatur", "WireView : température", "WireView: temperatura", "WireView: temperatura"]),
    ("wireview.fault", ["WireView: Fehler", "WireView : défaut", "WireView: fallo", "WireView: falha"]),
    ("gpu.pin_current_max", [
        "Höchster Strom an einem Pin der Grafikkarte",
        "Courant le plus élevé d’une broche de la carte graphique",
        "Corriente más alta de un pin de la tarjeta gráfica",
        "Maior corrente de um pino da placa de vídeo",
    ]),
    ("gpu.pins_idle", [
        "Pins der Grafikkarte ohne Strom",
        "Broches de la carte graphique sans courant",
        "Pines de la tarjeta gráfica sin corriente",
        "Pinos da placa de vídeo sem corrente",
    ]),
    ("gpu.connector_power", [
        "Leistung am Stecker der Grafikkarte",
        "Puissance au connecteur de la carte graphique",
        "Potencia en el conector de la tarjeta gráfica",
        "Potência no conector da placa de vídeo",
    ]),
    ("disk.temp", ["Heißestes Laufwerk", "Disque le plus chaud", "Unidad más caliente", "Unidade mais quente"]),
    ("disk.temp_load", [
        "Laufwerkstemperatur (vom Limit)",
        "Température des disques (de leur limite)",
        "Temperatura de las unidades (de su límite)",
        "Temperatura das unidades (do limite)",
    ]),
    ("disk.fault", ["Laufwerk mit Problemen", "Disque en mauvais état", "Unidad en mal estado", "Unidade em mau estado"]),
    ("disk.used", ["Vollstes Volume", "Volume le plus rempli", "Volumen más lleno", "Volume mais cheio"]),
    ("disk.read", ["Laufwerke: Lesen", "Disques : lecture", "Unidades: lectura", "Unidades: leitura"]),
    ("disk.write", ["Laufwerke: Schreiben", "Disques : écriture", "Unidades: escritura", "Unidades: gravação"]),
    ("net.down", ["Netzwerk: Download", "Réseau : réception", "Red: descarga", "Rede: download"]),
    ("net.up", ["Netzwerk: Upload", "Réseau : envoi", "Red: subida", "Rede: upload"]),
    ("battery.lowest", ["Schwächster Akku", "Batterie la plus faible", "Batería más baja", "Bateria mais fraca"]),
    ("aio.coolant_temp", ["Kühlmitteltemperatur", "Température du liquide", "Temperatura del líquido", "Temperatura do líquido"]),
    ("aio.pump_rpm", ["Pumpendrehzahl", "Vitesse de la pompe", "Velocidad de la bomba", "Velocidade da bomba"]),
    ("aio.fan_rpm", [
        "Radiatorlüfter",
        "Ventilateurs du radiateur",
        "Ventiladores del radiador",
        "Ventoinhas do radiador",
    ]),
];

/// The most characters a Windows notification's text holds
/// (`app/candela-app/src/notices.rs`).
pub const NOTIFICATION: usize = 255;

/// The row of `table` for `key`, in a language other than English.
fn of_table(lang: Lang, table: &[(&str, [&'static str; 4])], key: &str) -> Option<&'static str> {
    let column = (lang as usize).checked_sub(1)?;
    table.iter().find(|(k, _)| *k == key).map(|(_, texts)| texts[column])
}

/// A reason, a fault or a warning of [`REASONS`].
pub fn reason(lang: Lang, english: &str) -> String {
    of_table(lang, REASONS, english).unwrap_or(english).to_string()
}

/// A reading of the PC's own by its signal, unless the language is English.
pub fn signal(lang: Lang, name: &str) -> Option<&'static str> {
    of_table(lang, SIGNALS, name)
}

/// The names Candela gave the alerts it offers: what each watches, and its signal.
const NAMES: &[(Condition, &str, Text)] = &[
    (Condition::Stalled, "", STOPPED),
    (Condition::Critical, "", CRITICAL),
    (Condition::Above, WIREVIEW_FAULT, WIREVIEW),
    (Condition::NoControl, "", CONTROL_LOST),
    (Condition::Danger, "", DANGER),
    (Condition::Above, super::offered::PIN_MAX, PIN_CURRENT),
    (Condition::Above, super::offered::PINS_IDLE, PIN_IDLE),
    (Condition::Above, super::offered::DRIVE_HEAT, DRIVE_TEMP),
    (Condition::Above, super::offered::DRIVE_FAULT, DRIVE_HEALTH),
    (Condition::Above, super::offered::VOLUME_USED, VOLUME_NEARLY_FULL),
    (Condition::Below, crate::batteries::LOWEST, LOW_BATTERY),
];

/// An alert's name as it is said. One Candela offers is saved by its English name and
/// said in the language on the screen, as long as nobody gave it another.
pub fn name(lang: Lang, rule: &AlertRule) -> String {
    let offered = NAMES.iter().find(|(when, signal, text)| rule.when == *when && rule.signal == *signal && rule.name == text[0]);
    offered.map_or_else(|| rule.name.clone(), |(_, _, text)| lang.of_text(text).to_string())
}

/// "10 s".
pub fn seconds(lang: Lang, s: f64) -> String {
    lang.value(s.round(), "s")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::{default_rules, tests::hot_rule};
    use std::collections::BTreeSet;

    fn holders(text: &str) -> BTreeSet<&str> {
        text.split('{').skip(1).filter_map(|part| part.split_once('}')).map(|(name, _)| name).collect()
    }

    /// The most a balloon of Windows' takes (`app/candela-app/src/notices.rs`).
    const TITLE: usize = 63;
    const TEXT: usize = NOTIFICATION;

    #[test]
    fn every_message_has_its_placeholders_in_every_language() {
        for (name, texts) in ALL {
            for lang in Lang::ALL {
                let text = lang.of_text(texts);
                assert!(!text.trim().is_empty(), "{name}, {lang:?}");
                assert_eq!(holders(text), holders(texts[0]), "{name}, {lang:?}: {text}");
                assert_eq!(text.matches(['{', '}']).count(), holders(text).len() * 2, "{name}, {lang:?}: {text}");
                // French has a space before these, which keeps them on the line.
                let french = |c| text.contains(&format!("\u{a0}{c}")) || !text.contains(c);
                assert!(lang != Lang::Fr || [':', ';', '?'].into_iter().all(french), "{name}: {text}");
            }
        }
        assert!(ALL.len() > 60);
    }

    #[test]
    fn every_reason_and_every_reading_has_its_words() {
        let mut english = vec![crate::fans::NOT_RUNNING.to_string(), crate::fans::NOT_FOUND.to_string()];
        english.extend([candela_core::DeviceError::Disconnected, candela_core::DeviceError::Timeout].map(|e| e.to_string()));
        for bits in 0..32 {
            let bit = f64::from(1u32 << bits);
            let known = candela_sensors::wireview_faults(bit).into_iter().chain(candela_sensors::drive_warnings(bit));
            english.extend(known.map(str::to_string));
        }
        assert!(english.len() >= 16, "{english:?}");
        for text in &english {
            assert!(REASONS.iter().any(|(e, _)| e == text), "{text}");
        }
        assert!(REASONS.iter().all(|(e, _)| english.iter().any(|text| text == e)), "none too many");
        assert_eq!(reason(Lang::De, "I/O error: pipe"), "I/O error: pipe");
        assert_eq!(reason(Lang::En, "over-current"), "over-current");
        let mut signals: Vec<String> = candela_sensors::alias_catalog().into_iter().map(|d| d.name).collect();
        signals.extend(["aio.coolant_temp", "aio.pump_rpm", "aio.fan_rpm"].map(str::to_string));
        assert_eq!(SIGNALS.iter().map(|s| s.0).collect::<BTreeSet<_>>(), signals.iter().map(String::as_str).collect());
        assert!(SIGNALS.iter().all(|(s, _)| candela_sensors::alias_catalog().iter().any(|d| d.name == *s) || crate::lcd::reading_desc(s).is_some()));
    }

    #[test]
    fn an_offered_alert_is_said_by_its_name_until_it_gets_another() {
        let rules = default_rules();
        let said = |lang| rules.iter().map(|r| name(lang, r)).collect::<Vec<_>>();
        assert_eq!(said(Lang::De), ["Lüfter oder Pumpe steht", "Kritische Temperatur", "WireView-Fehler", "Lüftersteuerung verloren"]);
        assert_eq!(said(Lang::En), rules.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), "as it is saved");
        let renamed = AlertRule { name: "Pump!".into(), ..rules[0].clone() };
        assert_eq!(name(Lang::De, &renamed), "Pump!");
        // The user's own that happens to be called so watches something else.
        let own = AlertRule { name: "Drive too hot".into(), ..hot_rule(crate::alerts::PowerAction::None) };
        assert_eq!(name(Lang::Fr, &own), "Drive too hot");
        // And those that come with a reading.
        for (when, signal, text) in NAMES {
            for lang in Lang::ALL {
                let rule = AlertRule { when: *when, signal: signal.to_string(), name: text[0].into(), ..rules[0].clone() };
                let said = name(lang, &rule);
                assert_eq!(said, lang.of_text(text));
                assert!(said.chars().count() <= TITLE, "{said}");
            }
        }
        assert_eq!(crate::alerts::offered::names().into_iter().filter(|n| NAMES.iter().all(|(_, _, t)| t[0] != *n)).count(), 0);
    }

    /// The longest messages with long names still fit the notification.
    #[test]
    fn the_messages_fit_windows_notifications() {
        let fits = |text: &str| assert!(text.chars().count() <= TEXT, "{} characters: {text}", text.chars().count());
        for lang in Lang::ALL {
            let hot = [("CPU", 96.5), ("GPU", 91.5), (lang.of_text(&COOLANT), 61.5)];
            let parts = hot.map(|(p, t)| format!("{p} {}", lang.value(t, "°C"))).join(", ");
            let hot = lang.say(&TOO_HOT, &[("parts", &parts)]);
            fits(&lang.say(&WITH_PROFILE, &[("text", &hot), ("profile", "Full speed")]));
            let pins = lang.say(&PIN_OF, &[("pins", &lang.say(&PINS, &[("pins", "1, 2, 3"), ("last", "4")]))]);
            fits(&lang.say(&NO_CURRENT, &[("pins", &pins), ("value", &lang.value(12.5, "A"))]));
            let faults = REASONS.iter().filter(|(e, _)| e.contains("over") || e.contains("imbalance"));
            let faults: Vec<String> = faults.map(|(e, _)| reason(lang, e)).collect();
            assert_eq!(faults.len(), 6);
            fits(&lang.say(&AT_CONNECTOR, &[("faults", &faults.join(", "))]));
            let why = reason(lang, "device disconnected");
            let fans = lang.say(&FANS_OF, &[("fans", "Front 1, Front 2, Front 3, Rear"), ("device", "Lian Li UNI HUB SL-INF"), ("why", &why)]);
            fits(&lang.say(&NO_CONTROL, &[("fans", &format!("{fans}; {fans}"))]));
            let warnings = REASONS.iter().filter(|(e, _)| e.starts_with("it"));
            for (e, _) in warnings {
                fits(&lang.say(&NAMED, &[("name", "Samsung SSD 990 PRO with Heatsink 2TB"), ("text", &reason(lang, e))]));
            }
        }
    }
}
