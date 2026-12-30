//! "Import from other programs" on the Performance page's presets: MSI
//! Afterburner's and ASUS GPU Tweak III's saved profiles, found on disk,
//! matched to the cards and translated into Candela's values
//! ([`candela_gpu::import`]; the description is
//! docs/protocols/gpu-profile-import.md).
//!
//! - `GET /api/gpu/import`: every profile found, by card, each with what
//!   Candela would set, what it leaves out and why. `?folder=` looks in one
//!   more folder (or file) the user names.
//! - `POST /api/gpu/import` with `{"gpu", "path", "set", "name"}` (and the
//!   same `"folder"`): reads that set again and saves it as a new preset of
//!   the card. Nothing is applied: that stays the presets' own way, with its
//!   checks and its trial.
//!
//! The other programs' files are only read, never written, renamed or
//! deleted, and the programs themselves are never started, stopped or
//! signalled (description 11). Files are opened read-only with full sharing,
//! read at once and closed; a file caught while its program saved it is read
//! once more after a second (3.1).
//!
//! GPU Tweak III (6.3): only a profile's V/F curve is imported; its slider
//! values are shown as read, since what the file holds there isn't confirmed
//! (14.1 b). A file in a card folder belongs to the card whose ids are in the
//! folder's name (or to the only card); a file the user exported and names
//! here says no card, so it is offered to every card, as GPU Tweak III's own
//! import asks which card to import into (5.2), with its model text compared
//! with the cards' names. The curve needs the card's stock V/F curve, which
//! Candela doesn't read yet (description 14.13), so for now such a profile is
//! shown with its curve and why it can't be added.
//!
//! The folders are Windows' (Afterburner's `Profiles` folder in its program
//! folder; GPU Tweak III's `TuningProfiles`): elsewhere only `folder` is
//! searched, and the page doesn't offer the import.
//!
//! Every request comes from this PC, like any GPU change.

use super::{context, presets};
use crate::state::AppState;
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_gpu::GpuReading;
use candela_gpu::import::afterburner::{self, CardFile, FileCard, SetRead};
use candela_gpu::import::tweak::TweakView;
use candela_gpu::import::{Card, Translation, translate, tweak};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/gpu/import", get(list).post(add))
}

/// How long to wait before the one more read of a file that was busy or
/// half written (3.1).
const PAUSE: Duration = Duration::from_secs(1);

/// What the page tells the user about the other programs (description 12).
const REAPPLY: &str = "MSI Afterburner and GPU Tweak III put their own values back on the card each time they start (Afterburner when “apply overclocking at system start-up” is on). While one of them starts with Windows, it replaces what Candela applies: turn that off in the program, or keep it from starting with Windows (Windows Settings → Apps → Startup).";

/// Which program a file is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Program {
    Afterburner,
    Tweak,
}

impl Program {
    fn key(self) -> &'static str {
        match self {
            Program::Afterburner => "afterburner",
            Program::Tweak => "gpu_tweak",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Program::Afterburner => "MSI Afterburner",
            Program::Tweak => "ASUS GPU Tweak III",
        }
    }
}

/// A profile file found.
#[derive(Clone, Debug)]
struct Found {
    program: Program,
    path: PathBuf,
    /// Seconds since 1970.
    modified: Option<u64>,
    /// A GPU Tweak III file the user named, not in a card folder: an export,
    /// which names no card (5.2).
    exported: bool,
}

/// Where to look: Afterburner's profile folders, GPU Tweak III's
/// `TuningProfiles` folders, and what the user named.
#[derive(Debug, Default)]
struct Places {
    afterburner: Vec<PathBuf>,
    /// Looked in only while the folders above hold no card file (3.1).
    afterburner_old: Vec<PathBuf>,
    tweak: Vec<PathBuf>,
    picked: Option<PathBuf>,
}

impl Places {
    /// The programs' own folders on this PC (Windows), plus `folder`.
    fn here(folder: Option<&str>) -> Self {
        Places {
            picked: folder.map(str::trim).filter(|f| !f.is_empty()).map(PathBuf::from),
            ..Self::programs()
        }
    }

    /// Afterburner's and GPU Tweak III's folders under Program Files (3.1, 3.2).
    #[cfg(windows)]
    fn programs() -> Self {
        let mut p = Places::default();
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        for root in ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(env) {
            let ab = root.join("MSI Afterburner").join("Profiles");
            if !p.afterburner.contains(&ab) {
                p.afterburner.push(ab);
            }
            let gt = root.join("ASUS").join("GPUTweakIII").join(tweak::PROFILES_FOLDER);
            if !p.tweak.contains(&gt) {
                p.tweak.push(gt);
            }
        }
        if let Some(local) = env("LOCALAPPDATA") {
            for under in ["Program Files (x86)", "Program Files"] {
                p.afterburner_old.push(local.join("VirtualStore").join(under).join("MSI Afterburner").join("Profiles"));
            }
        }
        p
    }

    /// None off Windows.
    #[cfg(not(windows))]
    fn programs() -> Self {
        Places::default()
    }

    /// Every folder looked in, for the page.
    fn searched(&self) -> Vec<String> {
        self.afterburner
            .iter()
            .chain(&self.tweak)
            .chain(&self.picked)
            .map(|p| p.display().to_string())
            .collect()
    }
}

fn modified(path: &Path) -> Option<u64> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

fn found(program: Program, path: PathBuf) -> Found {
    Found {
        program,
        modified: modified(&path),
        path,
        exported: false,
    }
}

/// A GPU Tweak III file the user named directly, or found directly in the
/// folder the user named.
fn exported(path: PathBuf) -> Found {
    Found {
        exported: true,
        ..found(Program::Tweak, path)
    }
}

/// The files of `dir`, sorted by name (none when it can't be listed).
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_xml(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))
}

/// Afterburner's card files in `dir`.
fn afterburner_in(dir: &Path) -> Vec<Found> {
    entries(dir)
        .into_iter()
        .filter(|p| p.is_file() && afterburner::is_card_file(&file_name(p)))
        .map(|p| found(Program::Afterburner, p))
        .collect()
}

/// GPU Tweak III's profiles below a `TuningProfiles` folder: one folder per card.
fn tweak_in(root: &Path) -> Vec<Found> {
    entries(root)
        .into_iter()
        .filter(|d| d.is_dir())
        .flat_map(|d| entries(&d))
        .filter(|p| is_xml(p))
        .map(|p| found(Program::Tweak, p))
        .collect()
}

/// Every profile file in `places`.
fn find(places: &Places) -> Vec<Found> {
    let mut out: Vec<Found> = places.afterburner.iter().flat_map(|d| afterburner_in(d)).collect();
    if out.is_empty() {
        out.extend(places.afterburner_old.iter().flat_map(|d| afterburner_in(d)));
    }
    out.extend(places.tweak.iter().flat_map(|d| tweak_in(d)));
    if let Some(p) = &places.picked {
        if p.is_file() {
            out.push(if is_xml(p) { exported(p.clone()) } else { found(Program::Afterburner, p.clone()) });
        } else {
            out.extend(afterburner_in(p));
            out.extend(entries(p).into_iter().filter(|f| is_xml(f)).map(exported));
            out.extend(tweak_in(p));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|f| seen.insert(f.path.clone()));
    out
}

/// Reads a whole file without keeping it open, letting its program read,
/// write and delete it meanwhile (3.1). A sharing violation is tried once
/// more after `pause`.
fn read_shared(path: &Path, pause: Duration) -> Result<Vec<u8>, String> {
    let once = || -> std::io::Result<Vec<u8>> {
        use std::io::Read;
        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
            opts.share_mode(0x1 | 0x2 | 0x4);
        }
        let f = opts.open(path)?;
        if f.metadata()?.len() > candela_gpu::import::MAX_BYTES {
            return Err(std::io::Error::other("larger than 1 MB: not a profile"));
        }
        let mut bytes = Vec::new();
        f.take(candela_gpu::import::MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
    let busy = |e: &std::io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33));
    match once() {
        Err(e) if busy(&e) => {
            std::thread::sleep(pause);
            once()
        }
        other => other,
    }
    .map_err(|e| format!("{} can't be read: {e}", path.display()))
}

/// An Afterburner file read and parsed: its card and its sets. A set that
/// can't be read may have been caught half saved: one more read after
/// `pause`, whose result counts (3.1).
fn read_afterburner(path: &Path, pause: Duration) -> Result<(FileCard, CardFile), String> {
    let card = afterburner::file_card(&file_name(path))?;
    let maker = card.maker().ok_or("the file is neither an NVIDIA nor an AMD card's")?;
    let parse = || read_shared(path, pause).and_then(|b| afterburner::parse(&b, maker));
    match parse() {
        Ok(f) if !f.has_refused() => Ok((card, f)),
        _ => {
            std::thread::sleep(pause);
            parse().map(|f| (card, f))
        }
    }
}

/// How well a file fits a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    /// Same ids, same place on the bus.
    Place,
    /// Same ids, another place (the card moved slots, or another card of the
    /// same model).
    Moved,
    /// Same ids; Candela doesn't know the card's place (AMD).
    Ids,
}

impl Fit {
    fn key(self) -> &'static str {
        match self {
            Fit::Place => "place",
            Fit::Moved => "moved",
            Fit::Ids => "ids",
        }
    }
}

/// How file `fc` fits card `gpu`; `None`: it's another card's (5.1).
fn fit(fc: &FileCard, gpu: &GpuReading) -> Option<Fit> {
    if let Some(pci) = &gpu.pci {
        return fc.same_ids(pci).then(|| if fc.same_place(pci) { Fit::Place } else { Fit::Moved });
    }
    gpu.bases
        .hardware_id
        .as_deref()
        .filter(|id| fc.same_hardware_id(id))
        .map(|_| Fit::Ids)
}

/// The PCI vendor and device id of a card, where known.
fn ids(gpu: &GpuReading) -> Option<(u16, u16)> {
    gpu.pci.map(|p| (p.vendor, p.device_id)).or(gpu.memory.pci_id)
}

/// How a GPU Tweak III file came to a card (5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TweakFit {
    /// The card's ids are in the card folder's name.
    Folder,
    /// The folder's name doesn't say; this is the only card.
    Only,
    /// An exported file: the user chooses the card.
    Chosen,
}

impl TweakFit {
    fn key(self) -> &'static str {
        match self {
            TweakFit::Folder => "folder",
            TweakFit::Only => "only",
            TweakFit::Chosen => "chosen",
        }
    }
}

/// The cards (by index in `gpus`) a GPU Tweak III file may go to, and how
/// (3.2, 5.2): the cards whose ids (upper-case hex, no padding) are in its
/// folder's name; else, for an exported file, every card; else the only
/// card there is. None: it is no card's here.
fn tweak_cards(f: &Found, gpus: &[GpuReading]) -> Vec<(usize, TweakFit)> {
    let folder = f.path.parent().map(file_name).unwrap_or_default().to_ascii_uppercase();
    let named: Vec<(usize, TweakFit)> = gpus
        .iter()
        .enumerate()
        .filter(|(_, g)| ids(g).is_some_and(|(v, d)| folder.contains(&format!("{v:X}{d:X}"))))
        .map(|(i, _)| (i, TweakFit::Folder))
        .collect();
    if !named.is_empty() {
        named
    } else if f.exported {
        (0..gpus.len()).map(|i| (i, TweakFit::Chosen)).collect()
    } else if gpus.len() == 1 {
        vec![(0, TweakFit::Only)]
    } else {
        Vec::new()
    }
}

/// A file's name without `.xml`: GPU Tweak III's mode name.
fn stem(path: &Path) -> String {
    let name = file_name(path);
    let cut = name.len() - if name.to_ascii_lowercase().ends_with(".xml") { 4 } else { 0 };
    name[..cut].to_string()
}

/// What the page says about where a GPU Tweak III profile comes from.
fn tweak_notes(f: &Found, fit: TweakFit, view: Option<&TweakView>, gpu: &GpuReading, gpus: &[GpuReading]) -> Vec<String> {
    let mut notes = Vec::new();
    if tweak::BUILT_IN_MODES.contains(&stem(&f.path).as_str()) {
        notes.push("One of GPU Tweak III's own modes, from the card's BIOS table: Candela offers the card maker's modes itself where it knows them.".to_string());
    }
    match fit {
        TweakFit::Folder if gpus.len() > 1 => notes.push("Matched by the card's ids in the name of GPU Tweak III's card folder: check that it is this card.".to_string()),
        TweakFit::Folder => {}
        TweakFit::Only => notes.push("The card folder's name doesn't say which card it is: this is the only card here.".to_string()),
        TweakFit::Chosen => notes.push("An exported file doesn't say which card it is for: it is added to this card, the one the import was opened from.".to_string()),
    }
    if fit == TweakFit::Chosen
        && let Some(model) = view.and_then(|v| v.model.as_deref())
    {
        let others: Vec<&str> = gpus
            .iter()
            .filter(|g| g.id != gpu.id && tweak::model_names_card(model, &g.name))
            .map(|g| g.name.as_str())
            .collect();
        if tweak::model_names_card(model, &gpu.name) {
            notes.push(format!("Its model text, {model}, names this card."));
        } else if let Some(other) = others.first() {
            notes.push(format!("Its model text, {model}, names another card here ({other}): add it there instead."));
        } else {
            notes.push(format!("Its model text is {model}."));
        }
    }
    notes
}

/// Why a GPU Tweak III profile can't be added, when it can't.
fn tweak_why_not(t: &Translation, view: &TweakView) -> Option<String> {
    if let Some(why) = &t.refused {
        return Some(why.clone());
    }
    if t.importable() {
        return None;
    }
    Some(match t.skipped.iter().find(|s| s.what == translate::TWEAK_CURVE) {
        Some(s) => format!("Only the V/F curve is imported from GPU Tweak III, and this one can’t be: {}.", s.why),
        None if view.curve.is_empty() => "Only the V/F curve is imported from GPU Tweak III, and this profile has none.".to_string(),
        None => "Nothing in this profile is something Candela can set on this card.".to_string(),
    })
}

/// One profile of a GPU Tweak III file, translated for `gpu`; `index` is
/// its place in the file, `of` how many the file has.
fn tweak_entry(f: &Found, (index, of): (usize, usize), view: &TweakView, gpu: &GpuReading, fit: TweakFit, gpus: &[GpuReading]) -> Value {
    let t = translate::gpu_tweak(view, Card { gpu, stock_curve: None });
    let name = stem(&f.path);
    json!({
        "program": Program::Tweak.key(),
        "program_name": Program::Tweak.name(),
        "path": f.path.display().to_string(),
        "file": file_name(&f.path),
        "modified": f.modified,
        "set": index.to_string(),
        "label": if of > 1 { format!("{name}, profile {}", index + 1) } else { name.clone() },
        "builtin_mode": tweak::BUILT_IN_MODES.contains(&name.as_str()),
        "fit": fit.key(),
        "exported": f.exported,
        "model_match": view.model.as_deref().is_some_and(|m| tweak::model_names_card(m, &gpu.name)),
        "importable": t.importable(),
        "why_not": tweak_why_not(&t, view),
        "read": view,
        "translation": t,
        "notes": tweak_notes(f, fit, Some(view), gpu, gpus),
    })
}

/// A GPU Tweak III file that can't be read, as the page shows it.
fn tweak_unread(f: &Found, why: &str, gpu: &GpuReading, fit: TweakFit, gpus: &[GpuReading]) -> Value {
    json!({
        "program": Program::Tweak.key(),
        "program_name": Program::Tweak.name(),
        "path": f.path.display().to_string(),
        "file": file_name(&f.path),
        "modified": f.modified,
        "set": Value::Null,
        "label": stem(&f.path),
        "builtin_mode": tweak::BUILT_IN_MODES.contains(&stem(&f.path).as_str()),
        "fit": fit.key(),
        "exported": f.exported,
        "importable": false,
        "why_not": format!("This file can’t be read: {why}"),
        "problem": why,
        "notes": tweak_notes(f, fit, None, gpu, gpus),
    })
}

/// One importable set of an Afterburner file, translated for `gpu`.
fn afterburner_entry(f: &Found, file: &CardFile, set: &str, gpu: &GpuReading, fit: Fit) -> Value {
    let t = translate::afterburner(file, set, Card { gpu, stock_curve: None });
    let mut notes = Vec::new();
    match fit {
        Fit::Place => {}
        Fit::Moved => notes.push("This file is for a card of the same model at another place on the PCI bus: the card moved slots, or it is another card like it.".to_string()),
        Fit::Ids => notes.push("The AMD driver doesn't tell Candela where the card sits on the PCI bus: the file is matched by the card's ids only.".to_string()),
    }
    json!({
        "program": Program::Afterburner.key(),
        "program_name": Program::Afterburner.name(),
        "path": f.path.display().to_string(),
        "file": file_name(&f.path),
        "modified": f.modified,
        "set": set,
        "label": afterburner::section_label(set),
        "at_start": set == "Startup",
        "fit": fit.key(),
        "importable": t.importable(),
        "why_not": t.refused.clone().or_else(|| (!t.importable()).then(|| "Nothing in this set is something Candela can set on this card.".to_string())),
        "translation": t,
        "notes": notes,
    })
}

/// A card's profiles as the page lists them, each with its file's time.
type Listed = Vec<(Option<u64>, Value)>;

/// What `GET /api/gpu/import` answers for `gpus`, from the files in `places`.
fn overview(places: &Places, gpus: &[GpuReading], pause: Duration) -> Value {
    let files = find(places);
    let mut cards: Vec<(Listed, bool)> = gpus.iter().map(|_| (Vec::new(), false)).collect();
    let mut unmatched = Vec::new();
    // Afterburner: by card, the files at the card's own place first; files at
    // another place only when there is none (5.1 step 3).
    let mut ab: Vec<Vec<(Found, FileCard, CardFile, Fit)>> = gpus.iter().map(|_| Vec::new()).collect();
    for f in files.iter().filter(|f| f.program == Program::Afterburner) {
        let (fc, file) = match read_afterburner(&f.path, pause) {
            Ok(x) => x,
            Err(why) => {
                unmatched.push(json!({"path": f.path.display().to_string(), "program_name": Program::Afterburner.name(), "why": why}));
                continue;
            }
        };
        let mut any = false;
        for (i, g) in gpus.iter().enumerate() {
            if let Some(how) = fit(&fc, g) {
                ab[i].push((f.clone(), fc, file.clone(), how));
                any = true;
            }
        }
        if !any {
            unmatched.push(json!({"path": f.path.display().to_string(), "program_name": Program::Afterburner.name(), "why": "no card in this PC has these ids (Afterburner keeps a file for every card it has seen)"}));
        }
    }
    for (i, list) in ab.into_iter().enumerate() {
        let own = list.iter().any(|(_, _, _, how)| *how == Fit::Place);
        for (f, _, file, how) in list.iter().filter(|(_, _, _, how)| !own || *how == Fit::Place) {
            for set in afterburner::OFFERED {
                if matches!(file.set(set), None | Some(SetRead::Empty)) {
                    continue;
                }
                cards[i].0.push((f.modified, afterburner_entry(f, file, set, &gpus[i], *how)));
            }
        }
        cards[i].1 = !own && list.iter().any(|(_, _, _, how)| *how == Fit::Moved);
    }
    for f in files.iter().filter(|f| f.program == Program::Tweak) {
        let to = tweak_cards(f, gpus);
        if to.is_empty() {
            unmatched.push(json!({"path": f.path.display().to_string(), "program_name": Program::Tweak.name(), "why": "its card folder's name doesn't say which of the cards here it belongs to"}));
            continue;
        }
        let read = read_shared(&f.path, pause).and_then(|b| tweak::read(&b));
        for (i, fit) in to {
            let g = &gpus[i];
            match &read {
                Ok(views) => {
                    for (n, view) in views.iter().enumerate() {
                        cards[i].0.push((f.modified, tweak_entry(f, (n, views.len()), view, g, fit, gpus)));
                    }
                }
                Err(why) => cards[i].0.push((f.modified, tweak_unread(f, why, g, fit, gpus))),
            }
        }
    }
    let cards: Vec<Value> = gpus
        .iter()
        .zip(cards)
        .map(|(g, (mut entries, moved))| {
            // Newest file first; a file's sets keep their order.
            entries.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
            let mut notes = Vec::new();
            if moved {
                notes.push("No Afterburner file is for this card's place on the PCI bus: the ones of the same model are shown, newest first.");
            }
            json!({
                "gpu": g.id,
                "name": g.name,
                "profiles": entries.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
                "notes": notes,
            })
        })
        .collect();
    json!({
        "available": cfg!(windows),
        "searched": places.searched(),
        "cards": cards,
        "unmatched": unmatched,
        "reapply": REAPPLY,
    })
}

#[derive(Deserialize)]
struct ListQuery {
    folder: Option<String>,
}

/// `GET /api/gpu/import`.
async fn list(State(s): St, peer: Option<Peer>, Query(q): Query<ListQuery>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || {
        let gpus = st.gpu.list(context(&st)).gpus;
        overview(&Places::here(q.folder.as_deref()), &gpus, PAUSE)
    })
    .await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    gpu: String,
    path: String,
    set: String,
    name: String,
    folder: Option<String>,
}

/// `POST /api/gpu/import`: the set read and translated again, saved as a new
/// preset. Only a file the search finds is read.
async fn add(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<AddBody>) -> ApiResult {
    from_this_pc(peer)?;
    let st = Arc::clone(&s);
    let out = blocking(move || add_one(&st, &body, PAUSE)).await??;
    Ok(Json(out))
}

fn add_one(st: &AppState, body: &AddBody, pause: Duration) -> Result<Value, ApiError> {
    let places = Places::here(body.folder.as_deref());
    let f = find(&places)
        .into_iter()
        .find(|f| f.path.display().to_string() == body.path)
        .ok_or_else(|| ApiError::not_found(format!("no profile file {} where Candela looks", body.path)))?;
    if f.program == Program::Tweak {
        return add_tweak(st, body, &f, pause);
    }
    if !afterburner::OFFERED.contains(&body.set.as_str()) {
        return Err(ApiError::bad(format!("{:?} isn't a set Candela imports (expected one of {})", body.set, afterburner::OFFERED.join(", "))));
    }
    let (fc, file) = read_afterburner(&f.path, pause).map_err(ApiError::bad)?;
    let gpu = presets::reading(st, &body.gpu)?;
    if fit(&fc, &gpu).is_none() {
        return Err(ApiError::bad("this file is another card's: a curve belongs to one chip, so it is never imported into another card"));
    }
    let t = translate::afterburner(&file, &body.set, Card { gpu: &gpu, stock_curve: None });
    if !t.importable() {
        return Err(ApiError::bad(t.refused.unwrap_or_else(|| "nothing in this set is something Candela can set on this card".into())));
    }
    candela_gpu::presets::check(&gpu, &t.values).map_err(ApiError::bad)?;
    let mut out = presets::save_new(st, &gpu.id, &body.name, t.values.clone())?;
    tracing::info!("GPU {}: imported {} {} from {}", gpu.id, Program::Afterburner.name(), body.set, f.path.display());
    out["translation"] = json!(t);
    Ok(out)
}

/// `POST /api/gpu/import` for a GPU Tweak III file: profile `set` (its place
/// in the file, from 0) into the card the file may go to (5.2).
fn add_tweak(st: &AppState, body: &AddBody, f: &Found, pause: Duration) -> Result<Value, ApiError> {
    let index: usize = body
        .set
        .parse()
        .map_err(|_| ApiError::bad(format!("{:?} isn't a profile of a GPU Tweak III file (expected its number, from 0)", body.set)))?;
    let gpu = presets::reading(st, &body.gpu)?;
    let gpus = st.gpu.list(context(st)).gpus;
    let fits = tweak_cards(f, &gpus).iter().any(|(i, _)| gpus[*i].id == gpu.id);
    if !fits {
        return Err(ApiError::bad("this file is another card's: a curve belongs to one chip, so it is never imported into another card"));
    }
    let views = read_shared(&f.path, pause).and_then(|b| tweak::read(&b)).map_err(ApiError::bad)?;
    let view = views
        .get(index)
        .ok_or_else(|| ApiError::bad(format!("the file has no profile {index} (it has {})", views.len())))?;
    let t = translate::gpu_tweak(view, Card { gpu: &gpu, stock_curve: None });
    if let Some(why) = tweak_why_not(&t, view) {
        return Err(ApiError::bad(why));
    }
    candela_gpu::presets::check(&gpu, &t.values).map_err(ApiError::bad)?;
    let mut out = presets::save_new(st, &gpu.id, &body.name, t.values.clone())?;
    tracing::info!("GPU {}: imported {} profile {index} from {}", gpu.id, Program::Tweak.name(), f.path.display());
    out["translation"] = json!(t);
    Ok(out)
}

#[cfg(test)]
pub(super) mod tests;
