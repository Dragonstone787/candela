//! Pictures for dashboards (`image` backgrounds and elements): uploads kept in
//! `pictures/` beside the settings.
//!
//! An upload is decoded within [`Limits`], scaled down to what screens can show
//! and encoded again (`candela_lcd::picture`): Candela keeps and serves only files
//! it wrote, never the uploaded bytes. Each picture is `<id>.png`, `.jpg` or
//! `.gif` with its details in `<id>.json`. Ids are 16 random hex digits and never
//! reused, so a dashboard refers to a picture by its id and a copy never goes
//! stale.
//!
//! Screens load the pictures their layout draws when the layout changes or a
//! picture comes or goes ([`Pictures::generation`]); one that several screens show
//! is decoded once ([`Pictures::load`]). Nothing runs while no dashboard shows a
//! picture.

use crate::state::lock;
use candela_games::files;
use candela_lcd::picture::{self, Encoded, Format, Limits, Picture, PictureError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// Most pictures kept.
pub const MAX_PICTURES: usize = 200;
/// Most bytes all pictures take on disk together.
pub const MAX_STORED: u64 = 512 << 20;
/// The longest name kept, in characters.
const MAX_NAME: usize = 100;
/// The largest kept file read back (an animation at its limits, LZW at its worst).
const MAX_FILE: u64 = 64 << 20;

/// The limits for reading a file Candela wrote itself: a kept picture or one in a pack.
/// Uploads keep [`Limits::default`]; written again with every frame whole, an upload
/// below that can come out larger. Sizes, frames and memory are limited as for an upload.
pub fn kept_limits() -> Limits {
    Limits { max_bytes: MAX_FILE as usize, ..Limits::default() }
}

/// A kept picture's details, as `GET /api/lcd/pictures` lists them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PictureInfo {
    pub id: String,
    pub name: String,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    /// One loop of an animation; 0 for a still picture.
    pub duration_ms: u64,
    /// The size of the kept file.
    pub bytes: u64,
    /// When it was uploaded, in seconds since 1970.
    pub created: u64,
}

/// Why an upload was not kept.
#[derive(Debug)]
pub enum AddError {
    /// Not a picture Candela reads, or over the limits.
    Picture(PictureError),
    /// Too many pictures or bytes kept already.
    Full(String),
    /// Writing failed.
    Io(String),
}

impl std::fmt::Display for AddError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Picture(e) => write!(f, "{e}"),
            Self::Full(why) | Self::Io(why) => write!(f, "{why}"),
        }
    }
}

/// Whether `id` is shaped like a picture id (16 lowercase hex digits). Anything
/// else is never looked up on disk.
pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The kept pictures, and the decoded ones screens show.
pub struct Pictures {
    dir: PathBuf,
    /// Decoded pictures by id, while a screen holds them.
    cache: Mutex<HashMap<String, Weak<Picture>>>,
    /// How the last read of a kept picture went, by id, with why it failed: a
    /// picture isn't read again to find out until it changes.
    read: Mutex<HashMap<String, Option<String>>>,
    /// Counts uploads and deletions.
    generation: AtomicU64,
    /// One upload or deletion at a time: the limits count what is there.
    writing: Mutex<()>,
}

impl Pictures {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            cache: Mutex::default(),
            read: Mutex::default(),
            generation: AtomicU64::new(0),
            writing: Mutex::new(()),
        }
    }

    /// The folder for `config_path`'s pictures: `pictures` beside it.
    pub fn dir_for(config_path: &Path) -> PathBuf {
        config_path.parent().unwrap_or(Path::new(".")).join("pictures")
    }

    /// Counts uploads and deletions: screens look again when it changes.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn info_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn file_path(&self, id: &str, format: Format) -> PathBuf {
        self.dir.join(format!("{id}.{}", format.extension()))
    }

    /// The pictures kept, newest first.
    pub fn list(&self) -> Vec<PictureInfo> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<PictureInfo> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name();
                self.get(name.to_str()?.strip_suffix(".json")?)
            })
            .collect();
        out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// Picture `id`'s details, if it is kept.
    pub fn get(&self, id: &str) -> Option<PictureInfo> {
        if !valid_id(id) {
            return None;
        }
        let text = files::read_text(&self.info_path(id), 64 << 10).ok()?;
        let info: PictureInfo = serde_json::from_str(&text).ok()?;
        (info.id == id && self.file_path(id, info.format).is_file()).then_some(info)
    }

    /// Whether picture `id` is kept, without reading anything.
    pub fn contains(&self, id: &str) -> bool {
        valid_id(id) && self.info_path(id).is_file()
    }

    /// The file kept for picture `id`.
    pub fn file(&self, id: &str) -> Option<(Format, Vec<u8>)> {
        let info = self.get(id)?;
        let bytes = files::read(&self.file_path(id, info.format), MAX_FILE).ok()?;
        Some((info.format, bytes))
    }

    /// Reads an upload, checks it and keeps it, encoded again. `name` is what the
    /// user calls it (the file name, say).
    pub fn add(&self, name: &str, bytes: &[u8]) -> Result<PictureInfo, AddError> {
        self.keep(None, name, None, bytes, &Limits::default())
    }

    /// Keeps a picture someone sent with a layout ([`crate::packs`]) like [`Pictures::add`];
    /// one that is kept already isn't kept twice. The second is whether it is new.
    pub fn add_once(&self, name: &str, bytes: &[u8]) -> Result<(PictureInfo, bool), AddError> {
        // As it is: the pack was made here. Encoded again: it was added before, since
        // the same file always comes out the same.
        if let Some(info) = self.same(bytes) {
            return Ok((info, false));
        }
        let (decoded, encoded) = again(bytes, &kept_limits())?;
        if let Some(info) = self.same(&encoded.bytes) {
            return Ok((info, false));
        }
        self.store(None, name, None, &decoded, &encoded).map(|info| (info, true))
    }

    /// The kept picture whose file is `bytes`.
    fn same(&self, bytes: &[u8]) -> Option<PictureInfo> {
        self.list()
            .into_iter()
            .filter(|p| p.bytes == bytes.len() as u64)
            .find(|p| self.file(&p.id).is_some_and(|(_, kept)| kept == bytes))
    }

    /// Keeps a picture under the id `id` (a setup restored), replacing one of that
    /// id: read, checked and encoded again like an upload, so dashboards that name
    /// it show it. `created` is when it was first uploaded.
    pub fn put(&self, id: &str, name: &str, created: u64, bytes: &[u8]) -> Result<PictureInfo, AddError> {
        if !valid_id(id) {
            return Err(AddError::Io(format!("{id:?} is not a picture id")));
        }
        self.keep(Some(id), name, Some(created), bytes, &Limits::default())
    }

    fn keep(&self, id: Option<&str>, name: &str, created: Option<u64>, bytes: &[u8], limits: &Limits) -> Result<PictureInfo, AddError> {
        let (decoded, encoded) = again(bytes, limits)?;
        self.store(id, name, created, &decoded, &encoded)
    }

    fn store(&self, id: Option<&str>, name: &str, created: Option<u64>, decoded: &Picture, encoded: &Encoded) -> Result<PictureInfo, AddError> {
        let _one = lock(&self.writing);
        // A picture of the same id is replaced: it doesn't count.
        let kept: Vec<PictureInfo> = self.list().into_iter().filter(|p| Some(p.id.as_str()) != id).collect();
        if kept.len() >= MAX_PICTURES {
            return Err(AddError::Full(format!(
                "Candela keeps at most {MAX_PICTURES} pictures: delete some first"
            )));
        }
        let stored: u64 = kept.iter().map(|p| p.bytes).sum();
        if stored + encoded.bytes.len() as u64 > MAX_STORED {
            return Err(AddError::Full(format!(
                "Candela keeps at most {} MB of pictures: delete some first",
                MAX_STORED >> 20
            )));
        }
        let id = match id {
            Some(id) => {
                // The old file goes first when its format differs.
                if let Some(old) = self.get(id) {
                    let _ = files::remove(&self.file_path(id, old.format));
                }
                id.to_string()
            }
            None => self.new_id().map_err(AddError::Io)?,
        };
        let info = PictureInfo {
            id,
            name: clean_name(name),
            format: encoded.format,
            width: decoded.width(),
            height: decoded.height(),
            frames: decoded.frame_count(),
            duration_ms: decoded.duration().as_millis() as u64,
            bytes: encoded.bytes.len() as u64,
            created: created.unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs())
            }),
        };
        let io = |e: std::io::Error| AddError::Io(format!("saving the picture: {e}"));
        files::check_dir(&self.dir).map_err(io)?;
        lock(&self.read).remove(&info.id);
        files::write(&self.file_path(&info.id, info.format), &encoded.bytes).map_err(io)?;
        // The details last: a listed picture always has its file.
        let details = serde_json::to_vec_pretty(&info).map_err(|e| AddError::Io(e.to_string()))?;
        if let Err(e) = files::write(&self.info_path(&info.id), &details) {
            let _ = files::remove(&self.file_path(&info.id, info.format));
            return Err(io(e));
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
        Ok(info)
    }

    /// Deletes picture `id`; `false` when there is none.
    pub fn remove(&self, id: &str) -> std::io::Result<bool> {
        let _one = lock(&self.writing);
        let Some(info) = self.get(id) else {
            return Ok(false);
        };
        // The details first: then it is no longer listed, whatever happens next.
        files::remove(&self.info_path(id))?;
        if let Err(e) = files::remove(&self.file_path(id, info.format)) {
            tracing::warn!("deleting picture {id:?}: {e}");
        }
        lock(&self.cache).remove(id);
        lock(&self.read).remove(id);
        self.generation.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }

    /// Picture `id` decoded, shared by every screen that shows it. `None` when it
    /// isn't kept or can't be read (logged).
    pub fn load(&self, id: &str) -> Option<Arc<Picture>> {
        if let Some(p) = lock(&self.cache).get(id).and_then(Weak::upgrade) {
            return Some(p);
        }
        let (_, bytes) = self.file(id)?;
        match picture::decode(&bytes, &kept_limits()) {
            Ok(p) => {
                let p = Arc::new(p);
                let mut cache = lock(&self.cache);
                cache.retain(|_, w| w.strong_count() > 0);
                cache.insert(id.to_string(), Arc::downgrade(&p));
                lock(&self.read).insert(id.to_string(), None);
                Some(p)
            }
            Err(e) => {
                tracing::warn!("picture {id:?}: {e}");
                lock(&self.read).insert(id.to_string(), Some(e.to_string()));
                None
            }
        }
    }

    /// Why kept picture `id` can't be shown, read once to find out; `None` when it
    /// can or when it isn't kept.
    pub fn unreadable(&self, id: &str) -> Option<String> {
        if !self.contains(id) {
            return None;
        }
        if let Some(went) = lock(&self.read).get(id) {
            return went.clone();
        }
        match self.load(id) {
            Some(_) => None,
            None => Some(lock(&self.read).get(id).cloned().flatten().unwrap_or_else(|| "it can't be read".into())),
        }
    }

    /// A new id no picture has.
    fn new_id(&self) -> Result<String, String> {
        for _ in 0..8 {
            let mut bytes = [0u8; 8];
            getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers for a picture id: {e}"))?;
            let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            if !self.contains(&id) {
                return Ok(id);
            }
        }
        Err("no free picture id".into())
    }
}

/// An upload read within `limits`, checked and encoded again.
fn again(bytes: &[u8], limits: &Limits) -> Result<(Picture, Encoded), AddError> {
    let source = picture::sniff(bytes).ok_or(AddError::Picture(PictureError::Unsupported))?;
    let decoded = picture::decode(bytes, limits).map_err(AddError::Picture)?;
    let encoded = picture::encode(&decoded, source).map_err(AddError::Picture)?;
    Ok((decoded, encoded))
}

/// A name as kept: the file name without its folder, no control characters, at
/// most [`MAX_NAME`] characters; "Picture" when nothing is left.
fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let clean: String = base.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let clean = clean.trim();
    if clean.is_empty() { "Picture".into() } else { clean.to_string() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::time::Duration;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("candela-pictures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let p = Picture::still(w, h, [200, 100, 50, 255].repeat((w * h) as usize)).unwrap();
        picture::encode(&p, Format::Png).unwrap().bytes
    }

    fn gif() -> Vec<u8> {
        let frame = |v: u8| ([v, 0, 0, 255].repeat(16), Duration::from_millis(100));
        let a = Picture::animation(4, 4, vec![frame(10), frame(200)]).unwrap();
        picture::encode(&a, Format::Gif).unwrap().bytes
    }

    #[test]
    fn uploads_are_kept_encoded_again_and_listed() {
        let dir = scratch("keep");
        let p = Pictures::new(dir.clone());
        assert!(p.list().is_empty());
        let before = p.generation();
        // A PNG with junk after its end: what is kept is Candela's own file.
        let mut upload = png(30, 20);
        upload.extend_from_slice(b"<script>not a picture</script>");
        let info = p.add("C:\\Users\\me\\Pictures\\logo.png", &upload).unwrap();
        assert!(valid_id(&info.id), "{}", info.id);
        assert_eq!((info.name.as_str(), info.format, info.width, info.height, info.frames), ("logo.png", Format::Png, 30, 20, 1));
        assert!(p.generation() > before);
        let (format, kept) = p.file(&info.id).unwrap();
        assert_eq!(format, Format::Png);
        assert_ne!(kept, upload);
        assert!(!kept.windows(8).any(|w| w == b"<script>"));
        assert_eq!(info.bytes, kept.len() as u64);
        assert!(dir.join(format!("{}.png", info.id)).is_file());
        // An animation stays a GIF.
        let anim = p.add("", &gif()).unwrap();
        assert_eq!((anim.name.as_str(), anim.format, anim.frames, anim.duration_ms), ("Picture", Format::Gif, 2, 200));
        let ids: Vec<String> = p.list().into_iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&info.id) && ids.contains(&anim.id));
        // Decoded once, shared while held.
        let a = p.load(&anim.id).unwrap();
        let b = p.load(&anim.id).unwrap();
        assert!(Arc::ptr_eq(&a, &b) && a.is_animated());
        // Deleted: gone from the list, the folder and the screens' next look.
        let g = p.generation();
        assert!(p.remove(&anim.id).unwrap());
        assert!(!p.remove(&anim.id).unwrap());
        assert!(p.generation() > g);
        assert!(p.get(&anim.id).is_none() && p.load(&anim.id).is_none());
        assert!(!dir.join(format!("{}.gif", anim.id)).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_uploads_and_ids_are_refused() {
        let dir = scratch("bad");
        let p = Pictures::new(dir.clone());
        assert!(matches!(p.add("x", b"not a picture"), Err(AddError::Picture(PictureError::Unsupported))));
        let half = png(8, 8);
        assert!(matches!(p.add("x", &half[..half.len() / 2]), Err(AddError::Picture(PictureError::Invalid(_)))));
        assert!(p.list().is_empty() && !dir.exists(), "nothing written");
        for id in ["", "../config", "0123456789ABCDEF", "0123456789abcde", "0123456789abcdeg"] {
            assert!(!valid_id(id) && p.get(id).is_none() && p.file(id).is_none(), "{id}");
        }
        assert!(valid_id("0123456789abcdef"));
        assert_eq!(clean_name("  a\u{7}b.gif "), "ab.gif");
        assert_eq!(clean_name(&"x".repeat(300)).len(), MAX_NAME);
        assert_eq!(Pictures::dir_for(Path::new("/c/candela/config.json")), Path::new("/c/candela/pictures"));
    }

    /// `gif` made `size` bytes long by a comment before its end, which costs no decoding.
    pub(crate) fn padded(gif: &[u8], size: usize) -> Vec<u8> {
        let (body, end) = gif.split_at(gif.len() - 1);
        let mut out = body.to_vec();
        out.extend_from_slice(&[0x21, 0xfe]);
        let mut n = 1u32;
        while out.len() + 256 + 2 < size {
            out.push(255);
            out.extend((0..255).map(|_| {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (n >> 16) as u8
            }));
        }
        out.push(0);
        out.extend_from_slice(end);
        out
    }

    #[test]
    fn a_kept_file_larger_than_an_upload_may_be_is_still_shown() {
        let dir = scratch("large");
        let p = Pictures::new(dir.clone());
        let large = padded(&gif(), Limits::default().max_bytes + (1 << 20));
        assert!(matches!(p.add("big.gif", &large), Err(AddError::Picture(PictureError::TooLarge(_)))), "uploads keep their limit");
        // A pack's picture is a file Candela wrote.
        let (info, new) = p.add_once("big.gif", &large).unwrap();
        assert!(new && info.frames == 2);
        // Kept as written again with every frame whole: here made large by hand.
        std::fs::write(dir.join(format!("{}.gif", info.id)), &large).unwrap();
        assert!(p.load(&info.id).is_some_and(|a| a.frame_count() == 2));
        assert_eq!(p.unreadable(&info.id), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kept_picture_that_cant_be_read_says_why_until_it_changes() {
        let dir = scratch("unreadable");
        let p = Pictures::new(dir.clone());
        let info = p.add("a.gif", &gif()).unwrap();
        assert_eq!(p.unreadable(&info.id), None);
        assert_eq!(p.unreadable("0123456789abcdef"), None, "not kept: said elsewhere");
        let file = dir.join(format!("{}.gif", info.id));
        std::fs::write(&file, b"GIF89a broken").unwrap();
        // Read fine before: the screens still have it.
        assert_eq!(p.unreadable(&info.id), None);
        let p = Pictures::new(dir.clone());
        assert!(p.unreadable(&info.id).is_some_and(|why| !why.is_empty()));
        // Not read again for every look.
        std::fs::write(&file, gif()).unwrap();
        assert!(p.unreadable(&info.id).is_some());
        assert!(p.remove(&info.id).unwrap());
        assert_eq!(p.unreadable(&info.id), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
