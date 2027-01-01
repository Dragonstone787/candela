//! Letters the screens' font lacks (Cyrillic, Greek, Chinese, Japanese, Korean,
//! Hebrew, Arabic and so on), taken from the fonts the PC already has: Windows'
//! own font folder, the usual folders on Linux (and fontconfig's pick when
//! `fc-match` is there), the Mac's. Nothing is shipped or downloaded.
//!
//! A font file is opened only when a letter it might have appears, at most two
//! at a time, and mapped rather than read, so a 20 MB Chinese font costs the
//! pages actually touched. A file that is too big, cut off or not a font at all is
//! passed over (`ttf-parser` checks every offset and never panics); a letter no
//! font has is remembered, so it is looked for once.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::PathBuilder;

/// Font files bigger than this are passed over (the biggest of Windows' own, the
/// Chinese ones, are about 20 MB; Noto's CJK collections about 20-30).
const MAX_FILE: u64 = 64 << 20;
/// How many font files stay open at a time.
const OPEN_AT_ONCE: usize = 2;
/// How many files one letter may open while it is looked for.
const TRIES_PER_LETTER: usize = 24;
/// How many fonts of one collection file (`.ttc`) are looked at.
const FACES_PER_FILE: u32 = 16;
/// How many letters are remembered as found or missing.
const REMEMBERED: usize = 4096;
/// How many font files a folder walk lists.
const LISTED: usize = 4000;

/// A letter from another font: its outline in ems (1 em = 1.0, y down from the
/// baseline) and how far it moves the pen, in ems.
#[derive(Clone)]
pub(crate) struct Glyph {
    pub path: Option<Arc<tiny_skia::Path>>,
    pub advance: f32,
}

/// The letter `c` from a font on this PC, or `None` when none has it. Looks only
/// once per letter; safe from any thread.
pub(crate) fn glyph(c: char) -> Option<Glyph> {
    static SHARED: OnceLock<Mutex<Fallbacks>> = OnceLock::new();
    let shared = SHARED.get_or_init(|| Mutex::new(Fallbacks::new(Source::System)));
    let mut f = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f.glyph(c)
}

/// Where the font files come from.
pub(crate) enum Source {
    /// This PC's font folders, listed when first needed.
    System,
    /// These files, in this order (for tests).
    #[cfg_attr(not(test), allow(dead_code))]
    Files(Vec<PathBuf>),
}

pub(crate) struct Fallbacks {
    source: Source,
    /// The files to look in, listed once (`None` until a letter is missing).
    files: Option<Vec<PathBuf>>,
    /// Asked of fontconfig already, by script.
    asked: HashMap<Script, Option<PathBuf>>,
    /// Open files, the one used last first.
    open: Vec<Open>,
    /// Files that aren't fonts (or are too big), not to be opened again.
    bad: HashSet<PathBuf>,
    /// Letters looked for: what was found, `None` for none.
    known: HashMap<char, Option<Glyph>>,
}

impl Fallbacks {
    pub(crate) fn new(source: Source) -> Self {
        Self { source, files: None, asked: HashMap::new(), open: Vec::new(), bad: HashSet::new(), known: HashMap::new() }
    }

    /// How many files are open now.
    #[cfg(test)]
    pub(crate) fn open_files(&self) -> usize {
        self.open.len()
    }

    pub(crate) fn glyph(&mut self, c: char) -> Option<Glyph> {
        if let Some(g) = self.known.get(&c) {
            return g.clone();
        }
        let found = self.find(c);
        if self.known.len() >= REMEMBERED {
            self.known.clear();
        }
        self.known.insert(c, found.clone());
        found
    }

    fn find(&mut self, c: char) -> Option<Glyph> {
        // The open files first, the one used last first.
        if let Some(i) = self.open.iter().position(|o| o.face_with(c).is_some()) {
            let o = self.open.remove(i);
            let g = o.glyph(c);
            self.open.insert(0, o);
            return g;
        }
        let script = Script::of(c);
        let mut tries = 0;
        for file in self.candidates(script, c) {
            if tries >= TRIES_PER_LETTER {
                break;
            }
            if self.bad.contains(&file) || self.open.iter().any(|o| o.file == file) {
                continue;
            }
            tries += 1;
            let Some(o) = Open::new(&file, c) else {
                self.bad.insert(file);
                continue;
            };
            if o.face_with(c).is_none() {
                continue;
            }
            let g = o.glyph(c);
            self.open.insert(0, o);
            self.open.truncate(OPEN_AT_ONCE);
            return g;
        }
        None
    }

    /// The files to look in for `c`, the likeliest first.
    fn candidates(&mut self, script: Script, c: char) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if matches!(self.source, Source::System)
            && let Some(f) = self.asked.entry(script).or_insert_with(|| fontconfig(c)).clone()
        {
            out.push(f);
        }
        let files = self.files.get_or_insert_with(|| match &self.source {
            Source::System => system_files(),
            Source::Files(f) => f.clone(),
        });
        let mut ranked: Vec<(usize, &PathBuf)> = files.iter().map(|f| (rank(f, script), f)).collect();
        // Stable: equal ranks keep the folders' order.
        ranked.sort_by_key(|(r, _)| *r);
        out.extend(ranked.into_iter().map(|(_, f)| f.clone()));
        out
    }
}

/// Groups of letters whose fonts are looked for together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Script {
    Han,
    Kana,
    Hangul,
    Hebrew,
    Arabic,
    Thai,
    Indic,
    /// Cyrillic, Greek, more Latin, Armenian, Georgian, symbols.
    Other,
}

impl Script {
    fn of(c: char) -> Self {
        match c as u32 {
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Script::Kana,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => Script::Hangul,
            0x2E80..=0x2FFF | 0x3000..=0x303F | 0x3190..=0x31EF | 0x3200..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF65 | 0xFFE0..=0xFFEF | 0x20000..=0x3FFFF => Script::Han,
            0x0590..=0x05FF | 0xFB1D..=0xFB4F => Script::Hebrew,
            0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => Script::Arabic,
            0x0E00..=0x0E7F => Script::Thai,
            0x0900..=0x0DFF => Script::Indic,
            _ => Script::Other,
        }
    }

    /// Parts of file names of fonts that have these letters, the best first. On
    /// Windows the bold or semibold file comes before the regular one, as the
    /// screens' own font is semibold.
    fn names(self) -> &'static [&'static str] {
        match self {
            // Windows, then Linux, then the Mac.
            Script::Han => &[
                "msyhbd.ttc", "msyh.ttc", "msjh.ttc", "simsun.ttc", "yugothb.ttc", "yugothm.ttc", "msgothic.ttc", "malgunbd.ttf",
                "malgun.ttf", "notosanscjk-regular",
                "notosanscjksc-regular", "notosanssc-regular", "sourcehansans", "wqy-microhei", "wqy-zenhei", "droidsansfallback",
                "notosanscjk", "pingfang", "hiragino",
            ],
            Script::Kana => &[
                "yugothb.ttc", "yugothm.ttc", "meiryob.ttc", "meiryo.ttc", "msgothic.ttc", "msyhbd.ttc", "msyh.ttc",
                "notosanscjk-regular", "notosanscjkjp-regular",
                "notosansjp-regular", "sourcehansans", "takaogothic", "ipagp", "droidsansfallback", "notosanscjk", "hiragino",
            ],
            Script::Hangul => &[
                "malgunbd.ttf", "malgun.ttf", "gulim.ttc", "notosanscjk-regular", "notosanscjkkr-regular", "notosanskr-regular", "nanumgothic.ttf",
                "undotum", "sourcehansans", "notosanscjk", "applesdgothicneo",
            ],
            Script::Hebrew => &["seguisb.ttf", "segoeui.ttf", "arial.ttf", "notosanshebrew-regular", "dejavusans.ttf", "freesans", "arialhb"],
            Script::Arabic => &[
                "seguisb.ttf", "segoeui.ttf", "arial.ttf", "tahoma.ttf", "notosansarabic-regular", "notonaskharabic-regular", "dejavusans.ttf",
                "freesans", "geezapro",
            ],
            Script::Thai => &["leelawui.ttf", "tahoma.ttf", "notosansthai-regular", "loma", "garuda", "thonburi"],
            Script::Indic => &["nirmala", "notosansdevanagari-regular", "notosans", "lohit", "kohinoor"],
            Script::Other => &[
                "seguisb.ttf", "segoeui.ttf", "arial.ttf", "seguisym.ttf", "notosans-regular", "dejavusans.ttf", "liberationsans-regular",
                "freesans", "helvetica", "arial unicode",
            ],
        }
    }
}

/// How likely `file` has letters of `script`: lower is likelier. Names the
/// script's list names come first, then plain sans faces, then the rest.
fn rank(file: &Path, script: Script) -> usize {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    if let Some(i) = script.names().iter().position(|n| name.contains(n)) {
        return i;
    }
    let mut r = 100;
    for (part, worse) in [
        ("bold", 20), ("italic", 20), ("oblique", 20), ("light", 10), ("thin", 10), ("black", 10), ("mono", 15),
        ("serif", 5), ("condensed", 5), ("emoji", 30), ("symbol", 30),
    ] {
        if name.contains(part) {
            r += worse;
        }
    }
    r
}

/// The font files in this PC's font folders.
fn system_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in font_folders() {
        walk(&dir, 0, &mut out);
    }
    out
}

fn font_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(windows) {
        let windows = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR")).map(PathBuf::from);
        dirs.push(windows.unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
        }
    } else if cfg!(target_os = "macos") {
        dirs.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
        dirs.extend(home.map(|h| h.join("Library/Fonts")));
    } else {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(".local/share")));
        dirs.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        dirs.extend(data.map(|d| d.join("fonts")));
        dirs.extend(home.map(|h| h.join(".fonts")));
    }
    dirs
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= LISTED {
            return;
        }
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() && depth < 5 {
            walk(&path, depth + 1, out);
        } else if (kind.is_file() || kind.is_symlink()) && is_font_name(&path) {
            out.push(path);
        }
    }
}

fn is_font_name(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["ttf", "otf", "ttc", "otc"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// fontconfig's pick of a font with `c`, when `fc-match` is there (Linux; no
/// library linked). Waits at most a second.
fn fontconfig(c: char) -> Option<PathBuf> {
    if cfg!(any(windows, target_os = "macos")) {
        return None;
    }
    use std::process::{Command, Stdio};
    let mut child = Command::new("fc-match")
        .args(["--format=%{file}", &format!("sans:charset={:x}", c as u32)])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < std::time::Duration::from_secs(1) => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut text).ok()?;
    let path = PathBuf::from(text.trim());
    (path.is_absolute() && is_font_name(&path)).then_some(path)
}

/// An open font file: mapped, with its fonts parsed.
struct Open {
    file: PathBuf,
    // Declared before `map`: the faces borrow it and go first.
    faces: Vec<ttf_parser::Face<'static>>,
    #[allow(dead_code)]
    map: Mapped,
}

impl Open {
    /// Opens `file` if it is a font (or a collection) of an acceptable size.
    /// `c` picks which of a big collection's fonts are kept.
    fn new(file: &Path, c: char) -> Option<Self> {
        let f = std::fs::File::open(file).ok()?;
        let len = f.metadata().ok()?.len();
        if !(12..=MAX_FILE).contains(&len) {
            return None;
        }
        let map = Mapped::new(&f, usize::try_from(len).ok()?)?;
        // SAFETY: the bytes stay mapped as long as `map` lives, and `faces`, which
        // borrows them, is dropped before it (field order); the slice never leaves
        // this struct.
        let data: &'static [u8] = unsafe { std::slice::from_raw_parts(map.bytes().as_ptr(), map.bytes().len()) };
        // A collection's header lists where each of its fonts starts: it must fit
        // in the file (a made-up count trips one of the parser's own checks).
        let listed = ttf_parser::fonts_in_collection(data);
        if listed.is_some_and(|n| 12 + 4 * u64::from(n) > len) {
            return None;
        }
        let count = listed.unwrap_or(1).min(FACES_PER_FILE);
        let mut faces: Vec<_> = (0..count).filter_map(|i| unbroken(|| ttf_parser::Face::parse(data, i).ok())).collect();
        if faces.is_empty() {
            return None;
        }
        // Of a collection, the font with this letter first.
        if let Some(i) = faces.iter().position(|f| f.glyph_index(c).is_some()) {
            faces.swap(0, i);
        }
        Some(Self { file: file.to_path_buf(), faces, map })
    }

    fn face_with(&self, c: char) -> Option<&ttf_parser::Face<'static>> {
        self.faces.iter().find(|f| f.glyph_index(c).is_some())
    }

    fn glyph(&self, c: char) -> Option<Glyph> {
        let face = self.face_with(c)?;
        let g = face.glyph_index(c)?;
        let em = f32::from(face.units_per_em().max(16));
        let advance = f32::from(face.glyph_hor_advance(g).unwrap_or(0)) / em;
        let path = unbroken(|| {
            let mut sink = Sink(PathBuilder::new(), 1.0 / em);
            face.outline_glyph(g, &mut sink).and_then(|_| sink.0.finish())
        });
        let path = path.filter(|p| {
            // A sane letter stays within a few ems of where it is drawn.
            let b = p.bounds();
            b.left() > -4.0 && b.right() < 8.0 && b.top() > -4.0 && b.bottom() < 4.0
        });
        if path.is_none() && advance <= 0.0 {
            return None;
        }
        Some(Glyph { path: path.map(Arc::new), advance: advance.clamp(0.0, 4.0) })
    }
}

/// What `f` gives, or `None` if it panics: the parser checks offsets and returns
/// nothing on a broken font, but a font file is anybody's, so a slip in it costs
/// a letter, never the service.
fn unbroken<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten()
}

/// Builds an outline in ems with y down.
struct Sink(PathBuilder, f32);

impl ttf_parser::OutlineBuilder for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x * self.1, -y * self.1);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x * self.1, -y * self.1);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1 * self.1, -y1 * self.1, x * self.1, -y * self.1);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let k = self.1;
        self.0.cubic_to(x1 * k, -y1 * k, x2 * k, -y2 * k, x * k, -y * k);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// A file mapped read-only into memory: only the pages read are loaded, and the
/// system may drop them again.
#[cfg(unix)]
struct Mapped {
    ptr: *mut libc::c_void,
    len: usize,
}

#[cfg(unix)]
impl Mapped {
    fn new(file: &std::fs::File, len: usize) -> Option<Self> {
        use std::os::fd::AsRawFd;
        // SAFETY: a private read-only mapping of an open file, of its length; checked
        // for failure, unmapped once in `Drop`.
        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        (ptr != libc::MAP_FAILED && !ptr.is_null()).then_some(Self { ptr, len })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `len` bytes at `ptr` are mapped readable until `Drop`.
        unsafe { std::slice::from_raw_parts(self.ptr.cast::<u8>(), self.len) }
    }
}

#[cfg(unix)]
impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: mapped by `new` with this length, unmapped once.
        unsafe { libc::munmap(self.ptr, self.len) };
    }
}

#[cfg(windows)]
struct Mapped {
    view: windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

#[cfg(windows)]
impl Mapped {
    fn new(file: &std::fs::File, len: usize) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY};
        // SAFETY: plain Win32 calls on an open file; the section handle is closed
        // right away (the view keeps it), the view is unmapped once in `Drop`.
        unsafe {
            let section = CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
            if section.is_null() {
                return None;
            }
            let view = MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0);
            CloseHandle(section);
            (!view.Value.is_null()).then_some(Self { view, len })
        }
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the whole file (`len` bytes) is mapped readable until `Drop`.
        unsafe { std::slice::from_raw_parts(self.view.Value.cast::<u8>(), self.len) }
    }
}

#[cfg(windows)]
impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: mapped by `new`, unmapped once.
        unsafe { windows_sys::Win32::System::Memory::UnmapViewOfFile(self.view) };
    }
}

// SAFETY: the mapping is read-only and owned by one `Open`; reading it from
// another thread is fine.
#[cfg(any(unix, windows))]
unsafe impl Send for Mapped {}

/// Elsewhere the file is read.
#[cfg(not(any(unix, windows)))]
struct Mapped(Vec<u8>);

#[cfg(not(any(unix, windows)))]
impl Mapped {
    fn new(file: &std::fs::File, len: usize) -> Option<Self> {
        let mut v = Vec::with_capacity(len);
        std::io::Read::read_to_end(&mut std::io::Read::take(file, len as u64), &mut v).ok()?;
        Some(Self(v))
    }

    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, removed when dropped.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("candela-fonts-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_letter_comes_from_the_first_file_that_has_it_and_at_most_two_stay_open() {
        let dir = Folder::new("first");
        let font = crate::render::text::FONT_DATA;
        let files: Vec<PathBuf> = (0..4).map(|i| dir.file(&format!("barlow{i}.ttf"), font)).collect();
        let mut f = Fallbacks::new(Source::Files(files));
        let a = f.glyph('A').expect("Barlow has A");
        assert!(a.path.is_some() && (0.4..0.8).contains(&a.advance), "advance {}", a.advance);
        assert_eq!(f.open_files(), 1);
        // A letter Barlow lacks: every file is tried, at most two stay open.
        assert!(f.glyph('Ж').is_none());
        assert!(f.open_files() <= OPEN_AT_ONCE);
        // Remembered: no file is opened again for it.
        assert!(f.known.contains_key(&'Ж'));
    }

    #[test]
    fn broken_cut_off_and_random_files_are_passed_over_without_a_panic() {
        let dir = Folder::new("broken");
        let font = crate::render::text::FONT_DATA;
        let mut files = Vec::new();
        // Cut off anywhere: in the table directory, in the tables, in the outlines.
        for (i, len) in [0, 4, 11, 12, 40, 200, 1000, 5000, 20_000, 50_000, 80_000, font.len() - 1].into_iter().enumerate() {
            files.push(dir.file(&format!("cut{i}.ttf"), &font[..len]));
        }
        // Random bytes, and random bytes behind a real font's first kilobyte.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut random = |n: usize| {
            (0..n)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    seed as u8
                })
                .collect::<Vec<u8>>()
        };
        for i in 0..8 {
            files.push(dir.file(&format!("random{i}.ttf"), &random(64 + i * 4000)));
            let mut head = font[..1024].to_vec();
            head.extend(random(30_000));
            files.push(dir.file(&format!("head{i}.otf"), &head));
        }
        // A collection header that promises more fonts than there are.
        let mut ttc = b"ttcf\x00\x01\x00\x00\xff\xff\xff\xff".to_vec();
        ttc.extend(random(500));
        files.push(dir.file("many.ttc", &ttc));
        // A folder that looks like a font, and a file that isn't there.
        std::fs::create_dir_all(dir.0.join("folder.ttf")).unwrap();
        files.push(dir.0.join("folder.ttf"));
        files.push(dir.0.join("gone.ttf"));
        let mut f = Fallbacks::new(Source::Files(files.clone()));
        for c in ['A', 'Ж', '中', 'ש', '\u{10fffd}'] {
            if let Some(g) = f.glyph(c) {
                assert!(g.advance.is_finite() && (0.0..=4.0).contains(&g.advance));
            }
        }
        // Each cut-off font opened on its own, its outlines read as far as they go.
        for file in &files {
            if let Some(o) = Open::new(file, 'A') {
                for c in ['A', 'g', '8', '€'] {
                    let _ = o.glyph(c);
                }
            }
        }
    }

    #[test]
    fn scripts_look_in_their_own_fonts_first() {
        assert_eq!(Script::of('中'), Script::Han);
        assert_eq!(Script::of('か'), Script::Kana);
        assert_eq!(Script::of('한'), Script::Hangul);
        assert_eq!(Script::of('ש'), Script::Hebrew);
        assert_eq!(Script::of('م'), Script::Arabic);
        assert_eq!(Script::of('Ж'), Script::Other);
        let at = |name: &str, s| rank(Path::new(name), s);
        assert!(at(r"C:\Windows\Fonts\msyh.ttc", Script::Han) < at(r"C:\Windows\Fonts\arial.ttf", Script::Han));
        assert!(at("/usr/share/fonts/noto/NotoSansCJK-Regular.ttc", Script::Kana) < at("/usr/share/fonts/x/Other.ttf", Script::Kana));
        assert!(at("/f/DejaVuSans.ttf", Script::Other) < at("/f/DejaVuSans-Bold.ttf", Script::Other));
        assert!(at("/f/Some-Regular.ttf", Script::Other) < at("/f/Some-BoldItalic.ttf", Script::Other));
        // Windows' semibold and bold files before the regular ones, as the
        // screens' own font is semibold.
        for (heavy, regular, s) in [
            ("seguisb.ttf", "segoeui.ttf", Script::Other),
            ("seguisb.ttf", "segoeui.ttf", Script::Hebrew),
            ("seguisb.ttf", "segoeui.ttf", Script::Arabic),
            ("msyhbd.ttc", "msyh.ttc", Script::Han),
            ("malgunbd.ttf", "malgun.ttf", Script::Hangul),
            ("YuGothB.ttc", "yugothm.ttc", Script::Kana),
            ("meiryob.ttc", "meiryo.ttc", Script::Kana),
        ] {
            assert!(at(&format!(r"C:\Windows\Fonts\{heavy}"), s) < at(&format!(r"C:\Windows\Fonts\{regular}"), s), "{heavy}");
        }
    }
}
