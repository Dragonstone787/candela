//! A package: a signed file ([`crate::signed`]) with a zip of `maker.json` and the
//! files it names.

use crate::drawing::DrawingFile;
use crate::manifest::{Manifest, Product};
use crate::pictures::{self, Picture};
use crate::signed;
use crate::texts::{self, Texts};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

/// The ending of a package's file name.
pub const EXTENSION: &str = ".candela-maker";
/// The largest package.
pub const MAX_SIZE: u64 = 16 << 20;
/// All of its files unpacked.
const MAX_UNPACKED: u64 = 32 << 20;
const MAX_FILES: usize = 256;
/// The largest module.
pub const MAX_MODULE: usize = 2 << 20;

pub const MANIFEST: &str = "maker.json";

/// A package whose signature fits the key in it. Its files stay in memory.
#[derive(Clone, Debug)]
pub struct Package {
    pub manifest: Manifest,
    /// The key that signed it. Whether it is the maker's is for the caller to say.
    pub key: String,
    /// The SHA-256 of the whole file, in hexadecimal.
    pub sha256: String,
    files: BTreeMap<String, Vec<u8>>,
    /// Its texts in other languages, by language.
    texts: BTreeMap<String, Texts>,
}

/// The trusted comment of a package's signature.
pub fn comment(m: &Manifest) -> String {
    format!("candela-maker {} {}", m.maker, m.version)
}

/// The file name of a package: `example-1.4.0.candela-maker`.
pub fn file_name(m: &Manifest) -> String {
    format!("{}-{}{EXTENSION}", m.maker, m.version)
}

/// A file's name in a package: plain, in at most one folder, and of a kind that is
/// used. Nothing is ever written to the disk under it.
fn check_name(name: &str) -> Result<(), String> {
    let part = |p: &str| {
        !p.is_empty() && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    let kinds = [".json", ".wasm", ".md", ".txt", "LICENSE", ".png", ".webp"];
    let parts: Vec<&str> = name.split('/').collect();
    if name.len() <= 80 && parts.len() <= 2 && parts.iter().all(|p| part(p)) && kinds.iter().any(|k| name.ends_with(k)) {
        Ok(())
    } else {
        Err(format!("a package can't hold a file called {:?}", crate::plain(name, 80)))
    }
}

impl Package {
    /// Opens a package's file. The signature is checked before anything else is read.
    pub fn open(file: &[u8]) -> Result<Self, String> {
        if file.len() as u64 > MAX_SIZE {
            return Err(format!("the package is larger than {} MB", MAX_SIZE >> 20));
        }
        let signed = signed::read(file).map_err(|e| format!("the package can't be used: {e}"))?;
        let files = unpack(signed.contents)?;
        let manifest = Manifest::parse(files.get(MANIFEST).ok_or("the package has no maker.json")?)?;
        if signed.comment != comment(&manifest) {
            return Err(format!(
                "the package's signature is for {:?}, not for version {} of {}",
                crate::plain(signed.comment, 80),
                manifest.version,
                manifest.maker
            ));
        }
        let sha256 = Sha256::digest(file).iter().map(|b| format!("{b:02x}")).collect();
        let mut package = Self { manifest, key: signed.key.to_string(), sha256, files, texts: BTreeMap::new() };
        package.check_modules()?;
        package.check_looks()?;
        package.texts = package.read_texts()?;
        Ok(package)
    }

    /// Every picture is one, and those that are named are there, as are the drawings.
    fn check_looks(&self) -> Result<(), String> {
        for (name, data) in self.files.iter().filter(|(name, _)| pictures::is_name(name)) {
            pictures::look(data).map_err(|e| format!("{name}: {e}"))?;
        }
        let there = |who: &str, name: &str| match self.files.get(name) {
            Some(_) => Ok(()),
            None => Err(format!("{who}: {name} isn't in the package")),
        };
        self.manifest.logo.iter().try_for_each(|l| there("logo", l))?;
        for p in &self.manifest.products {
            let who = format!("product {}", p.id);
            let drawing = self.drawing(p)?;
            let named = p.picture.as_deref().into_iter().chain(crate::page::pictures(&p.page));
            named.chain(drawing.as_ref().and_then(|d| d.picture.as_deref())).try_for_each(|f| there(&who, f))?;
        }
        Ok(())
    }

    /// (A file for a language Candela doesn't have is left out: a newer one may.)
    fn read_texts(&self) -> Result<BTreeMap<String, Texts>, String> {
        let files = self.files.iter().filter_map(|(name, data)| Some((texts::language_of(name)?, name, data)));
        files
            .filter(|(language, ..)| texts::LANGUAGES.contains(language))
            .map(|(language, name, data)| Ok((language.to_string(), texts::read(data).map_err(|e| format!("{name}: {e}"))?)))
            .collect()
    }

    /// Its texts in `language`, by the English ones.
    pub fn texts(&self, language: &str) -> Option<&Texts> {
        self.texts.get(language)
    }

    /// Where `product`'s LEDs are, if the package says so.
    pub fn drawing(&self, product: &Product) -> Result<Option<DrawingFile>, String> {
        let Some(name) = &product.drawing else { return Ok(None) };
        let json = self.files.get(name).ok_or_else(|| format!("product {}: {name} isn't in the package", product.id))?;
        DrawingFile::read(json).map(Some).map_err(|e| format!("{name}: {e}"))
    }

    /// The picture `name` and what it is.
    pub fn picture(&self, name: &str) -> Option<(Picture, &[u8])> {
        let data = self.file(name).filter(|_| pictures::is_name(name))?;
        Some((pictures::look(data).ok()?, data))
    }

    /// Where the service serves its picture `name`. Another package has another address, so
    /// a browser may keep it.
    pub fn address(&self, name: &str) -> String {
        format!("/api/makers/{}/files/{name}?v={}", self.manifest.maker, &self.sha256[..12])
    }

    /// Every module the products name is there, and it is one that Candela can run.
    fn check_modules(&self) -> Result<(), String> {
        for p in &self.manifest.products {
            if let Some(name) = &p.module {
                let code = self.files.get(name).ok_or_else(|| format!("product {}: {name} isn't in the package", p.id))?;
                let module = crate::sandbox::Module::new(code).map_err(|e| format!("{name}: {e}"))?;
                if let Some(f) = crate::page::functions(&p.page).find(|f| !module.has(f)) {
                    return Err(format!("product {}: its page needs the function {f} in {name}", p.id));
                }
                if p.update.as_ref().is_some_and(|u| u.drive.is_none()) && !module.has("candela_update") {
                    return Err(format!("product {}: update needs the function candela_update in {name}, or a drive", p.id));
                }
            }
        }
        Ok(())
    }

    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(Vec::as_slice)
    }

    /// The names of its files.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
}

/// The files of the zip `bytes`, within the limits.
fn unpack(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let bad = |e: zip::result::ZipError| format!("the package can't be unpacked: {e}");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(bad)?;
    if zip.len() > MAX_FILES {
        return Err(format!("the package has more than {MAX_FILES} files"));
    }
    let mut files = BTreeMap::new();
    let mut left = MAX_UNPACKED;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(bad)?;
        if f.is_dir() {
            continue;
        }
        let name = f.name().map_err(bad)?.into_owned();
        check_name(&name)?;
        if !f.is_file() {
            return Err(format!("{name} isn't a file"));
        }
        // What it says about its size isn't believed: it is counted while it unpacks.
        let mut data = Vec::new();
        let n = (&mut f).take(left + 1).read_to_end(&mut data).map_err(|e| format!("{name}: {e}"))? as u64;
        left = left.checked_sub(n).ok_or_else(|| format!("the package is larger than {} MB unpacked", MAX_UNPACKED >> 20))?;
        if files.insert(name.clone(), data).is_some() {
            return Err(format!("the package has {name} twice"));
        }
    }
    Ok(files)
}

/// Zips `files` for a package; the same files always give the same bytes, so that
/// anybody can check a build.
pub fn pack(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for (name, data) in files {
        check_name(name)?;
        zip.start_file(name, options).map_err(|e| format!("{name}: {e}"))?;
        zip.write_all(data).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sign::SecretKey;
    use serde_json::{Value, json};

    /// A module that does nothing.
    pub fn idle() -> Vec<u8> {
        wat::parse_str(
            r#"(module (memory (export "memory") 1)
              (func (export "candela_buffer") (param i32) (result i32) i32.const 1024)
              (func (export "candela_open") (param i32) (result i32) i32.const 0)
              (func (export "candela_frame") (param i32) (result i32) i32.const 0))"#,
        )
        .unwrap()
    }

    pub fn files(manifest: &Value) -> BTreeMap<String, Vec<u8>> {
        BTreeMap::from([(MANIFEST.to_string(), manifest.to_string().into_bytes()), ("hub.wasm".to_string(), idle())])
    }

    pub fn seal(key: &SecretKey, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        let m = Manifest::parse(&files[MANIFEST]).unwrap();
        key.seal(&pack(files).unwrap(), &comment(&m)).unwrap()
    }

    #[test]
    fn a_package_opens() {
        let key = SecretKey::new().unwrap();
        let bytes = seal(&key, &files(&crate::manifest::tests::sample()));
        let p = Package::open(&bytes).unwrap();
        assert_eq!((p.manifest.maker.as_str(), p.key.as_str()), ("example", key.public().as_str()));
        assert_eq!(p.names().collect::<Vec<_>>(), ["hub.wasm", "maker.json"]);
        assert_eq!(p.sha256.len(), 64);
        assert_eq!(file_name(&p.manifest), "example-1.0.0.candela-maker");
        assert_eq!(bytes, seal(&key, &files(&crate::manifest::tests::sample())), "made twice, the same bytes");
        let mut bad = bytes.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(Package::open(&bad).unwrap_err().contains("doesn't fit"));
    }

    #[test]
    fn a_signature_is_for_one_version() {
        let key = SecretKey::new().unwrap();
        let zip = pack(&files(&crate::manifest::tests::sample())).unwrap();
        let old = key.seal(&zip, "candela-maker example 2.0.0").unwrap();
        assert!(Package::open(&old).unwrap_err().contains("not for version 1.0.0"));
        let other = key.seal(&zip, "candela-maker other 1.0.0").unwrap();
        assert!(Package::open(&other).is_err());
    }

    #[test]
    fn pictures_drawings_and_texts_are_checked() {
        let key = SecretKey::new().unwrap();
        let mut sample = crate::manifest::tests::sample();
        sample["format"] = json!(crate::manifest::FORMAT_2);
        sample["logo"] = json!("pictures/logo.png");
        sample["products"][0]["picture"] = json!("pictures/hub.png");
        sample["products"][0]["drawing"] = json!("drawings/hub.json");
        let mut f = files(&sample);
        let mut open = |name: &str, data: Vec<u8>| {
            f.insert(name.into(), data);
            Package::open(&seal(&key, &f))
        };
        assert!(open("LICENSE", vec![]).unwrap_err().contains("logo.png"));
        let png = crate::pictures::tests::png(64, 64);
        assert!(open("pictures/logo.png", png.clone()).unwrap_err().contains("hub.json"));
        let drawing = json!({ "size_mm": [10, 10], "picture": "pictures/top.png" });
        assert!(open("drawings/hub.json", drawing.to_string().into_bytes()).unwrap_err().contains("hub.png"));
        open("pictures/hub.png", png.clone()).unwrap_err();
        let p = open("pictures/top.png", png.clone()).unwrap();
        assert_eq!(p.picture("pictures/hub.png").unwrap().0.width, 64);
        assert!(p.picture("maker.json").is_none() && p.picture("pictures/none.png").is_none());
        assert!(p.address("pictures/hub.png").starts_with("/api/makers/example/files/pictures/hub.png?v="));
        assert!(open("pictures/bad.png", b"<svg/>".to_vec()).unwrap_err().contains("bad.png"));
        open("pictures/bad.png", png).unwrap();
        open("texts/xx.json", b"a language Candela hasn't".to_vec()).unwrap();
        assert!(open("texts/de.json", b"[]".to_vec()).unwrap_err().contains("de.json"));
        let p = open("texts/de.json", br#"{ "Pump": "Pumpe" }"#.to_vec()).unwrap();
        assert_eq!(p.texts("de").unwrap()["Pump"], "Pumpe");
        assert!(p.texts("fr").is_none());
    }

    #[test]
    fn what_a_package_lacks_or_has_too_much_of_is_said() {
        let key = SecretKey::new().unwrap();
        let sample = crate::manifest::tests::sample();
        let open = |f: &BTreeMap<String, Vec<u8>>| Package::open(&seal(&key, f)).unwrap_err();
        let mut f = files(&sample);
        f.remove("hub.wasm");
        assert!(open(&f).contains("isn't in the package"));
        f.insert("hub.wasm".into(), b"MZ".to_vec());
        assert!(open(&f).contains("hub.wasm"));
        let mut f = files(&sample);
        f.insert("big.txt".into(), vec![0; MAX_UNPACKED as usize]);
        assert!(open(&f).contains("unpacked"), "a small file that unpacks to a huge one");
        let m = json!({ "maker.json": 1 });
        assert!(Package::open(&key.seal(m.to_string().as_bytes(), "x").unwrap()).unwrap_err().contains("unpacked"));
        for bad in ["../up.txt", "/etc/x.txt", "a/b/c.txt", "run.exe", ".hidden.txt", "C:x.txt", "a\\b.txt", ""] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        for good in ["maker.json", "hub.wasm", "practice/hub_pro.json", "LICENSE", "README.md"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
    }
}
