//! How a game is described: one JSON file each in this folder, built in. Where its file
//! is, which reader reads it, how the file names keys, and English words for its actions
//! and groups. The format is in docs/design/game-keybinds.md, "How a game is described".

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The built-in descriptions, one file per game.
const BUILTIN: &[(&str, &str)] = &[
    ("war_thunder", include_str!("war_thunder.json")),
    ("star_citizen", include_str!("star_citizen.json")),
    ("elite", include_str!("elite.json")),
    ("minecraft", include_str!("minecraft.json")),
    ("factorio", include_str!("factorio.json")),
];

/// The folders a description's file may be under, by the variable Windows names them
/// with: the user's and the PC's own (a subset of those a file adapter may name, see
/// `LOCAL_FOLDERS` in the service's `shared_files.rs`). Any other variable could name a
/// network share.
pub const FOLDER_VARIABLES: &[&str] = &["USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA"];

/// The names in a path that stand for a folder found otherwise.
const PLACEHOLDERS: [&str; 3] = ["{install}", "{account}", "{number}"];

/// Longest path pattern, in parts.
const MAX_PARTS: usize = 16;

/// A game, as Candela reads its keys.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    /// Short and fixed: the API's id (`war_thunder`).
    pub id: String,
    pub name: String,
    /// Nobody has compared what Candela shows with the game yet.
    #[serde(default = "experimental")]
    pub experimental: bool,
    /// Its program's file name: while it runs, the game is on this PC.
    #[serde(default)]
    pub process: Option<String>,
    /// A file that is in the game's folder and says it is the game's (Star Citizen's
    /// `{game}/{install}/Data.p4k`). Without it, a folder is the game's where its
    /// [`process`](Self::process) is somewhere near the top.
    #[serde(default)]
    pub marker: Option<FilePattern>,
    /// Its Steam app id, when it is on Steam.
    #[serde(default)]
    pub steam_app: Option<u32>,
    /// Where the game's own folder is when it isn't from Steam, the likeliest first:
    /// the folders its installer suggests. `{game}` in [`files`](Self::files) stands for
    /// the first of them that holds the file, or for Steam's folder of the game.
    #[serde(default)]
    pub game_folders: Vec<FilePattern>,
    /// The game's folder may be anywhere (another drive): it is looked for where its
    /// program runs from, where it was found last time, and in its launcher's records.
    #[serde(default)]
    pub anywhere: bool,
    /// Where a launcher writes down the game's folder.
    #[serde(default)]
    pub records: Vec<Record>,
    /// A file that names the player's account that played last, whose folder counts
    /// (`{account}` in a path; War Thunder's `lastlogin.blk`).
    #[serde(default)]
    pub account: Option<Account>,
    /// Several installs of the game side by side, each with a file of its own: the
    /// names of their folders (Star Citizen's `LIVE`, `PTU`), as `{install}` in a path.
    /// The one whose file changed last is read, and named by one of these words.
    #[serde(default)]
    pub installs: Vec<String>,
    /// Folders that are there once the game is on this PC, though its file may not be yet.
    #[serde(default)]
    pub here: Vec<FilePattern>,
    /// Where the file with the keys is on Windows, and under Proton on Linux; the first
    /// path that finds one counts, and of the files it finds the one [`pick`](Self::pick)
    /// says.
    pub files: Vec<FilePattern>,
    /// Of several files of one path: the one changed last, or the one with the highest
    /// version in its name (Elite's `Custom.4.2.binds` before `Custom.4.0.binds`).
    #[serde(default)]
    pub pick: Pick,
    /// Paths of [`files`](Self::files) whose files hold part of the actions only (Elite's
    /// stock presets in the game's folder): never complete.
    #[serde(default)]
    pub partial: Vec<FilePattern>,
    /// Where it is for the game's own Linux version.
    #[serde(default)]
    pub files_linux: Vec<FilePattern>,
    /// The reader.
    pub format: Format,
    /// Options of the `lines` reader.
    #[serde(default)]
    pub lines: Option<LinesFormat>,
    /// Whether the file holds every action or only what the player changed.
    pub holds: Holds,
    /// Actions of which a line shows that the file holds every action: without one of
    /// them it isn't complete (Minecraft's files before 1.21.11 keep F3's keys out).
    #[serde(default)]
    pub complete_with: Vec<String>,
    /// How the file names keys.
    pub keys: KeyNames,
    /// A name as the file writes it (after [`KeyNames::prefix`]) to a place (`KeyJ`), a
    /// mouse button (`mouse:back`) or words (`words:Joystick`).
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// For a file that names letters: names of signs by the layout the file is in (Elite's
    /// `Key_Acute` on a German keyboard), by language tag, then as [`names`](Self::names).
    #[serde(default)]
    pub layouts: BTreeMap<String, BTreeMap<String, String>>,
    /// Starts of action ids left out when an id is made readable (`v_`, `ID_`).
    #[serde(default)]
    pub strip: Vec<String>,
    /// In the order to show them.
    #[serde(default)]
    pub groups: Vec<GroupDef>,
    /// Words for actions, by id.
    #[serde(default)]
    pub actions: BTreeMap<String, ActionDef>,
    /// Old ids of actions the game renamed, to their new ones (Minecraft's
    /// `key.swapHands`, now `key.swapOffhand`).
    #[serde(default)]
    pub renamed: BTreeMap<String, String>,
    /// What the game has where the file holds only changes, from the facts document's
    /// tables, for each preset the file may build on.
    #[serde(default)]
    pub defaults: Vec<Defaults>,
    /// Where the words and defaults come from (a section of the facts document).
    #[serde(default)]
    pub source: Option<String>,
}

/// A launcher's record of where it put the game: a registry value, the lines of its log,
/// or a small file that holds the folder. Each is one more place to look, never the
/// truth: the folder it names counts only where the game is.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// A registry key of the user's or the PC's (`HKCU\Software\…`, `HKLM\…`), Windows only.
    #[serde(default)]
    pub registry: Option<String>,
    /// Its value that holds the folder.
    #[serde(default)]
    pub value: Option<String>,
    /// The record names the launcher's own folder; the game's is beside it, by this name.
    #[serde(default)]
    pub beside: Option<String>,
    /// A launcher's log: its lines name the folder the game was started from.
    #[serde(default)]
    pub log: Option<FilePattern>,
    /// In the log, the words before `<install> from (<folder>)` (Star Citizen's
    /// `Launching Star Citizen `); the last line counts.
    #[serde(default)]
    pub line: Option<String>,
    /// A small text file whose first line is the folder (a helper's on Linux).
    #[serde(default)]
    pub file: Option<FilePattern>,
}

/// The file that names whose file counts: the account that played last (War Thunder's
/// `lastlogin.blk`), or the preset the game uses (Elite's `StartPreset.4.start`). What it
/// names stands for `{account}` in a path.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    /// Where it is (the first found counts).
    pub files: Vec<FilePattern>,
    /// The setting in it (a BLK file) whose value is the account's number.
    #[serde(default)]
    pub setting: Option<String>,
    /// Or the line of a text file, from 1, that names it. Where the file's lines don't all
    /// name the same, what is read isn't complete (Elite's parts may use other presets).
    #[serde(default)]
    pub line: Option<usize>,
    /// Once it is known, only paths with `{account}` count: no other file stands in for
    /// the one it names.
    #[serde(default)]
    pub only: bool,
}

/// Which of several files counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// The one changed last.
    #[default]
    Newest,
    /// The one whose name has the highest numbers, then the one changed last.
    Highest,
}

fn experimental() -> bool {
    true
}

/// The readers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// War Thunder's text `.blk`.
    Blk,
    /// Star Citizen's `actionmaps.xml`.
    ScActionmaps,
    /// Elite Dangerous' `.binds`.
    EliteBinds,
    /// A line for each action: `name:value` or `name=value` (Minecraft, Factorio).
    Lines,
}

/// Options of the `lines` reader.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinesFormat {
    /// Between the action and its keys: `:` or `=`.
    pub separator: String,
    /// Only lines whose name starts so are actions (Minecraft's `key_`); the rest of
    /// the file is settings of other kinds.
    #[serde(default)]
    pub action_prefix: Option<String>,
    /// Only lines in this section (`[controls]`).
    #[serde(default)]
    pub section: Option<String>,
    /// A line that starts so is an action the player never changed, with its default
    /// (Factorio's `; move-up=W`); other lines that start so are comments.
    #[serde(default)]
    pub unchanged_prefix: Option<String>,
    /// Comments: lines that start so are skipped (where not `unchanged_prefix`).
    #[serde(default)]
    pub comment: Vec<String>,
    /// Between bindings of one action (Factorio: `,`): none, one binding only.
    #[serde(default)]
    pub alternatives: Option<String>,
    /// Between keys held together (`+`).
    #[serde(default)]
    pub together: Option<String>,
    /// What a line has for "no key" (`key.keyboard.unknown`, `NONE`).
    #[serde(default)]
    pub none: Vec<String>,
    /// After the key, this and a key held with it (Forge's `key.keyboard.f:CONTROL`).
    #[serde(default)]
    pub held: Option<String>,
    /// Lines whose name ends so are more bindings of the action without it (Factorio's
    /// `rotate-alternative`, `rotate-controller`).
    #[serde(default)]
    pub more: Vec<String>,
    /// Actions used while another action's key is held (Minecraft's debug keys with F3).
    #[serde(default)]
    pub held_with: Option<HeldWith>,
    /// A setting the file must have, or the game doesn't use it (Minecraft's `version`).
    #[serde(default)]
    pub needs: Option<String>,
}

/// Actions whose keys are pressed while another action's key is held.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldWith {
    /// The action whose key is held (`key.debug.modifier`).
    pub action: String,
    /// The actions whose ids start so (`key.debug.`)…
    pub prefix: String,
    /// …except these.
    #[serde(default)]
    pub except: Vec<String>,
}

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    /// Every action, with what it has.
    All,
    /// Only what the player changed.
    Changes,
}

/// How a file names keys.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyNames {
    /// By their place (a scan code, an American key's name), or by the letter on them.
    pub by: KeysBy,
    /// What stands before each key's name (`Key_`), left out before it is looked up.
    #[serde(default)]
    pub prefix: Option<String>,
    /// The file writes a name in small or capital letters alike (Star Citizen: `K` and
    /// `k`); the tables have it in small letters.
    #[serde(default)]
    pub any_case: bool,
    /// The layout of a file that names letters and no layout of its own (Elite: `en-US`);
    /// none: the one in use.
    #[serde(default)]
    pub layout: Option<String>,
}

/// By place or by letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeysBy {
    /// The name says where the key is; the description's table has every name.
    Place,
    /// A single character names the key that types it in the file's layout, else the one
    /// in use; other names are in the description's table.
    Letter,
}

/// A group of actions a player knows (aircraft, tank, on foot).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupDef {
    pub id: String,
    pub name: String,
    /// Actions whose ids start so are in it, unless the description puts them elsewhere.
    #[serde(default)]
    pub prefixes: Vec<String>,
    /// Actions whose ids end so are in it, unless the description puts them elsewhere.
    #[serde(default)]
    pub suffixes: Vec<String>,
    /// Actions in these sections of the file are in it (Star Citizen's action maps).
    #[serde(default)]
    pub sections: Vec<String>,
}

/// A group as the API names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    pub id: String,
    pub name: String,
}

/// Words for one action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDef {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    /// A shorter name for a drawn key, where a word of the name doesn't fit (at most 8 letters).
    #[serde(default)]
    pub short: Option<String>,
}

/// The defaults of one preset.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    /// The preset the file names; none: whatever it names, or where it names none.
    #[serde(default)]
    pub preset: Option<String>,
    /// The table has every action of the game: only then can the keys be complete.
    pub complete: bool,
    /// Where the table comes from, and the game's version.
    pub source: String,
    /// Each action's bindings, each a list of parts held together, named as
    /// [`Description::names`]' values are (`KeyJ`, `mouse:left`).
    pub actions: BTreeMap<String, Vec<Vec<String>>>,
}

/// A path where a file or folder may be: a folder Candela knows to start from, then
/// names, each of which may hold `*`. A name may also be `{install}`, one of the
/// description's installs, or `{number}`, a name of digits only; and it may hold
/// `{account}`, what the description's account file names (`{account}.4.*.binds`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePattern {
    pub root: Root,
    pub parts: Vec<String>,
}

/// The folders a path may start from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    /// A folder of the user's or the PC's, by its Windows variable (one of
    /// [`FOLDER_VARIABLES`]). On Linux, for a Steam game, the same folder in the game's
    /// Proton prefix.
    Variable(String),
    /// The user's Documents, wherever Windows keeps them (OneDrive too).
    Documents,
    /// The game's own folder.
    Game,
    /// Steam's folder for each of its users (`userdata/<id>`).
    SteamUser,
    /// Linux: the home folder.
    Home,
    /// Linux: `$XDG_CONFIG_HOME`, else `~/.config`.
    XdgConfig,
    /// Linux: `$XDG_DATA_HOME`, else `~/.local/share`.
    XdgData,
}

impl FilePattern {
    /// Reads a pattern: `%LOCALAPPDATA%/Frontier Developments/*.binds`, `{game}/USER/...`.
    pub fn parse(text: &str) -> Result<FilePattern, String> {
        if text.contains('\\') {
            return Err(format!("`{text}`: write paths with `/`"));
        }
        let mut parts = text.split('/');
        let first = parts.next().unwrap_or_default();
        let root = match first {
            "{documents}" => Root::Documents,
            "{game}" => Root::Game,
            "{steam_user}" => Root::SteamUser,
            "~" => Root::Home,
            "{xdg_config}" => Root::XdgConfig,
            "{xdg_data}" => Root::XdgData,
            v if v.len() > 2 && v.starts_with('%') && v.ends_with('%') => {
                let name = &v[1..v.len() - 1];
                let known = FOLDER_VARIABLES.iter().find(|k| k.eq_ignore_ascii_case(name));
                Root::Variable(known.ok_or_else(|| format!("`{text}`: Candela doesn't know where %{name}% is"))?.to_string())
            }
            _ => {
                return Err(format!(
                    "`{text}`: a path starts with a folder Candela knows: %LOCALAPPDATA%, {{documents}}, {{game}}, {{steam_user}}, ~ …"
                ));
            }
        };
        let parts: Vec<String> = parts.map(str::to_string).collect();
        if parts.is_empty() || parts.len() > MAX_PARTS {
            return Err(format!("`{text}`: a path names a file below its folder, in at most {MAX_PARTS} parts"));
        }
        for p in &parts {
            let fine = !p.is_empty()
                && p != "."
                && p != ".."
                && !p.contains([':', '%', '<', '>', '|', '"', '?', '\0'])
                && (PLACEHOLDERS.contains(&p.as_str()) || !p.replace("{account}", "").contains(['{', '}']))
                && !p.ends_with(['.', ' '])
                && !p.starts_with(' ');
            if !fine {
                return Err(format!("`{text}`: `{p}` is no name of a folder or file"));
            }
        }
        Ok(FilePattern { root, parts })
    }

    /// Whether a name matches part `i` (`*` stands for anything); case is ignored, as
    /// Windows does. `{install}` matches one of `installs` and gives it back;
    /// `{account}` stands for `account` (a part with it matches nothing without one);
    /// `{number}` matches a name of digits.
    pub fn matches<'a>(&self, i: usize, name: &str, installs: &'a [String], account: Option<&str>) -> Option<Option<&'a str>> {
        let part = self.parts.get(i)?;
        match part.as_str() {
            "{install}" => installs.iter().find(|w| w.eq_ignore_ascii_case(name)).map(|w| Some(w.as_str())),
            "{number}" => (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())).then_some(None),
            p if p.contains("{account}") => {
                let account = account.filter(|a| is_name(a))?;
                wildcard(&p.replace("{account}", account).to_lowercase(), &name.to_lowercase()).then_some(None)
            }
            _ => wildcard(&part.to_lowercase(), &name.to_lowercase()).then_some(None),
        }
    }

    /// Whether the path holds `{account}`.
    pub fn has_account(&self) -> bool {
        self.parts.iter().any(|p| p.contains("{account}"))
    }

    /// Whether part `i` names one folder or file only, as it stands.
    pub fn is_plain(&self, i: usize) -> bool {
        self.parts.get(i).is_some_and(|p| !p.contains(['*', '{']))
    }
}

impl<'de> Deserialize<'de> for FilePattern {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        FilePattern::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Whether an account file's word may stand in a name: a plain file name of its own,
/// with no `*` that would make it a pattern.
pub fn is_name(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 64
        && word != "."
        && word != ".."
        && !word.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0', '{', '}'])
        && !word.chars().any(char::is_control)
}

/// Whether `name` fits `pattern`, where `*` stands for any run of characters.
fn wildcard(pattern: &str, name: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else { return pattern == name };
    let Some(mut left) = name.strip_prefix(first) else { return false };
    let pieces: Vec<&str> = rest.split('*').collect();
    let (last, middle) = pieces.split_last().expect("split gives one piece at least");
    for piece in middle {
        match left.find(piece) {
            Some(i) => left = &left[i + piece.len()..],
            None => return false,
        }
    }
    left.len() >= last.len() && left.ends_with(last)
}

/// What a name in [`Description::names`] or a default stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Key(&'static str),
    Mouse(String),
    Words(String),
}

/// Reads a value of [`Description::names`]: a place, `mouse:<button>` or `words:<text>`.
pub(crate) fn target(value: &str) -> Result<Target, String> {
    if let Some(button) = value.strip_prefix("mouse:") {
        return if super::is_mouse_button(button) { Ok(Target::Mouse(button.into())) } else { Err(format!("`{value}`: no mouse button")) };
    }
    if let Some(words) = value.strip_prefix("words:") {
        return if words.trim().is_empty() { Err(format!("`{value}`: no words")) } else { Ok(Target::Words(words.into())) };
    }
    super::place(value).map(Target::Key).ok_or_else(|| format!("`{value}`: no place on a keyboard Candela knows"))
}

/// Reads and checks a description.
pub fn check_description(text: &str) -> Result<Description, String> {
    let desc: Description = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).map_err(|e| e.to_string())?;
    check(&desc)?;
    Ok(desc)
}

fn check(desc: &Description) -> Result<(), String> {
    let id_fine = !desc.id.is_empty() && desc.id.len() <= 40 && desc.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !id_fine {
        return Err(format!("id `{}`: small letters, digits and `_` only", desc.id));
    }
    if desc.name.trim().is_empty() {
        return Err("name: empty".into());
    }
    if desc.files.is_empty() && desc.files_linux.is_empty() {
        return Err("files: where is the file?".into());
    }
    let all = desc.files.iter().chain(&desc.files_linux).chain(&desc.here).chain(&desc.game_folders).chain(&desc.marker);
    for p in all {
        if p.parts.iter().any(|x| x == "{install}") && desc.installs.is_empty() {
            return Err("`{install}` in a path, but no installs".into());
        }
    }
    for p in desc.game_folders.iter().chain(desc.account.iter().flat_map(|a| &a.files)) {
        if p.root == Root::Game || p.has_account() {
            return Err("game_folders, account: a folder can't be found by itself".into());
        }
    }
    for p in &desc.partial {
        if !desc.files.contains(p) {
            return Err("partial: a path of `files`".into());
        }
    }
    if let Some(p) = &desc.marker
        && p.root != Root::Game
    {
        return Err("marker: `{game}/…/<a file of the game's>`".into());
    }
    let account_used = desc.files.iter().chain(&desc.files_linux).any(FilePattern::has_account);
    if account_used != desc.account.is_some() {
        return Err("account: `{account}` in a path, and an account file, go together".into());
    }
    if let Some(a) = &desc.account {
        let setting = a.setting.as_deref().is_some_and(|s| !s.trim().is_empty());
        let line = a.line.is_some_and(|n| (1..=16).contains(&n));
        if setting == line {
            return Err("account: a setting or a line from 1 to 16, one of them".into());
        }
    }
    if desc.here.iter().chain(&desc.game_folders).chain(&desc.marker).any(FilePattern::has_account) {
        return Err("here, game_folders, marker: no `{account}`".into());
    }
    for r in &desc.records {
        let kinds = usize::from(r.registry.is_some()) + usize::from(r.log.is_some()) + usize::from(r.file.is_some());
        if kinds != 1 {
            return Err("records: each is a registry value, a log or a file".into());
        }
        if let Some(key) = &r.registry {
            let hive = key.split('\\').next().unwrap_or_default();
            if !matches!(hive, "HKCU" | "HKLM") || key.split('\\').any(|p| p == ".." || p.is_empty()) || r.value.as_deref().is_none_or(str::is_empty) {
                return Err(format!("records: `{key}` is no registry key and value of the user's or the PC's"));
            }
        } else if r.value.is_some() || r.beside.is_some() {
            return Err("records: `value` and `beside` go with a registry key".into());
        }
        if r.log.is_some() != r.line.as_deref().is_some_and(|l| !l.trim().is_empty()) {
            return Err("records: a log, and the words of its line, go together".into());
        }
        if let Some(b) = &r.beside
            && (b.is_empty() || b == "." || b == ".." || b.contains(['/', '\\', ':', '%', '{', '}']))
        {
            return Err(format!("records: `{b}` is no name of a folder"));
        }
        if r.log.iter().chain(&r.file).any(|p| p.root == Root::Game || p.parts.iter().any(|x| PLACEHOLDERS.contains(&x.as_str()))) {
            return Err("records: a launcher's file is found by itself".into());
        }
    }
    for w in &desc.installs {
        if w.is_empty() || w.len() > 20 || !w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(format!("installs: `{w}` is no short word"));
        }
    }
    if (desc.format == Format::Lines) != desc.lines.is_some() {
        return Err("lines: options for the `lines` reader, and only for it".into());
    }
    if let Some(l) = &desc.lines {
        if !matches!(l.separator.as_str(), ":" | "=") {
            return Err("lines.separator: `:` or `=`".into());
        }
        let empty = |s: &Option<String>| s.as_deref().is_some_and(str::is_empty);
        if empty(&l.alternatives) || empty(&l.together) || empty(&l.held) || l.more.iter().any(String::is_empty) {
            return Err("lines: an empty separator or ending".into());
        }
    }
    for (name, value) in &desc.names {
        target(value).map_err(|e| format!("names.{name}: {e}"))?;
        if desc.keys.any_case && name.to_lowercase() != *name {
            return Err(format!("names.{name}: in small letters, as `any_case` looks it up"));
        }
    }
    if !desc.layouts.is_empty() && desc.keys.by != KeysBy::Letter {
        return Err("layouts: for a file that names letters".into());
    }
    for (tag, table) in &desc.layouts {
        for (name, value) in table {
            target(value).map_err(|e| format!("layouts.{tag}.{name}: {e}"))?;
            if desc.keys.any_case && name.to_lowercase() != *name {
                return Err(format!("layouts.{tag}.{name}: in small letters, as `any_case` looks it up"));
            }
        }
    }
    let groups: Vec<&str> = desc.groups.iter().map(|g| g.id.as_str()).collect();
    for (i, g) in desc.groups.iter().enumerate() {
        if g.id.is_empty() || groups[..i].contains(&g.id.as_str()) {
            return Err(format!("groups: `{}` is empty or twice", g.id));
        }
    }
    for (id, a) in &desc.actions {
        if let Some(g) = &a.group
            && !groups.contains(&g.as_str())
        {
            return Err(format!("actions.{id}: no group `{g}`"));
        }
        if let Some(s) = &a.short
            && (s.trim().is_empty() || s.chars().count() > 8)
        {
            return Err(format!("actions.{id}: short `{s}`: 1 to 8 letters"));
        }
    }
    if !desc.defaults.is_empty() && desc.holds == Holds::All {
        return Err("defaults: only for a file that holds changes".into());
    }
    for d in &desc.defaults {
        for (id, bindings) in &d.actions {
            for part in bindings.iter().flatten() {
                target(part).map_err(|e| format!("defaults.{id}: {e}"))?;
            }
        }
    }
    Ok(())
}

/// The built-in descriptions, read once. One that doesn't load is left out (the tests
/// make sure none is).
pub fn builtin() -> &'static [Description] {
    static ALL: OnceLock<Vec<Description>> = OnceLock::new();
    ALL.get_or_init(|| {
        BUILTIN
            .iter()
            .filter_map(|(id, text)| match check_description(text) {
                Ok(d) if d.id == *id => Some(d),
                Ok(d) => {
                    tracing::error!("game keys: the description {id} says it is {}", d.id);
                    None
                }
                Err(e) => {
                    tracing::error!("game keys: the description {id} doesn't load: {e}");
                    None
                }
            })
            .collect()
    })
}

/// The built-in description of game `id`.
pub fn by_id(id: &str) -> Option<&'static Description> {
    builtin().iter().find(|d| d.id == id)
}

impl Description {
    /// The group of action `id` found in `section` of the file.
    pub(crate) fn group_of(&self, id: &str, section: Option<&str>) -> Option<String> {
        if let Some(g) = self.actions.get(id).and_then(|a| a.group.clone()) {
            return Some(g);
        }
        let by_prefix = self.groups.iter().find(|g| {
            g.prefixes.iter().any(|p| id.starts_with(p.as_str())) || g.suffixes.iter().any(|x| id.ends_with(x.as_str()))
        });
        let by_section = || section.and_then(|s| self.groups.iter().find(|g| g.sections.iter().any(|x| x == s)));
        by_prefix.or_else(by_section).map(|g| g.id.clone())
    }

    /// The words for action `id`. An id of a section and an action (Star Citizen's
    /// `spaceship_movement/v_eject`) is tidied from the action's part. Elsewhere a `/`
    /// belongs to the name (a Minecraft mod's `Open/Close Map`).
    pub(crate) fn name_of(&self, id: &str) -> String {
        let own = match self.format {
            Format::ScActionmaps => id.split_once('/').map_or(id, |(_, a)| a),
            _ => id,
        };
        self.actions.get(id).and_then(|a| a.name.clone()).unwrap_or_else(|| super::tidy(own, &self.strip))
    }

    /// An action's shorter name, if the description has one.
    pub(crate) fn short_of(&self, id: &str) -> Option<String> {
        self.actions.get(id).and_then(|a| a.short.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_description_loads() {
        for (id, text) in BUILTIN {
            let d = check_description(text).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(d.id, *id);
        }
        assert_eq!(builtin().len(), BUILTIN.len());
        assert!(by_id("war_thunder").is_some() && by_id("nope").is_none());
    }

    #[test]
    fn every_builtin_name_is_a_place_there_is() {
        // `check` reads every value of `names` and every default; here once more, plainly.
        for d in builtin() {
            for (name, value) in &d.names {
                assert!(target(value).is_ok(), "{}: {name} → {value}", d.id);
            }
            for set in &d.defaults {
                for (id, bindings) in &set.actions {
                    for part in bindings.iter().flatten() {
                        assert!(target(part).is_ok(), "{}: {id} → {part}", d.id);
                    }
                }
            }
        }
    }

    #[test]
    fn no_builtin_path_leads_out_of_the_allowed_folders() {
        for d in builtin() {
            let account = d.account.iter().flat_map(|a| &a.files);
            for p in d.files.iter().chain(&d.files_linux).chain(&d.partial).chain(&d.here).chain(&d.game_folders).chain(&d.marker).chain(account).chain(d.records.iter().flat_map(|r| r.log.iter().chain(&r.file))) {
                if let Root::Variable(v) = &p.root {
                    assert!(FOLDER_VARIABLES.contains(&v.as_str()), "{}: {v}", d.id);
                }
                assert!(p.parts.iter().all(|x| x != ".." && x != "." && !x.is_empty()), "{}: {p:?}", d.id);
            }
        }
    }

    #[test]
    fn paths_start_in_known_folders_and_stay_below_them() {
        let fine = FilePattern::parse("%LOCALAPPDATA%/Frontier Developments/Elite Dangerous/Options/Bindings/*.binds").unwrap();
        assert_eq!(fine.root, Root::Variable("LOCALAPPDATA".into()));
        assert_eq!(fine.parts.len(), 5);
        assert_eq!(FilePattern::parse("%localappdata%/x").unwrap().root, Root::Variable("LOCALAPPDATA".into()));
        for bad in [
            "C:/Games/x.xml",
            "/etc/passwd",
            "//server/share/x",
            "\\\\server\\share\\x",
            "%HOMESHARE%/x",
            "%LOGONSERVER%/x",
            "{game}/../../x",
            "{game}/./x",
            "{game}//x",
            "{game}",
            "{game}/a:b",
            "{game}/{other}/x",
            "{game}/x%TEMP%",
            "x/{game}/y",
            "~/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q",
        ] {
            assert!(FilePattern::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn wildcards_match_one_name_each() {
        assert!(wildcard("*.binds", "custom.4.2.binds"));
        assert!(wildcard("*.4.*.binds", "custom.4.2.binds"));
        assert!(!wildcard("*.4.*.binds", "custom.3.0.binds"));
        assert!(wildcard("machine.blk", "machine.blk"));
        assert!(!wildcard("a*a", "a"));
        assert!(wildcard("*", ""));
        let p = FilePattern::parse("{game}/{install}/USER/*.xml").unwrap();
        let installs = vec!["LIVE".to_string(), "PTU".to_string()];
        assert_eq!(p.matches(0, "ptu", &installs, None), Some(Some("PTU")));
        assert_eq!(p.matches(0, "Backup", &installs, None), None);
        assert_eq!(p.matches(1, "user", &installs, None), Some(None), "case is ignored");
        assert_eq!(p.matches(2, "actionmaps.XML", &installs, None), Some(None));
        assert_eq!(p.matches(3, "x", &installs, None), None);
        let p = FilePattern::parse("%LOCALAPPDATA%/B/{account}.4.*.binds").unwrap();
        assert_eq!(p.matches(1, "Custom.4.2.binds", &[], Some("custom")), Some(None));
        assert_eq!(p.matches(1, "Custom.3.0.binds", &[], Some("Custom")), None);
        assert_eq!(p.matches(1, "Custom.4.2.binds", &[], None), None);
        assert_eq!(p.matches(1, "x.4.2.binds", &[], Some("*")), None, "no pattern from a file's word");
        assert!(FilePattern::parse("~/{account}x{other}").is_err());
        let p = FilePattern::parse("{documents}/Saves/{account}/{number}/m.blk").unwrap();
        assert_eq!(p.matches(1, "123", &[], Some("123")), Some(None));
        assert_eq!(p.matches(1, "124", &[], Some("123")), None);
        assert_eq!(p.matches(1, "123", &[], None), None);
        assert_eq!(p.matches(2, "0042", &[], None), Some(None));
        assert_eq!(p.matches(2, "last", &[], None), None);
        assert!(p.is_plain(0) && !p.is_plain(1) && !p.is_plain(2) && p.is_plain(3));
    }

    #[test]
    fn a_broken_description_says_what_is_wrong() {
        let base = |extra: &str| {
            format!(r#"{{"id":"x","name":"X","files":["~/x.txt"],"format":"lines","lines":{{"separator":"="}},"holds":"all","keys":{{"by":"place"}}{extra}}}"#)
        };
        assert!(check_description(&base("")).is_ok());
        for (extra, why) in [
            (r#","names":{"A":"KeyAA"}"#, "no place"),
            (r#","names":{"A":"mouse:button3"}"#, "no mouse button"),
            (r#","actions":{"a":{"group":"g"}}"#, "no group"),
            (r#","defaults":[{"complete":true,"source":"s","actions":{}}]"#, "only for a file that holds changes"),
            (r#","installs":["LIVE/x"]"#, "no short word"),
            (r#","records":[{"registry":"HKCU\\Software\\X"}]"#, "no registry key and value"),
            (r#","records":[{"registry":"HKCR\\X","value":"v"}]"#, "no registry key and value"),
            (r#","records":[{"log":"~/l.log"}]"#, "go together"),
            (r#","records":[{"file":"{game}/x.conf"}]"#, "found by itself"),
            (r#","records":[{"file":"~/x.conf","beside":"X"}]"#, "go with a registry key"),
            (r#","records":[{"registry":"HKLM\\X","value":"v","beside":"../X"}]"#, "no name of a folder"),
            (r#","records":[{}]"#, "registry value, a log or a file"),
            (r#","marker":"~/x.p4k""#, "marker"),
            (r#","partial":["~/y.txt"]"#, "a path of `files`"),
            (r#","layouts":{"de-DE":{"plus":"BracketRight"}}"#, "for a file that names letters"),
            (r#","unknown":1"#, "unknown field"),
        ] {
            let e = check_description(&base(extra)).unwrap_err();
            assert!(e.contains(why), "{extra}: {e}");
        }
        let any_case = base(r#","names":{"Esc":"Escape"}"#).replace(r#"{"by":"place"}"#, r#"{"by":"place","any_case":true}"#);
        assert!(check_description(&any_case).unwrap_err().contains("small letters"));
    }
}
