//! The configuration file on disk, as the service uses it.
//!
//! - At start ([`load_for_service`]), a file that can't be read at all (or opened,
//!   for some seconds) is moved aside to `config.broken-<time>.json`, and the
//!   service starts from the last file that loaded cleanly (`config.json.bak`), else
//!   from defaults. That copy is from the last start, but for who may connect
//!   ([`ACCESS`]), which follows every change. A missing file with that copy beside
//!   it starts from the copy too: only a folder with neither is a first start.
//! - A file that can't be opened nor moved aside (another program holds it) is
//!   left as it is: the service runs from the last good copy, saves nothing while
//!   it does ([`ConfigStore::held`]), and starts again once the file can be read
//!   ([`watch_held`]).
//! - One writer ([`ConfigStore`]) saves the file: changes are written about 300 ms
//!   after the first of them, on a thread of its own, to a temporary file that is
//!   flushed to disk before it replaces the old one. A failed save is logged, shown
//!   in `/api/status` and sent to the website.
//! - Secrets older versions kept and this one no longer reads ([`REMOVED`]) leave the
//!   file at the next save (the service saves at start) and its last good copy at start.

use super::{Config, lenient};
use crate::language::{Lang, Text};
use crate::state::{Live, lock};
use anyhow::Context;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::broadcast;

/// How long after the first of a burst of changes the file is written.
const SAVE_DELAY: Duration = Duration::from_millis(300);
/// The longest [`ConfigStore::flush`] waits for the file to be written.
const FLUSH_WAIT: Duration = Duration::from_secs(5);
/// How long after a failed save it is tried again by itself (a virus scanner or a
/// backup holding the file lets go of it by then, mostly).
const RETRY_FAILED: Duration = Duration::from_secs(45);
/// Temporary files older than this were left by a crash and are removed at start.
const STALE: Duration = Duration::from_secs(600);

/// How the configuration came about when the service started, when not simply
/// from its file. For the website's banner.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recovered {
    /// `file`: it loaded, with parts set aside or reset; `backup`: it couldn't be
    /// read, and the last good copy was used; `defaults`: neither could be.
    pub from: &'static str,
    /// Where the file that couldn't be read was moved.
    pub moved_to: Option<String>,
    /// What happened, for people.
    pub problems: Vec<String>,
}

/// What [`load_for_service`] found besides the configuration.
#[derive(Debug, Default)]
pub struct Loaded {
    recovered: Option<Recovered>,
    /// The file as read, when it loaded cleanly: the next last good copy.
    clean: Option<Vec<u8>>,
    /// The file is there but held by another program, and the configuration is the
    /// last good copy's: nothing may be saved until it can be read.
    held: bool,
}

impl Loaded {
    /// See [`Loaded::held`].
    pub fn held(&self) -> bool {
        self.held
    }
}

/// Reads the configuration for the service. A file that isn't JSON at all is moved
/// aside, and the last copy that loaded cleanly (`config.json.bak`) is used, else
/// defaults; parts this version can't read are set aside (see `lenient.rs`). A file
/// that can't be opened is tried again for [`READ_WAIT`], then handled the same way.
/// A file that can't be opened nor moved aside runs from the last good copy, with
/// nothing saved ([`Loaded::held`]). Fails only when the file can't be moved aside
/// otherwise, so a file is never written over before it has been kept.
pub fn load_for_service(path: &Path) -> anyhow::Result<(Config, Loaded)> {
    load_waiting(path, READ_WAIT)
}

/// How long a file that is there but can't be opened (another program holds it at
/// sign-in: a backup, a sync or a virus scan) is tried again before it counts as broken.
/// On Windows such a program mostly keeps the file from being moved too: then the service
/// runs from the last good copy without saving, since the copy is older and nothing is to
/// replace the settings, and the tray says so.
/// (Shorter than the tray waits for the service: 30 s, at sign-in 45 s.)
const READ_WAIT: Duration = Duration::from_secs(25);
/// The pause between two tries.
const READ_PAUSE: Duration = Duration::from_millis(250);

/// [`load_for_service`], trying a file that can't be opened again for `wait`.
fn load_waiting(path: &Path, wait: Duration) -> anyhow::Result<(Config, Loaded)> {
    remove_stale_temporaries(path);
    let bytes = match read_trying(path, wait) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            drop_removed_from_backup(path);
            return Ok(missing(path));
        }
        Err(e) => {
            tracing::warn!("{} can't be opened ({e}), also after {} s", path.display(), wait.as_secs());
            let why = format!("it can't be opened: {e}");
            return recover(path, &why).or_else(|moving| held(path, &why, moving));
        }
    };
    // (Not while the file is held: nothing is written then.)
    drop_removed_from_backup(path);
    match lenient::parse(&bytes) {
        Ok(parsed) => {
            let mut problems = parsed.problems;
            if let Some(format) = parsed.newer {
                problems.push(keep_newer(path, format, &bytes));
            }
            for p in &problems {
                tracing::warn!("configuration: {p:?}");
            }
            let clean = problems.is_empty();
            let recovered = (!clean).then_some(Recovered {
                from: "file",
                moved_to: None,
                problems,
            });
            Ok((
                parsed.config,
                Loaded {
                    recovered,
                    // The next last good copy, without what this version dropped.
                    clean: clean.then(|| without_removed(&bytes).unwrap_or(bytes)),
                    held: false,
                },
            ))
        }
        Err(why) => recover(path, &why),
    }
}

/// The file's bytes; `None` when there is none. A file that can't be opened is tried
/// again every [`READ_PAUSE`] for `wait`.
fn read_trying(path: &Path, wait: Duration) -> std::io::Result<Option<Vec<u8>>> {
    let until = Instant::now() + wait;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if Instant::now() >= until => return Err(e),
            Err(_) => std::thread::sleep(READ_PAUSE.min(wait)),
        }
    }
}

/// No file at `path`: the last good copy beside it, when there is one that loads, said
/// in the "recovered" banner (a cleaning tool or a slip in Explorer took the file);
/// else defaults, a first start.
fn missing(path: &Path) -> (Config, Loaded) {
    let backup = backup_path(path);
    let Ok(bytes) = std::fs::read(&backup) else {
        return (Config::default(), Loaded::default());
    };
    let mut problems = vec![format!("{} was missing", path.display())];
    let config = match lenient::parse(&bytes) {
        Ok(parsed) => {
            problems.push(format!("the last good copy, {}, was used", backup.display()));
            problems.extend(parsed.problems);
            parsed.config
        }
        Err(e) => {
            // Not a first start either: the banner says so.
            problems.push(format!("the last good copy, {}, can't be read either ({e})", backup.display()));
            problems.push("Candela started with its default settings".into());
            let recovered = Recovered { from: "defaults", moved_to: None, problems };
            return (Config::default(), Loaded { recovered: Some(recovered), ..Loaded::default() });
        }
    };
    for p in &problems {
        tracing::warn!("configuration: {p:?}");
    }
    let recovered = Recovered { from: "backup", moved_to: None, problems };
    (config, Loaded { recovered: Some(recovered), ..Loaded::default() })
}

/// A file that can't be opened (`why`) nor moved aside (`moving`): another program
/// holds it. Nothing replaces it: the last good copy is used in memory, and nothing is
/// saved until the file can be read ([`watch_held`]). Without a copy that loads, the
/// start fails as before.
fn held(path: &Path, why: &str, moving: anyhow::Error) -> anyhow::Result<(Config, Loaded)> {
    let backup = backup_path(path);
    let bytes = std::fs::read(&backup).map_err(|_| moving)?;
    let parsed = lenient::parse(&bytes)
        .map_err(|e| anyhow::anyhow!("{} can't be read ({why}), and the last good copy can't either ({e})", path.display()))?;
    let mut problems = vec![
        format!("{} can't be read ({why}) and is left as it is", path.display()),
        format!(
            "the last good copy, {}, is used until the file can be read; changes are not saved meanwhile",
            backup.display()
        ),
    ];
    problems.extend(parsed.problems);
    for p in &problems {
        tracing::warn!("configuration: {p:?}");
    }
    let recovered = Recovered { from: "backup", moved_to: None, problems };
    Ok((parsed.config, Loaded { recovered: Some(recovered), clean: None, held: true }))
}

/// How often a held file is looked at ([`watch_held`]).
pub const HELD_LOOK: Duration = Duration::from_secs(60);

/// While the file at `path` is held: looks every `every` whether it can be read, and
/// then calls `readable` once (the service starts again and loads it). A thread
/// only while it is held.
pub fn watch_held(path: PathBuf, every: Duration, readable: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("config-held".into()).spawn(move || {
        loop {
            std::thread::sleep(every);
            if std::fs::File::open(&path).is_ok_and(|f| f.metadata().is_ok_and(|m| m.is_file())) {
                tracing::info!("{} can be read again: Candela starts again to load it", path.display());
                readable();
                return;
            }
        }
    });
    if let Err(e) = spawned {
        tracing::error!("cannot look at the held settings file again: {e}");
    }
}

/// A file that can't be read (`why`) is moved aside, and the last good copy is used,
/// else defaults. Fails only when it can't be moved aside.
fn recover(path: &Path, why: &str) -> anyhow::Result<(Config, Loaded)> {
    let moved = move_aside(path).with_context(|| {
        format!(
            "{} can't be read ({why}) and can't be moved aside",
            path.display()
        )
    })?;
    tracing::error!(
        "{} can't be read ({why}); moved to {}",
        path.display(),
        moved.display()
    );
    let mut problems = vec![format!(
        "{} couldn't be read ({why}) and was moved to {}",
        path.display(),
        moved.display()
    )];
    let backup = backup_path(path);
    let (config, from) = match std::fs::read(&backup) {
        Err(_) => (Config::default(), "defaults"),
        Ok(bytes) => match lenient::parse(&bytes) {
            Ok(parsed) => {
                problems.push(format!(
                    "the last good copy, {}, was used",
                    backup.display()
                ));
                problems.extend(parsed.problems);
                (parsed.config, "backup")
            }
            Err(e) => {
                problems.push(format!(
                    "the last good copy, {}, can't be read either ({e})",
                    backup.display()
                ));
                (Config::default(), "defaults")
            }
        },
    };
    if from == "defaults" {
        problems.push("Candela started with its default settings".into());
    }
    for p in &problems[1..] {
        tracing::warn!("configuration: {p:?}");
    }
    let recovered = Recovered {
        from,
        moved_to: Some(moved.display().to_string()),
        problems,
    };
    Ok((
        config,
        Loaded {
            recovered: Some(recovered),
            clean: None,
            held: false,
        },
    ))
}

/// Secrets older versions kept in the file that this version no longer reads, as JSON
/// pointers: the GitHub token for updates (the releases became public) and Star
/// Citizen's telemetry passphrase (this version doesn't read the game). They aren't
/// read, so they don't come back from a copy either; these go from the disk too. No
/// new file format: an older version reads the file without them as before.
const REMOVED: [&str; 2] = ["/updates/token", "/games/star_citizen/passphrase"];

/// `bytes` without the [`REMOVED`] fields; `None` when it holds none of them, or
/// isn't JSON.
fn without_removed(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut file: Value = serde_json::from_slice(bytes).ok()?;
    let mut had = false;
    for pointer in REMOVED {
        let (parent, key) = pointer.rsplit_once('/')?;
        if let Some(Value::Object(o)) = file.pointer_mut(parent) {
            had |= o.remove(key).is_some();
        }
    }
    if had { serde_json::to_vec_pretty(&file).ok() } else { None }
}

/// Takes the [`REMOVED`] fields out of the last good copy of `path`. One that can't be
/// written again is removed: better none than one with a secret in it.
fn drop_removed_from_backup(path: &Path) {
    let backup = backup_path(path);
    let Some(bytes) = std::fs::read(&backup).ok().and_then(|b| without_removed(&b)) else { return };
    if let Err(e) = write_atomic(&backup, &bytes) {
        tracing::warn!("{} holds a setting that is gone and can't be written again ({e}): removed", backup.display());
        let _ = std::fs::remove_file(&backup);
    }
}

/// Who may connect: an older copy must not bring back a code that was replaced, or an
/// address that was closed.
const ACCESS: [&str; 3] = ["pairing_code", "bind", "tailscale"];

/// Those fields of `config`, as its file has them.
fn access(config: &Config) -> Option<[Option<Value>; 3]> {
    let v = serde_json::to_value(config).ok()?;
    Some(ACCESS.map(|f| v.get(f).cloned()))
}

/// Puts `access` into the last good copy of `path`, where it says something else. One that
/// can't be changed is removed: better none than one with an old code.
fn update_backup(path: &Path, access: &[Option<Value>; 3]) {
    let backup = backup_path(path);
    let Ok(bytes) = std::fs::read(&backup) else { return };
    let there = serde_json::from_slice::<Value>(&bytes).ok();
    if there.as_ref().is_some_and(|v| ACCESS.iter().zip(access).all(|(f, value)| v.get(f) == value.as_ref())) {
        return;
    }
    let changed = there.and_then(|mut v| {
        let o = v.as_object_mut()?;
        for (field, value) in ACCESS.iter().zip(access) {
            match value {
                Some(value) => o.insert((*field).to_string(), value.clone()),
                None => o.remove(*field),
            };
        }
        serde_json::to_vec_pretty(&v).ok()
    });
    let result = match changed {
        Some(bytes) => write_atomic(&backup, &bytes),
        None => Err(std::io::Error::other("it isn't a settings file")),
    };
    if let Err(e) = result {
        tracing::warn!("{} can't take the new pairing code or address ({e}): removed", backup.display());
        let _ = std::fs::remove_file(&backup);
    }
}

/// `config.json.bak`, the last file that loaded cleanly.
fn backup_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("{name}.bak"))
}

/// `config.<what>.json` next to `config.json`.
fn sibling(path: &Path, what: &str) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match path.extension() {
        Some(ext) => path.with_file_name(format!("{stem}.{what}.{}", ext.to_string_lossy())),
        None => path.with_file_name(format!("{stem}.{what}")),
    }
}

/// Moves a file that can't be read to `config.broken-<local time>.json`.
fn move_aside(path: &Path) -> std::io::Result<PathBuf> {
    let digits: String = crate::gamelog::timestamp(SystemTime::now())
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let stamp = match (digits.get(..8), digits.get(8..14)) {
        (Some(day), Some(time)) => format!("{day}-{time}"),
        _ => digits,
    };
    for n in 1..100 {
        let what = if n == 1 {
            format!("broken-{stamp}")
        } else {
            format!("broken-{stamp}-{n}")
        };
        let to = sibling(path, &what);
        if !to.exists() {
            candela_core::files::rename(path, &to)?;
            return Ok(to);
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many broken copies",
    ))
}

/// Keeps a copy of a file a newer version wrote (`config.v<format>.json`) before this
/// version writes over it, since what it doesn't know of the file is lost then. A
/// different file kept there before stays, and this one is `config.v<format>-2.json`
/// and so on. Returns the note for people.
fn keep_newer(path: &Path, format: u64, bytes: &[u8]) -> String {
    let first = sibling(path, &format!("v{format}"));
    let mut copy = first.clone();
    let mut kept = Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many copies",
    ));
    for n in 1..100 {
        if n > 1 {
            copy = sibling(path, &format!("v{format}-{n}"));
        }
        if !copy.exists() {
            kept = write_atomic(&copy, bytes);
            break;
        }
        if std::fs::read(&copy).is_ok_and(|there| there == bytes) {
            kept = Ok(());
            break;
        }
    }
    match kept {
        Ok(()) => format!(
            "a newer version of Candela wrote this configuration (file format {format}); this version uses what it \
             knows, and the file as that version wrote it is kept as {}",
            copy.display()
        ),
        Err(e) => format!(
            "a newer version of Candela wrote this configuration (file format {format}); this version uses what it \
             knows (keeping a copy as {} failed: {e})",
            first.display()
        ),
    }
}

/// Removes temporary files of `path` that a crash left behind (see
/// [`candela_core::files::remove_stale_temporaries`]).
fn remove_stale_temporaries(path: &Path) {
    candela_core::files::remove_stale_temporaries(path, STALE);
}

/// Writes a file atomically, through the one writer of Candela's files
/// (`candela_games::files::write_private`): a temporary file of its own next to it,
/// flushed to disk, then renamed over the old one (on Unix the folder is flushed
/// too, so the rename survives a power cut), and never through a link while Candela
/// has administrator rights. Creates the folder. Only the user may read the file
/// (mode 0600 on Unix, an access list of the user alone on Windows): the settings
/// hold the pairing code and other secrets, and so do their copies.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    candela_games::files::write_private(path, bytes)
}

/// The one writer of the configuration file.
pub struct ConfigStore {
    shared: Arc<Shared>,
    delay: Duration,
    /// How the configuration came about at start, for `/api/status`.
    recovered: Mutex<Option<Recovered>>,
    /// The file as read at start, when it loaded cleanly, until it is kept as the
    /// last good copy.
    clean: Mutex<Option<Vec<u8>>>,
    started: Instant,
}

const HELD_TITLE: Text = [
    "Candela runs with older settings for now",
    "Candela läuft vorerst mit älteren Einstellungen",
    "Candela utilise pour l’instant des réglages plus anciens",
    "Candela usa por ahora una configuración anterior",
    "O Candela está usando configurações anteriores por enquanto",
];
const HELD_TEXT: Text = [
    "Another program holds the settings file. Candela uses its last good copy and loads the file as soon as it can.",
    "Ein anderes Programm hält die Einstellungsdatei fest. Candela nutzt die letzte gute Kopie und lädt die Datei, sobald es geht.",
    "Un autre programme bloque le fichier de réglages. Candela utilise la dernière copie valide et charge le fichier dès que possible.",
    "Otro programa tiene bloqueado el archivo de configuración. Candela usa la última copia buena y carga el archivo en cuanto pueda.",
    "Outro programa está segurando o arquivo de configurações. O Candela usa a última cópia boa e carrega o arquivo assim que puder.",
];

struct Shared {
    path: PathBuf,
    state: Mutex<Saves>,
    /// Wakes the writer.
    wake: Condvar,
    /// Wakes those waiting in [`ConfigStore::flush`].
    done: Condvar,
    /// Tells the website about failed saves.
    live: broadcast::Sender<Live>,
    /// How long after a failed save it is tried again by itself.
    retry: Duration,
}

#[derive(Default)]
struct Saves {
    /// The newest configuration not written yet.
    pending: Option<Config>,
    /// When to write it.
    due: Option<Instant>,
    /// Write it now.
    now: bool,
    /// The number of the newest save asked for, and of the save the last write was for.
    asked: u64,
    handled: u64,
    /// A last good copy to write.
    backup: Option<Vec<u8>>,
    /// Why the last write failed.
    error: Option<String>,
    /// The file is held, and the configuration is the last good copy's: nothing is
    /// written (see [`Loaded::held`]).
    held: bool,
    writer: bool,
    closed: bool,
    /// Files written (tests count them).
    writes: u64,
}

enum Job {
    Save(Box<Config>, u64),
    Backup(Vec<u8>),
}

impl ConfigStore {
    /// The writer for the file at `path`; failed saves are also sent to `live`.
    pub fn new(path: PathBuf, live: broadcast::Sender<Live>) -> Self {
        Self::with_delay(path, live, SAVE_DELAY)
    }

    fn with_delay(path: PathBuf, live: broadcast::Sender<Live>, delay: Duration) -> Self {
        Self::with_timings(path, live, delay, RETRY_FAILED)
    }

    fn with_timings(path: PathBuf, live: broadcast::Sender<Live>, delay: Duration, retry: Duration) -> Self {
        Self {
            shared: Arc::new(Shared {
                path,
                state: Mutex::new(Saves::default()),
                wake: Condvar::new(),
                done: Condvar::new(),
                live,
                retry,
            }),
            delay,
            recovered: Mutex::new(None),
            clean: Mutex::new(None),
            started: Instant::now(),
        }
    }

    /// Queues `config` to be written: about 300 ms after the first save of a burst,
    /// the newest one asked for is written. Never waits for the disk.
    pub fn save(&self, config: Config) {
        let mut st = lock(&self.shared.state);
        st.pending = Some(config);
        st.asked += 1;
        if st.due.is_none() {
            st.due = Some(Instant::now() + self.delay);
        }
        self.start_writer(&mut st);
        drop(st);
        self.shared.wake.notify_all();
    }

    /// Writes what is waiting now and waits for it (5 s at most). False when it
    /// couldn't be written (or not in time).
    pub fn flush(&self) -> bool {
        let mut st = lock(&self.shared.state);
        if st.pending.is_some() {
            // A save that failed waits for another try: this is one.
            if st.asked <= st.handled {
                st.asked = st.handled + 1;
            }
            st.now = true;
            self.start_writer(&mut st);
            self.shared.wake.notify_all();
        }
        let target = st.asked;
        let deadline = Instant::now() + FLUSH_WAIT;
        while st.handled < target {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = match self.shared.done.wait_timeout(st, left) {
                Ok((g, _)) => g,
                Err(e) => e.into_inner().0,
            };
        }
        st.error.is_none()
    }

    /// What [`load_for_service`] found: shown by [`ConfigStore::status`], and the
    /// file to keep by [`ConfigStore::keep_last_good`].
    pub fn loaded(&self, loaded: Loaded) {
        lock(&self.shared.state).held = loaded.held;
        *lock(&self.recovered) = loaded.recovered;
        *lock(&self.clean) = loaded.clean;
    }

    /// Whether the file is held and nothing is saved ([`Loaded::held`]).
    pub fn held(&self) -> bool {
        lock(&self.shared.state).held
    }

    /// The tray's notice while the file is held (`notices` in `/api/status`), in `lang`.
    pub fn notices(&self, lang: Lang) -> Vec<Value> {
        if !self.held() {
            return Vec::new();
        }
        vec![json!({
            "id": "config:held",
            "title": lang.of_text(&HELD_TITLE),
            "text": lang.of_text(&HELD_TEXT),
            "since_s": self.started.elapsed().as_secs(),
        })]
    }

    /// Keeps the file as read at start as `config.json.bak`, the copy the next start
    /// falls back to, if it loaded cleanly. Call it once the service runs.
    pub fn keep_last_good(&self) {
        let Some(bytes) = lock(&self.clean).take() else {
            return;
        };
        if self.held() {
            return;
        }
        let mut st = lock(&self.shared.state);
        st.backup = Some(bytes);
        self.start_writer(&mut st);
        drop(st);
        self.shared.wake.notify_all();
    }

    /// For `/api/status`: how the configuration came about at start (`recovered`,
    /// null when simply from its file), how many parts of the file are kept unread
    /// (`unreadable`), and why the last save failed (`save_error`, null when it
    /// didn't).
    pub fn status(&self, unreadable: usize) -> Value {
        json!({
            "recovered": *lock(&self.recovered),
            "unreadable": unreadable,
            "save_error": lock(&self.shared.state).error,
        })
    }

    fn start_writer(&self, st: &mut MutexGuard<'_, Saves>) {
        if st.writer {
            return;
        }
        let shared = Arc::clone(&self.shared);
        match std::thread::Builder::new()
            .name("config-save".into())
            .spawn(move || write_loop(&shared))
        {
            Ok(_) => st.writer = true,
            Err(e) => {
                let why = format!("cannot start the configuration writer: {e}");
                tracing::error!("{why}");
                st.error = Some(why);
            }
        }
    }
}

impl Drop for ConfigStore {
    /// The writer writes what is waiting, then ends.
    fn drop(&mut self) {
        let mut st = lock(&self.shared.state);
        st.closed = true;
        drop(st);
        self.shared.wake.notify_all();
    }
}

fn write_loop(shared: &Shared) {
    // Who may connect by the last file written here.
    let mut allowed: Option<[Option<Value>; 3]> = None;
    loop {
        let job = {
            let mut st = lock(&shared.state);
            loop {
                if let Some(bytes) = st.backup.take() {
                    break Job::Backup(bytes);
                }
                let now = Instant::now();
                if st.pending.is_some() && (st.now || st.closed || st.due.is_some_and(|d| d <= now))
                {
                    st.now = false;
                    st.due = None;
                    let number = st.asked;
                    let config = st.pending.take().expect("checked above");
                    break Job::Save(Box::new(config), number);
                }
                if st.closed {
                    st.writer = false;
                    return;
                }
                st = match st.due.filter(|_| st.pending.is_some()) {
                    Some(due) => match shared
                        .wake
                        .wait_timeout(st, due.saturating_duration_since(now))
                    {
                        Ok((g, _)) => g,
                        Err(e) => e.into_inner().0,
                    },
                    None => shared.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
                };
            }
        };
        match job {
            Job::Backup(bytes) => {
                let to = backup_path(&shared.path);
                match write_atomic(&to, &bytes) {
                    Ok(()) => {
                        tracing::debug!("kept the configuration as {}", to.display());
                        // (The bytes are the start's: a change since then counts.)
                        if let Some(now) = &allowed {
                            update_backup(&shared.path, now);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("cannot keep the configuration as {}: {e}", to.display())
                    }
                }
            }
            Job::Save(config, number) => {
                let held = lock(&shared.state).held;
                let result = if held {
                    Err(anyhow::anyhow!(
                        "another program holds {}; Candela runs from its last good copy until it can read the file",
                        shared.path.display()
                    ))
                } else {
                    config.save(&shared.path)
                };
                if result.is_ok()
                    && let Some(now) = access(&config)
                    && allowed.as_ref() != Some(&now)
                {
                    update_backup(&shared.path, &now);
                    allowed = Some(now);
                }
                let mut st = lock(&shared.state);
                st.handled = st.handled.max(number);
                st.writes += 1;
                let before = st.error.clone();
                match result {
                    Ok(()) => {
                        if before.is_some() {
                            tracing::info!("the configuration was saved after all");
                        }
                        st.error = None;
                    }
                    Err(e) => {
                        let why = format!("{e:#}");
                        // One line for a run of failed tries, not one a try.
                        if before.is_none() {
                            tracing::error!(
                                "could not save the configuration: {why}; tried again every {} s until it works",
                                shared.retry.as_secs()
                            );
                        } else {
                            tracing::debug!("could not save the configuration yet: {why}");
                        }
                        st.error = Some(why);
                        // Tried again by itself, with the next change, or by the
                        // flush at shutdown, whichever comes first.
                        if !st.closed {
                            if st.pending.is_none() {
                                st.pending = Some(*config);
                            }
                            if st.due.is_none() {
                                st.due = Some(Instant::now() + shared.retry);
                            }
                        }
                    }
                }
                // Sent before the lock is let go, so a flush that returns has
                // its event out already (a broadcast send never waits).
                if st.error != before {
                    let event = |error: &Option<String>| Arc::new(json!({ "type": "config", "save_error": error }).to_string());
                    // The folder holds the account's name: for this PC only.
                    let folder = shared.path.parent().map(|f| f.display().to_string()).filter(|f| !f.is_empty());
                    let away = st.error.as_ref().map(|e| folder.map_or_else(|| e.clone(), |f| e.replace(&f, "…")));
                    let _ = shared.live.send(Live::TextFor { here: true, text: event(&st.error) });
                    let _ = shared.live.send(Live::TextFor { here: false, text: event(&away) });
                }
                drop(st);
                shared.done.notify_all();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder of the test's own.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("candela-config-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn with_fps(fps: f32) -> Config {
        Config {
            fps,
            ..Config::default()
        }
    }

    fn store(path: PathBuf, delay: Duration) -> (ConfigStore, broadcast::Receiver<Live>) {
        let (live, rx) = broadcast::channel(16);
        (ConfigStore::with_delay(path, live, delay), rx)
    }

    /// A code that was replaced, or an address that was closed, doesn't come back with the
    /// last good copy; everything else in it stays as it was at the last start.
    #[test]
    fn the_last_good_copy_follows_who_may_connect() {
        let dir = Dir::new("access");
        let path = dir.0.join("config.json");
        let old = Config { pairing_code: Some("OLD-CODE".into()), bind: "0.0.0.0:7733".into(), ..with_fps(41.0) };
        old.save(&path).unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        let (live, _keep) = broadcast::channel(8);
        let store = ConfigStore::with_delay(path.clone(), live, Duration::from_millis(1));
        store.loaded(loaded);
        store.save(config.clone());
        store.keep_last_good();
        assert!(store.flush());
        let copy = || Config::load(&backup_path(&path)).unwrap();
        store.save(Config { fps: 50.0, ..config.clone() });
        assert!(store.flush());
        assert_eq!((copy().fps, copy().pairing_code.as_deref()), (41.0, Some("OLD-CODE")));
        store.save(Config { fps: 50.0, pairing_code: Some("NEW-CODE".into()), bind: "127.0.0.1:7733".into(), ..config });
        assert!(store.flush());
        assert_eq!((copy().fps, copy().pairing_code.as_deref(), copy().bind), (41.0, Some("NEW-CODE"), "127.0.0.1:7733".into()));
        drop(store);

        // A start that wasn't clean leaves the copy of an earlier one: the first save counts too,
        // also when it is written after a change and before the copy of the start.
        old.save(&backup_path(&path)).unwrap();
        let store = ConfigStore::with_delay(path.clone(), broadcast::channel(8).0, Duration::from_millis(1));
        store.save(Config { pairing_code: Some("NEW-CODE".into()), ..with_fps(50.0) });
        assert!(store.flush());
        assert_eq!((copy().fps, copy().pairing_code.as_deref()), (41.0, Some("NEW-CODE")));
        *lock(&store.clean) = Some(serde_json::to_vec(&old).unwrap());
        store.keep_last_good();
        store.save(Config { pairing_code: Some("NEW-CODE".into()), ..with_fps(51.0) });
        assert!(store.flush());
        assert_eq!((copy().fps, copy().pairing_code.as_deref()), (41.0, Some("NEW-CODE")), "the start's own bytes had the old one");
    }

    /// Puts `config` at `path`, not to be opened until what this returns is called.
    #[cfg(windows)]
    fn hold(_dir: &Path, path: &Path, config: Config) -> impl FnOnce() + Send + 'static {
        use std::os::windows::fs::OpenOptionsExt;
        config.save(path).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
        move || drop(held)
    }

    /// Puts something that can't be opened at `path`, and `config` in its place in one
    /// step once what this returns is called.
    #[cfg(not(windows))]
    fn hold(dir: &Path, path: &Path, config: Config) -> impl FnOnce() + Send + 'static {
        std::fs::create_dir(dir.join("folder")).unwrap();
        std::os::unix::fs::symlink(dir.join("folder"), path).unwrap();
        let (new, path) = (dir.join("new.json"), path.to_path_buf());
        config.save(&new).unwrap();
        move || std::fs::rename(new, path).unwrap()
    }

    /// Held by another program at sign-in: read once it comes free; still held after the
    /// wait, it goes the way of a broken file and the last good copy is used.
    #[test]
    fn a_file_that_cant_be_opened_is_tried_again_then_set_aside() {
        let dir = Dir::new("held");
        let path = dir.0.join("config.json");
        // There at every moment, as a file another program holds: Candela takes one that
        // is missing for a first start.
        let free = hold(&dir.0, &path, with_fps(40.0));
        let free = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            free();
        });
        let (config, loaded) = load_waiting(&path, Duration::from_secs(30)).unwrap();
        free.join().unwrap();
        assert_eq!((config.fps, loaded.recovered), (40.0, None), "read once it came free");

        // (A folder in its place can't be opened either.)
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        with_fps(45.0).save(&backup_path(&path)).unwrap();
        let (config, loaded) = load_waiting(&path, Duration::from_millis(300)).unwrap();
        assert_eq!(config.fps, 45.0, "from the last good copy");
        let recovered = loaded.recovered.unwrap();
        assert_eq!(recovered.from, "backup");
        assert!(recovered.problems[0].contains("can't be opened"), "{:?}", recovered.problems);
        assert!(PathBuf::from(recovered.moved_to.unwrap()).is_dir() && !path.exists(), "set aside as it was");
    }

    /// Held so that it can't be moved either: the last good copy runs, neither file is
    /// written, and once the file can be read the watcher says so.
    #[cfg(unix)]
    #[test]
    fn a_file_held_so_it_cant_be_moved_runs_from_the_copy_and_writes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("held-fast");
        let path = dir.0.join("config.json");
        with_fps(40.0).save(&path).unwrap();
        with_fps(45.0).save(&backup_path(&path)).unwrap();
        let mode = |p: &Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        // Neither opened nor moved (a folder that can't be written to).
        mode(&path, 0o000);
        mode(&dir.0, 0o555);
        if std::fs::read(&path).is_ok() {
            // Run as root: nothing is refused.
            mode(&dir.0, 0o755);
            return;
        }
        let result = load_waiting(&path, Duration::from_millis(50));
        mode(&dir.0, 0o755);
        let (config, loaded) = result.unwrap();
        assert!(loaded.held() && config.fps == 45.0, "from the last good copy");
        let recovered = loaded.recovered.as_ref().unwrap();
        assert_eq!((recovered.from, recovered.moved_to.as_deref()), ("backup", None));
        let (live, _keep) = broadcast::channel(8);
        let store = ConfigStore::with_delay(path.clone(), live, Duration::from_millis(1));
        store.loaded(loaded);
        assert!(store.held() && store.notices(Lang::En).len() == 1);
        store.save(with_fps(60.0));
        store.keep_last_good();
        assert!(!store.flush(), "nothing saved");
        assert!(store.status(0)["save_error"].as_str().unwrap().contains("last good copy"));
        mode(&path, 0o600);
        assert_eq!(Config::load(&path).unwrap().fps, 40.0, "the file stays as it was");
        assert_eq!(Config::load(&backup_path(&path)).unwrap().fps, 45.0, "and so does the copy");
        assert_eq!(lock(&store.shared.state).writes, 1, "the one try that wrote nothing");

        // Once it can be read: told once.
        mode(&path, 0o000);
        let (told, heard) = std::sync::mpsc::channel();
        watch_held(path.clone(), Duration::from_millis(20), move || told.send(()).unwrap());
        assert!(heard.recv_timeout(Duration::from_millis(200)).is_err(), "still held");
        mode(&path, 0o600);
        assert!(heard.recv_timeout(Duration::from_secs(5)).is_ok());

        // Without a copy the start fails as before.
        std::fs::remove_file(backup_path(&path)).unwrap();
        mode(&path, 0o000);
        mode(&dir.0, 0o555);
        let result = load_waiting(&path, Duration::from_millis(50));
        mode(&dir.0, 0o755);
        mode(&path, 0o600);
        assert!(result.is_err());
    }

    /// A missing file beside its last good copy isn't a first start.
    #[test]
    fn a_missing_file_starts_from_the_last_good_copy() {
        let dir = Dir::new("missing");
        let path = dir.0.join("config.json");
        let (config, loaded) = load_for_service(&path).unwrap();
        assert!(config == Config::default() && loaded.recovered.is_none(), "a first start");
        with_fps(45.0).save(&backup_path(&path)).unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        assert_eq!(config.fps, 45.0);
        let recovered = loaded.recovered.unwrap();
        assert_eq!((recovered.from, recovered.moved_to), ("backup", None));
        assert!(recovered.problems[0].contains("was missing"), "{:?}", recovered.problems);
        assert!(loaded.clean.is_none() && !loaded.held, "saved as usual, the copy stays as it is");
        // A copy that doesn't load: defaults, and the banner says so.
        std::fs::write(backup_path(&path), "{").unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        assert!(config == Config::default() && loaded.recovered.unwrap().from == "defaults");
    }

    #[test]
    fn a_file_that_is_not_json_is_moved_aside_and_the_last_good_copy_used() {
        let dir = Dir::new("broken");
        let path = dir.0.join("config.json");
        std::fs::write(&path, "{ \"fps\": 30, oops").unwrap();
        with_fps(45.0).save(&backup_path(&path)).unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        assert_eq!(config.fps, 45.0, "from the last good copy");
        let recovered = loaded.recovered.unwrap();
        assert_eq!(recovered.from, "backup");
        let moved = PathBuf::from(recovered.moved_to.unwrap());
        assert_eq!(
            std::fs::read_to_string(&moved).unwrap(),
            "{ \"fps\": 30, oops",
            "kept as it was"
        );
        let name = moved.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("config.broken-") && name.ends_with(".json"),
            "{name}"
        );
        assert!(!path.exists(), "the service writes a new one");
        assert!(
            recovered.problems[0].contains("couldn't be read"),
            "{:?}",
            recovered.problems
        );
        assert!(loaded.clean.is_none(), "not a last good copy");
    }

    #[test]
    fn without_a_last_good_copy_the_service_starts_from_defaults() {
        let dir = Dir::new("defaults");
        let path = dir.0.join("config.json");
        std::fs::write(&path, "").unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        assert_eq!(config, Config::default());
        let recovered = loaded.recovered.unwrap();
        assert_eq!((recovered.from, recovered.problems.len()), ("defaults", 2));
        // A broken backup counts as none.
        std::fs::write(&path, "[]").unwrap();
        std::fs::write(backup_path(&path), "{").unwrap();
        let (_, loaded) = load_for_service(&path).unwrap();
        assert_eq!(loaded.recovered.unwrap().from, "defaults");
        assert_eq!(
            dir.files()
                .iter()
                .filter(|f| f.starts_with("config.broken-"))
                .count(),
            2
        );
    }

    #[test]
    fn a_clean_file_becomes_the_last_good_copy_and_newer_files_are_kept() {
        let dir = Dir::new("clean");
        let path = dir.0.join("config.json");
        let text = serde_json::to_vec(&with_fps(50.0)).unwrap();
        std::fs::write(&path, &text).unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        assert_eq!((config.fps, loaded.recovered.is_none()), (50.0, true));
        let (store, _rx) = store(path.clone(), Duration::ZERO);
        store.loaded(loaded);
        store.keep_last_good();
        let deadline = Instant::now() + Duration::from_secs(30);
        while std::fs::read(backup_path(&path)).ok().as_deref() != Some(&text[..]) {
            assert!(
                Instant::now() < deadline,
                "no last good copy: {:?}",
                dir.files()
            );
            std::thread::sleep(Duration::from_millis(5));
        }

        // A file from a newer version is read, and kept as it was before anything
        // is written over it.
        let newer = br#"{ "version": 8, "fps": 70 }"#;
        std::fs::write(&path, newer).unwrap();
        let (config, loaded) = load_for_service(&path).unwrap();
        assert_eq!(config.fps, 70.0);
        let recovered = loaded.recovered.unwrap();
        assert_eq!(recovered.from, "file");
        assert!(
            recovered.problems[0].contains("file format 8"),
            "{:?}",
            recovered.problems
        );
        assert_eq!(std::fs::read(dir.0.join("config.v8.json")).unwrap(), newer);
        assert!(loaded.clean.is_none(), "not clean: not a last good copy");
    }

    /// Going back to an older version a second time keeps the newer version's file
    /// as well, beside the one from the first time, and says where; the same file
    /// read again makes no second copy.
    #[test]
    fn each_file_of_a_newer_version_is_kept() {
        let dir = Dir::new("newer-again");
        let path = dir.0.join("config.json");
        let load = |text: &[u8]| {
            std::fs::write(&path, text).unwrap();
            load_for_service(&path).unwrap().1.recovered.unwrap().problems[0].clone()
        };
        let first = br#"{ "version": 8, "fps": 70 }"#;
        let second = br#"{ "version": 8, "fps": 71 }"#;
        for (text, name) in [
            (first, "config.v8.json"),
            (first, "config.v8.json"),
            (second, "config.v8-2.json"),
            (second, "config.v8-2.json"),
            (first, "config.v8.json"),
        ] {
            let said = load(text);
            assert!(said.ends_with(name), "{said}");
        }
        assert_eq!(std::fs::read(dir.0.join("config.v8.json")).unwrap(), first);
        assert_eq!(std::fs::read(dir.0.join("config.v8-2.json")).unwrap(), second);
        assert!(!dir.0.join("config.v8-3.json").exists());
    }

    /// A settings file of a version that kept a GitHub token for updates loads as it was
    /// without it, and the token leaves the file at the next save and the last good copy
    /// at start, also an older copy than this file.
    #[test]
    fn a_github_token_older_versions_kept_leaves_the_files() {
        let dir = Dir::new("old-token");
        let path = dir.0.join("config.json");
        let mut file = serde_json::to_value(Config { pairing_code: Some("CODE".into()), ..with_fps(41.0) }).unwrap();
        file["updates"]["channel"] = json!("beta");
        let without = file.clone();
        file["updates"]["token"] = json!("github_pat_old");
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        std::fs::write(backup_path(&path), serde_json::to_vec(&file).unwrap()).unwrap();

        let (config, loaded) = load_for_service(&path).unwrap();
        let (expected, _) = lenient::parse(&serde_json::to_vec(&without).unwrap()).map(|p| (p.config, p.problems)).unwrap();
        assert_eq!(config, expected, "everything else as it was");
        assert_eq!(config.updates.channel, crate::update::Channel::Beta);
        assert!(loaded.recovered.is_none(), "nothing to tell: {:?}", loaded.recovered);
        let held = |p: &Path| String::from_utf8(std::fs::read(p).unwrap()).unwrap().contains("github_pat_old");
        assert!(!held(&backup_path(&path)), "the older copy lost it at start");
        let (store, _rx) = store(path.clone(), Duration::ZERO);
        store.loaded(loaded);
        store.save(config.clone());
        store.keep_last_good();
        assert!(store.flush());
        assert!(!held(&path) && !held(&backup_path(&path)));
        assert_eq!(Config::load(&path).unwrap(), config);
        assert_eq!(Config::load(&backup_path(&path)).unwrap(), config, "the start's copy, without the token");
    }

    /// A settings file of 0.2.0-beta.10 with Star Citizen set up (its module, its
    /// passphrase, its reactions, its values in a dashboard, an alert, a calculated
    /// sensor, a screen, the on-screen display, a layer and a threshold), made with that
    /// version's demo: it loads with nothing to tell and nothing else lost, and the
    /// passphrase leaves the file and its last good copy.
    #[test]
    fn a_file_of_a_version_that_read_star_citizen_loads_whole() {
        let dir = Dir::new("older-sc");
        let path = dir.0.join("config.json");
        let old = include_bytes!("../setup/testdata/older-star-citizen/config.json");
        std::fs::write(&path, old).unwrap();
        std::fs::write(backup_path(&path), old).unwrap();

        let (config, loaded) = load_for_service(&path).unwrap();
        assert!(loaded.recovered.is_none(), "nothing to tell: {:?}", loaded.recovered);
        assert!(config.unreadable.is_empty(), "{:?}", config.unreadable);
        let mut without: Value = serde_json::from_slice(old).unwrap();
        without["games"].as_object_mut().unwrap().remove("star_citizen");
        let expected = lenient::parse(&serde_json::to_vec(&without).unwrap()).unwrap().config;
        assert_eq!(config, expected, "everything else as it was");
        let profile = &config.profiles[&config.active_profile];
        assert_eq!(profile.reactions.len(), 5);
        assert_eq!(config.alerts.iter().filter(|a| a.signal == "sc.shield").count(), 1);
        assert!(config.modules.as_ref().unwrap().iter().any(|m| m == "star_citizen"), "kept, should it come back");

        let held = |p: &Path| String::from_utf8(std::fs::read(p).unwrap()).unwrap().contains("Abc123xyz");
        assert!(held(&path) && !held(&backup_path(&path)), "the copy lost it at start");
        let (store, _rx) = store(path.clone(), Duration::ZERO);
        store.loaded(loaded);
        store.save(config.clone());
        store.keep_last_good();
        assert!(store.flush());
        assert!(!held(&path) && !held(&backup_path(&path)));
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    /// The settings hold the pairing code and other secrets: the file and its
    /// copies are the user's alone, even where an earlier version left them
    /// readable by others (Unix: mode 0600; Windows' access list is tested in
    /// `candela_games::files`).
    #[cfg(unix)]
    #[test]
    fn the_settings_and_their_copies_are_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = Dir::new("private");
        let path = dir.0.join("config.json");
        std::fs::write(&path, serde_json::to_vec(&with_fps(50.0)).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let (_, loaded) = load_for_service(&path).unwrap();
        let (store, _rx) = store(path.clone(), Duration::ZERO);
        store.loaded(loaded);
        store.keep_last_good();
        store.save(with_fps(60.0));
        assert!(store.flush());
        let deadline = Instant::now() + Duration::from_secs(30);
        while !backup_path(&path).exists() {
            assert!(Instant::now() < deadline, "no last good copy: {:?}", dir.files());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(mode(&path), 0o600, "the file");
        assert_eq!(mode(&backup_path(&path)), 0o600, "the last good copy");
        // A newer version's file, kept as that version wrote it.
        std::fs::write(&path, br#"{ "version": 8, "fps": 70 }"#).unwrap();
        load_for_service(&path).unwrap();
        assert_eq!(mode(&dir.0.join("config.v8.json")), 0o600, "the newer version's");
    }

    #[test]
    fn saves_close_together_are_written_once_with_the_newest() {
        let dir = Dir::new("burst");
        let path = dir.0.join("config.json");
        let (store, _rx) = store(path.clone(), Duration::from_millis(200));
        for i in 0..20 {
            store.save(with_fps(10.0 + i as f32));
        }
        assert!(
            !path.exists(),
            "not yet: the file is written a moment later"
        );
        assert!(store.flush());
        assert_eq!(Config::load(&path).unwrap().fps, 29.0);
        assert_eq!(lock(&store.shared.state).writes, 1);
        assert_eq!(dir.files(), ["config.json"], "no temporary file left");
        // Without a flush, the delay writes it.
        store.save(with_fps(33.0));
        let deadline = Instant::now() + Duration::from_secs(30);
        while Config::load(&path).unwrap().fps != 33.0 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn concurrent_saves_end_with_the_last_one() {
        let dir = Dir::new("concurrent");
        let path = dir.0.join("config.json");
        let (store, _rx) = store(path.clone(), Duration::from_millis(2));
        let store = Arc::new(store);
        // Like the service: each change is made and queued under one lock, so the
        // queue holds them in order.
        let config = Arc::new(Mutex::new(Config::default()));
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let (store, config) = (Arc::clone(&store), Arc::clone(&config));
                std::thread::spawn(move || {
                    for i in 0..50 {
                        let mut c = lock(&config);
                        c.devices.insert(format!("t{t}-{i}"), Default::default());
                        store.save(c.clone());
                        drop(c);
                        if i % 10 == 0 {
                            store.flush();
                        }
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert!(store.flush());
        let saved = Config::load(&path).unwrap();
        assert_eq!(saved.devices.len(), 400, "every change is in the file");
        assert_eq!(saved, *lock(&config));
        let writes = lock(&store.shared.state).writes;
        assert!(
            (1..400).contains(&writes),
            "saves were combined: {writes} writes"
        );
        assert_eq!(dir.files(), ["config.json"], "no temporary file left");
    }

    #[test]
    fn a_failed_save_is_reported_and_tried_again() {
        let dir = Dir::new("failing");
        // The folder the file goes in is a file: nothing can be written.
        let blocker = dir.0.join("blocked");
        std::fs::write(&blocker, "").unwrap();
        let path = blocker.join("config.json");
        let (store, mut rx) = store(path.clone(), Duration::ZERO);
        store.save(with_fps(41.0));
        assert!(!store.flush(), "the write failed");
        let status = store.status(0);
        assert!(
            status["save_error"]
                .as_str()
                .is_some_and(|e| e.contains("config.json")),
            "{status}"
        );
        let Ok(Live::TextFor { here: true, text: event }) = rx.try_recv() else {
            panic!("no event for the website")
        };
        let Ok(Live::TextFor { here: false, text: away }) = rx.try_recv() else {
            panic!("no event for other computers")
        };
        assert!(away.contains("save_error") && !away.contains(&dir.0.display().to_string()), "no folder: {away}");
        let event: Value = serde_json::from_str(&event).unwrap();
        assert_eq!(event["type"], "config");
        assert!(event["save_error"].is_string());
        // Once the folder can be made, the kept save goes through on the next try.
        // (Not by itself within the test: it waits 45 s for that.)
        std::fs::remove_file(&blocker).unwrap();
        assert!(store.flush());
        assert_eq!(Config::load(&path).unwrap().fps, 41.0);
        assert_eq!(store.status(0)["save_error"], Value::Null);
        let Ok(Live::TextFor { here: true, text: event }) = rx.try_recv() else {
            panic!("no event for the website")
        };
        assert!(event.contains("\"save_error\":null"), "{event}");
    }

    /// A save that failed is tried again by itself, without another change,
    /// until it works; then nothing more is written.
    #[test]
    fn a_failed_save_is_tried_again_by_itself() {
        let dir = Dir::new("retrying");
        let blocker = dir.0.join("blocked");
        std::fs::write(&blocker, "").unwrap();
        let path = blocker.join("config.json");
        let (live, _rx) = broadcast::channel(8);
        let store = ConfigStore::with_timings(path.clone(), live, Duration::ZERO, Duration::from_millis(30));
        store.save(with_fps(43.0));
        assert!(!store.flush(), "the write failed");
        let tries = |store: &ConfigStore| lock(&store.shared.state).writes;
        let until = Instant::now() + Duration::from_secs(30);
        while tries(&store) < 3 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(tries(&store) >= 3, "tried again: {}", tries(&store));
        std::fs::remove_file(&blocker).unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !store.status(0)["save_error"].is_null() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(Config::load(&path).unwrap().fps, 43.0);
        let written = tries(&store);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(tries(&store), written, "nothing unsaved, nothing written");
    }

    #[test]
    fn temporary_files_left_by_a_crash_are_removed() {
        let dir = Dir::new("stale");
        let path = dir.0.join("config.json");
        let old = dir.0.join(".config.json.4242-0.tmp");
        let recent = dir.0.join(".config.json.4242-1.tmp");
        let other = dir.0.join(".adapters.json.4242-0.tmp");
        for f in [&old, &recent, &other] {
            std::fs::write(f, "{").unwrap();
        }
        let file = std::fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        load_for_service(&path).unwrap();
        assert!(
            !old.exists() && recent.exists() && other.exists(),
            "{:?}",
            dir.files()
        );
    }
}
