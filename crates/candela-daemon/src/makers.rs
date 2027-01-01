//! Manufacturers' own packages, from their own repositories.
//!
//! A manufacturer that supports its devices itself publishes signed packages in the
//! releases of its repository (`candela-maker`, `docs/makers/README.md`). The user adds
//! the repository, or a package file, on the Modules page; Candela keeps the package,
//! looks for new versions once a day, and gives the packages that are on to the device
//! search ([`found`]).
//!
//! Who made a package is decided by its key alone:
//! - The key of the package that was added first is kept, and every later version has to
//!   be signed with it. The repository may change hands; without the key nothing new from
//!   it is installed.
//! - Candela's public list ([`fetch::list`], signed with a key of its own) says which
//!   key belongs to which manufacturer, for which USB ids. A package on it is "verified";
//!   one that claims a listed manufacturer's name with another key doesn't run at all. The
//!   list can also withdraw versions.
//! - Everything else is "not verified": it works, but its fans and pumps, and devices
//!   that Candela knows to have some, only with experimental drivers on.
//!
//! The list is fetched afresh before a package is looked at or installed, not only once a
//! day: what it withdrew this morning isn't installed at noon.
//!
//! Versions behave like Candela's own: later, skip, any older version, and an older one
//! stays. A version that may do more than the installed one (other devices, messages,
//! fans: `Manifest::more_than`) is never installed without the user, and one whose
//! modules keep crashing soon after it was installed makes room for the one before.
//!
//! Its list of firmware versions comes with the daily look too ([`firmware`]).
//!
//! On the disk: `<config dir>/makers/`, with `makers.json` and the installed and the
//! previous package of each manufacturer as they were downloaded. Their signatures are
//! checked again whenever they are read; nothing is ever unpacked. `makers.json` is read
//! entry by entry: one that can't be read is left out, the file is copied aside first, and
//! no package is deleted until the next start, so nothing it named is lost.

mod fetch;
pub mod firmware;
pub mod found;
mod pc_power;
pub mod screen;

pub use found::InUse;

use crate::state::{AppState, lock};
use crate::update::choice::{Choices, LATER_S, Later, WentBack};
use crate::update::{Channel, Client, Decide, now_s};
use candela_drivers::rules::DeviceRule;
use candela_games::files;
use candela_maker::manifest::More;
use candela_maker::{Listing, MakersList, Manifest, Package, Version, package, signed};
use fetch::Offer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The folder beside the configuration, and its files.
const DIR: &str = "makers";
const FILE: &str = "makers.json";
const LIST: &str = "list.candela-list";
/// The first look for new versions after the start, and then how often; after a look that
/// failed, and while modules run, how often it is checked whether one gave up.
const FIRST_CHECK: Duration = Duration::from_secs(90);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(3600);
const WATCH: Duration = Duration::from_secs(10);
/// A version that gives up this soon after it was installed makes room for the one before.
const ON_TRIAL_S: u64 = 7 * 24 * 3600;
/// A manufacturer's versions, and the public list, are asked for again after this.
const OFFERS_KEPT: Duration = Duration::from_secs(300);
/// What was looked at can be added this long.
const LOOK_KEPT: Duration = Duration::from_secs(3600);

/// An added manufacturer, as `makers.json` keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Added {
    /// Its id.
    maker: String,
    /// Its name, for when the package can't be read.
    name: String,
    /// `owner/name` on GitHub; `None` for a package that came as a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
    /// The key every version has to be signed with.
    key: String,
    on: bool,
    version: Version,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<Version>,
    /// Seconds since 1970.
    installed_at: u64,
    #[serde(default)]
    choices: Choices,
    /// This version's modules kept crashing, so the one before came back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gave_up: Option<Version>,
    /// What the user decided about new firmware, by product.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    firmware: BTreeMap<String, firmware::Decided>,
    /// Which urgent firmware Windows was given a notification of, by product.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    told: BTreeMap<String, firmware::Told>,
}

#[derive(Default, Serialize, Deserialize)]
struct Store {
    makers: Vec<Added>,
}

/// One manufacturer while the service runs.
struct Item {
    added: Added,
    /// The installed package, or why it can't be read.
    package: Result<Arc<Package>, String>,
    gave_up: Arc<AtomicBool>,
    /// The screens of its open devices.
    screens: screen::Screens,
    /// The versions in its repository, when they were last asked for.
    offers: Option<(Instant, Vec<Offer>)>,
    /// A newer version that wasn't installed by itself, since it may do this more.
    asks: Option<(Version, Vec<More>)>,
    checked_at: Option<u64>,
    /// Why the last look or install failed.
    error: Option<String>,
    /// The manufacturer's firmware versions, if it has a list of them.
    firmware: Option<candela_maker::FirmwareList>,
}

/// A package the user looks at before adding it.
struct Looked {
    at: Instant,
    package: Package,
    bytes: Vec<u8>,
    repository: Option<String>,
}

#[derive(Default)]
struct Kept {
    items: BTreeMap<String, Item>,
    list: Option<MakersList>,
    /// When the list was last asked for successfully.
    list_at: Option<Instant>,
    looked: Option<Looked>,
    /// USB ids plugged in, for the manufacturers on the list that weren't added.
    plugged: Vec<(u16, u16)>,
}

pub struct Makers {
    dir: PathBuf,
    /// GitHub's address; tests have their own.
    pub(crate) api: String,
    /// The key of the public list; tests have their own.
    list_key: String,
    /// One download or install at a time.
    work: Mutex<()>,
    kept: Mutex<Kept>,
    updates: firmware::Updates,
    wake: (Mutex<bool>, Condvar),
    /// `makers.json` couldn't be read whole at the start: no package is deleted this run.
    unsure: bool,
}

/// What Candela knows of a package's maker.
#[derive(Clone, Debug, PartialEq)]
enum Standing {
    Verified,
    Unknown,
    /// It doesn't run, for this reason.
    Refused(String),
}

/// What the list says of a package. `installed`: when the installed package was put
/// in (seconds since 1970), `None` for one that is to be installed now. An entry that
/// ended stops only what comes after it: a package installed by its last day stays
/// verified, unless the list stops or blocks it.
fn standing(list: Option<&MakersList>, m: &Manifest, key: &str, installed: Option<u64>) -> Standing {
    match listing(list, m, key) {
        Listing::Verified => Standing::Verified,
        Listing::Ended(until) if installed.is_some_and(|t| candela_maker::list::installed_by(t, &until)) => {
            Standing::Verified
        }
        Listing::Unknown | Listing::Ended(_) => Standing::Unknown,
        Listing::Refused(why) => Standing::Refused(why),
    }
}

fn listing(list: Option<&MakersList>, m: &Manifest, key: &str) -> Listing {
    let today = time::OffsetDateTime::now_utc().date();
    let today = format!("{:04}-{:02}-{:02}", today.year(), u8::from(today.month()), today.day());
    list.map_or(Listing::Unknown, |l| l.about(m, key, &today))
}

/// The last day of a package's entry once it has passed, for its page ("Verified until").
fn ended(list: Option<&MakersList>, m: &Manifest, key: &str) -> Option<String> {
    match listing(list, m, key) {
        Listing::Ended(until) => Some(until),
        _ => None,
    }
}

impl Item {
    fn new(added: Added, package: Result<Arc<Package>, String>) -> Self {
        Self { added, package, gave_up: Arc::default(), screens: Arc::default(), offers: None, asks: None, checked_at: None, error: None, firmware: None }
    }

    /// The newest version of its repository, when it is newer than the installed one.
    fn newer(&self) -> Option<&Offer> {
        let newest = self.offers.as_ref()?.1.first()?;
        (newest.version > self.added.version).then_some(newest)
    }
}

impl Kept {
    fn item(&mut self, id: &str) -> Result<&mut Item, String> {
        self.items.get_mut(id).ok_or_else(|| format!("no manufacturer {id:?} was added"))
    }
}

impl Makers {
    /// Reads what was added; `config` is the service's configuration file.
    pub fn load(config: &Path) -> Self {
        let dir = config.with_file_name(DIR);
        let mut kept = Kept::default();
        // Debug builds can be tried with a stand-in for GitHub and a list of its own.
        let other = |name: &str| if cfg!(debug_assertions) { std::env::var(name).ok() } else { None };
        let api = other("CANDELA_MAKERS_API").unwrap_or_else(|| crate::update::API.to_string());
        let list_key = other("CANDELA_MAKERS_LIST_KEY").unwrap_or_else(|| fetch::LIST_KEY.trim().to_string());
        match files::read_regular(&dir.join(LIST), candela_maker::list::MAX_SIZE).ok().map(|b| MakersList::open(&b, &list_key)) {
            Some(Ok(list)) => kept.list = Some(list),
            Some(Err(e)) => tracing::warn!("manufacturers: {e:?}"),
            None => {}
        }
        let (store, unsure) = read_store(&dir);
        for added in store {
            let package = read_package(&dir, &added, &added.version).map(Arc::new);
            if let Err(e) = &package {
                tracing::warn!("the package of {:?} can't be used: {e:?}", added.name);
            }
            let firmware = firmware::kept(&dir, &added.maker, &added.key);
            kept.items.insert(added.maker.clone(), Item { firmware, ..Item::new(added, package) });
        }
        let updates = firmware::Updates::load(&dir);
        Self { dir, api, list_key, work: Mutex::default(), kept: Mutex::new(kept), updates, wake: Default::default(), unsure }
    }

    /// The packages the device search uses: those that are on and may run.
    /// `experimental`: experimental drivers are on.
    pub fn in_use(&self, experimental: bool) -> Vec<InUse> {
        let kept = lock(&self.kept);
        let usable = |i: &Item| {
            let package = i.package.as_ref().ok().filter(|_| i.added.on)?;
            let standing = standing(kept.list.as_ref(), &package.manifest, &package.key, Some(i.added.installed_at));
            // (Whatever the list says since: no other driver opens a device in the middle of
            // its update.)
            let updating = self.updating(&i.added.maker);
            (!matches!(standing, Standing::Refused(_)) || updating.is_some()).then(|| InUse {
                package: Arc::clone(package),
                fans: standing == Standing::Verified || experimental,
                gave_up: Arc::clone(&i.gave_up),
                screens: Arc::clone(&i.screens),
                updating,
            })
        };
        kept.items.values().filter_map(usable).collect()
    }

    /// Every installed package, for the emergency service: the safe messages of a device
    /// count whatever became of its package since.
    pub fn for_rescue(&self) -> Vec<InUse> {
        let kept = lock(&self.kept);
        let package = |i: &Item| {
            Some(InUse { package: Arc::clone(i.package.as_ref().ok()?), fans: true, gave_up: Arc::clone(&i.gave_up), screens: Arc::default(), updating: None })
        };
        kept.items.values().filter_map(package).collect()
    }

    /// The packages for the problem report: `Example Lighting 1.0.0 (verified, on)`.
    pub fn said(&self) -> Vec<String> {
        let kept = lock(&self.kept);
        let say = |i: &Item| {
            let how = match i.package.as_ref().map(|p| standing(kept.list.as_ref(), &p.manifest, &p.key, Some(i.added.installed_at))) {
                Ok(Standing::Verified) => "verified",
                Ok(Standing::Unknown) => "not verified",
                Ok(Standing::Refused(_)) => "stopped",
                Err(_) => "unreadable",
            };
            format!("{} {} ({how}, {})", i.added.name, i.added.version, if i.added.on { "on" } else { "off" })
        };
        kept.items.values().map(say).collect()
    }

    /// The newer versions nobody decided about yet, for the website's dot: `Example
    /// Lighting 1.4.0`.
    pub fn waiting(&self) -> Vec<String> {
        let now = now_s();
        let kept = lock(&self.kept);
        let new = |i: &Item| {
            let version = i.newer()?.version.to_string();
            let open = i.added.on && i.added.choices.about(&version, now).is_none();
            open.then(|| format!("{} {version}", i.added.name))
        };
        kept.items.values().filter_map(new).collect()
    }

    /// Which USB ids are plugged in, for the manufacturers on the public list.
    pub fn set_plugged(&self, ids: Vec<(u16, u16)>) {
        lock(&self.kept).plugged = ids;
    }

    fn save(&self, kept: &Kept) -> Result<(), String> {
        let store = Store { makers: kept.items.values().map(|i| i.added.clone()).collect() };
        let path = self.dir.join(FILE);
        serde_json::to_vec_pretty(&store)
            .map_err(std::io::Error::other)
            .and_then(|bytes| files::write(&path, &bytes))
            .map_err(|e| format!("{}: {e}", shown(&path)))
    }

    fn client(&self) -> Client {
        Client::new(&self.api)
    }

    fn wake(&self) {
        *lock(&self.wake.0) = true;
        self.wake.1.notify_all();
    }
}

/// A file of ours in a text the page shows: by its name, as the folder holds the
/// account's name and other computers see these texts too.
fn shown(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// The manufacturers `makers.json` keeps, each entry on its own, and whether something in
/// it couldn't be read; then the file is copied aside as it was.
fn read_store(dir: &Path) -> (Vec<Added>, bool) {
    let path = dir.join(FILE);
    let bytes = match files::read_regular(&path, 4 << 20) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), false),
        Err(e) => {
            tracing::warn!("{} can't be read ({e})", path.display());
            return (Vec::new(), true);
        }
    };
    let entries = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(mut o)) => match o.remove("makers") {
            Some(Value::Array(list)) => Ok(list),
            _ => Err("it has no list of manufacturers".to_string()),
        },
        Ok(_) => Err("it has no list of manufacturers".to_string()),
        Err(e) => Err(e.to_string()),
    };
    let mut bad = Vec::new();
    let mut added = Vec::new();
    match entries {
        Err(e) => bad.push(e),
        Ok(list) => {
            for (n, entry) in list.into_iter().enumerate() {
                // (Ids are parts of file names.)
                let one = serde_json::from_value::<Added>(entry).map_err(|e| e.to_string()).and_then(|a| {
                    candela_maker::manifest::check_id("maker", &a.maker).map(|()| a).map_err(|e| e.to_string())
                });
                match one {
                    Ok(a) => added.push(a),
                    Err(e) => bad.push(format!("entry {}: {e}", n + 1)),
                }
            }
        }
    }
    if bad.is_empty() {
        return (added, false);
    }
    let aside = dir.join(format!("{FILE}.unreadable-{}", now_s()));
    // (The bytes read, through the writer that refuses links: not the file again by name.)
    match files::write(&aside, &bytes) {
        Ok(()) => tracing::warn!("{} is partly unreadable ({bad:?}); left out, copied to {}", path.display(), aside.display()),
        Err(e) => tracing::warn!("{} is partly unreadable ({bad:?}); left out, not copied aside: {e}", path.display()),
    }
    (added, true)
}

fn package_path(dir: &Path, maker: &str, version: &Version) -> PathBuf {
    dir.join(format!("{maker}-{version}{}", package::EXTENSION))
}

/// A kept package, checked as if it had just been downloaded.
fn read_package(dir: &Path, added: &Added, version: &Version) -> Result<Package, String> {
    let path = package_path(dir, &added.maker, version);
    let bytes = files::read_regular(&path, package::MAX_SIZE).map_err(|e| format!("{}: {e}", shown(&path)))?;
    let package = Package::open(&bytes)?;
    fits(&package, added)?;
    if package.manifest.version != *version {
        return Err(format!("the file has version {}", package.manifest.version));
    }
    Ok(package)
}

/// Whether `package` is one of the manufacturer that was added.
fn fits(package: &Package, added: &Added) -> Result<(), String> {
    if package.manifest.maker != added.maker {
        return Err(format!("it is a package of {:?}, not of {:?}", package.manifest.maker, added.maker));
    }
    if package.key != added.key {
        return Err(format!(
            "it is signed with another key ({}) than the one {} has used here so far ({}). It isn't installed. If the \
             manufacturer says that it changed its key, remove its package and add it again.",
            signed::key_number(&package.key),
            added.name,
            signed::key_number(&added.key)
        ));
    }
    Ok(())
}

/// Why a package can't be used here although it is sound: another one drives a device of
/// its already, or the system has it as a disk.
fn in_the_way(m: &Manifest, others: &[InUse]) -> Result<(), String> {
    let disks = candela_lcd::supported_disk_lcds();
    for p in m.products.iter().filter(|p| p.module.is_some()) {
        for u in p.every_usb() {
            let id = (u.vid, u.pid);
            if disks.iter().any(|e| (e.vid, e.pid) == id) {
                return Err(format!("{} ({}): this screen is a disk to the PC, which no package can reach", p.name, u.id()));
            }
            let taken = others.iter().find(|o| o.package.manifest.maker != m.maker && found::takes(std::slice::from_ref(o), id));
            if let Some(o) = taken {
                return Err(format!("{} ({}): the package of {} has this device", p.name, u.id(), o.package.manifest.name));
            }
        }
    }
    Ok(())
}

/// The device rules of the packages' products that Candela's own drivers open.
pub fn rules(makers: &[InUse]) -> Vec<DeviceRule> {
    makers.iter().flat_map(|m| m.package.manifest.rules()).collect()
}

// What the website asks for.

/// Downloads the newest package of a repository for the user to look at.
pub fn look(state: &AppState, text: &str) -> Result<Value, String> {
    let makers = &state.makers;
    let repository = fetch::repository(text)?;
    let beta = lock(&state.config).updates.channel == Channel::Beta;
    let _work = lock(&makers.work);
    let client = makers.client();
    let offers = fetch::offers(&client, &repository, true)?;
    let Some(newest) = offers.iter().find(|o| beta || !o.prerelease) else {
        return Err(if offers.is_empty() {
            format!("{repository} has no package for Candela in its releases")
        } else {
            format!("{repository} has only test versions so far: choose Beta in Settings, Updates to use one")
        });
    };
    let (package, bytes) = fetch::package(&client, newest)?;
    looked(state, package, bytes, Some(repository))
}

/// The same for a package file of the user's.
pub fn look_at_file(state: &AppState, bytes: Vec<u8>) -> Result<Value, String> {
    let package = Package::open(&bytes)?;
    let _work = lock(&state.makers.work);
    looked(state, package, bytes, None)
}

fn looked(state: &AppState, package: Package, bytes: Vec<u8>, repository: Option<String>) -> Result<Value, String> {
    let makers = &state.makers;
    let list_error = recent_list(state).err();
    let experimental = state.overrides.experimental(&lock(&state.config));
    let others = makers.for_rescue();
    let mut kept = lock(&makers.kept);
    in_the_way(&package.manifest, &others)?;
    let standing = standing(kept.list.as_ref(), &package.manifest, &package.key, None);
    if let Standing::Refused(why) = &standing {
        return Err(format!("{}: {why}", package.manifest.name));
    }
    let installed = kept.items.get(&package.manifest.maker);
    if let Some(i) = installed {
        fits(&package, &i.added)?;
    }
    let mut v = about(&package, &standing, experimental);
    v["list_error"] = json!(list_error);
    v["repository"] = json!(repository);
    v["installed"] = json!(installed.map(|i| &i.added.version));
    v["more"] = json!(installed.map(|i| more_than_installed(&package.manifest, i)).unwrap_or_default());
    kept.looked = Some(Looked { at: Instant::now(), package, bytes, repository });
    Ok(v)
}

/// What `new` may do more than the installed version. When that one can't be read, that is
/// everything.
fn more_than_installed(new: &Manifest, installed: &Item) -> Vec<More> {
    match &installed.package {
        Ok(old) => new.more_than(&old.manifest),
        Err(_) => new.more_than(&Manifest { products: Vec::new(), ..new.clone() }),
    }
}

/// Its own translations of what the website says about a package: by language, then by the
/// English text.
fn about_texts(package: &Package) -> Value {
    let m = &package.manifest;
    let products = m.products.iter();
    let said = products.flat_map(|p| p.messages.iter().map(|m| &m.about).chain(p.fans.iter().map(|f| &f.name)).chain(p.screens.iter().map(|s| &s.name)));
    let said: Vec<&String> = said.chain([&m.about]).collect();
    let of = |language: &str| {
        let texts = package.texts(language)?;
        let own: BTreeMap<&String, &String> = said.iter().filter_map(|t| texts.get_key_value(*t)).collect();
        Some((language.to_string(), json!(own)))
    };
    candela_maker::texts::LANGUAGES.into_iter().filter_map(of).collect::<serde_json::Map<_, _>>().into()
}

/// A package for the website.
fn about(package: &Package, standing: &Standing, experimental: bool) -> Value {
    let m = &package.manifest;
    let products: Vec<Value> = m
        .products
        .iter()
        .map(|p| {
            // (A device with two connections has its id twice.)
            let ids: BTreeSet<String> = p.usb.iter().map(|u| u.id().to_string()).collect();
            // Candela's own driver leaves the device to the package.
            let replaces = p.module.is_some() && !found::own_drivers(p).is_empty();
            // Until experimental drivers are on, since nobody vouches for the package.
            let waits = p.module.is_some() && *standing != Standing::Verified && !experimental && found::needs_trust(p);
            json!({
                "id": p.id, "name": p.name, "kind": p.kind, "usb": ids,
                "picture": p.picture.as_deref().map(|f| package.address(f)),
                "like": p.like.and_then(candela_drivers::rules::known_hid).map(|e| format!("{} {}", e.vendor, e.name)),
                "messages": p.messages,
                "fans": p.fans.iter().map(|f| json!({ "name": f.name, "kind": f.kind, "lowest": f.lowest })).collect::<Vec<_>>(),
                "screens": p.screens.iter().map(|s| json!({ "name": s.name, "width": s.width, "height": s.height })).collect::<Vec<_>>(),
                "replaces": replaces && !waits, "waits": waits,
            })
        })
        .collect();
    json!({
        "sha256": package.sha256, "id": m.maker, "name": m.name, "version": m.version, "about": m.about,
        "website": m.website, "support": m.support, "key": signed::key_number(&package.key),
        "verified": *standing == Standing::Verified, "products": products,
        // Anybody can draw a logo: it shows only where somebody vouches for the package.
        "logo": m.logo.as_deref().filter(|_| *standing == Standing::Verified).map(|f| package.address(f)),
        "texts": about_texts(package),
    })
}

/// Picture `name` of `maker`'s package, as its address has it ([`Package::address`]), with
/// its media type. `v` is the beginning of the package's hash: the installed one or the one
/// that is being looked at.
pub fn picture(state: &AppState, maker: &str, name: &str, v: &str) -> Option<(&'static str, Vec<u8>)> {
    let kept = lock(&state.makers.kept);
    let installed = kept.items.get(maker).and_then(|i| i.package.as_ref().ok()).map(Arc::as_ref);
    let looked = kept.looked.as_ref().map(|l| &l.package).filter(|p| p.manifest.maker == maker);
    let package = installed.into_iter().chain(looked).find(|p| v.len() >= 12 && p.sha256.starts_with(v))?;
    package.picture(name).map(|(p, data)| (p.kind, data.to_vec()))
}

/// What the packages in use say in `language`, by the English texts: `packages`, all of
/// each one's by its id, for its devices' own pages; and `devices`, the names of what their
/// connected devices have (zones, settings, readings), for the pages that show them among
/// others. Of those only what no other device says too, so that no package changes the
/// words of another's devices or of Candela's own.
pub fn texts(state: &AppState, language: &str) -> Value {
    let said = said_by_devices(state);
    let on: Vec<Arc<Package>> = {
        let kept = lock(&state.makers.kept);
        let packages = kept.items.values().filter(|i| i.added.on).filter_map(|i| i.package.as_ref().ok());
        packages.filter(|p| !matches!(standing(kept.list.as_ref(), &p.manifest, &p.key, None), Standing::Refused(_))).cloned().collect()
    };
    let mut packages = BTreeMap::new();
    let mut devices = BTreeMap::new();
    for package in &on {
        let Some(texts) = package.texts(language) else { continue };
        let maker = Some(package.manifest.maker.clone());
        for word in said.get(&maker).into_iter().flatten() {
            if said.iter().any(|(of, words)| *of != maker && words.contains(word)) {
                continue;
            }
            if let Some(text) = candela_maker::texts::say(texts, word) {
                devices.insert(word.clone(), text);
            }
        }
        packages.insert(package.manifest.maker.clone(), texts);
    }
    json!({ "devices": devices, "packages": packages })
}

/// Every text the devices and their readings say of themselves, by the package that drives
/// them (`None`: Candela's own drivers and other programs), and the parts of a name with
/// several ("Hub · Fan 1").
fn said_by_devices(state: &AppState) -> BTreeMap<Option<String>, BTreeSet<String>> {
    fn texts(v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::String(s) => out.extend(s.split(" · ").chain([s.as_str()]).map(str::to_string)),
            Value::Array(a) => a.iter().for_each(|v| texts(v, out)),
            Value::Object(o) => o.values().for_each(|v| texts(v, out)),
            _ => {}
        }
    }
    let mut said: BTreeMap<Option<String>, BTreeSet<String>> = BTreeMap::new();
    let mut of_device: BTreeMap<String, String> = BTreeMap::new();
    for d in state.devices.snapshot() {
        let maker = candela_maker::maker_of(&d.info.driver).map(str::to_string);
        if let Some(maker) = &maker {
            of_device.insert(d.info.id.clone(), maker.clone());
        }
        let own = json!([d.info.name, d.zones, d.options, d.setup, d.fan_channels, d.sleep, d.own_effects]);
        texts(&own, said.entry(maker).or_default());
    }
    for (e, _) in lock(&state.sensors).entries.values() {
        // A device's reading is "<the device's id>/<the reading's>".
        let maker = e.reading.id.rsplit_once('/').and_then(|(device, _)| of_device.get(device)).cloned();
        texts(&json!(e.reading.label), said.entry(maker).or_default());
    }
    said
}

/// Adds the package that was looked at (`sha256` names it).
pub fn add(state: &AppState, sha256: &str) -> Result<String, String> {
    let makers = &state.makers;
    let _work = lock(&makers.work);
    let found = lock(&makers.kept).looked.take_if(|l| l.package.sha256 == sha256 && l.at.elapsed() < LOOK_KEPT);
    let Some(l) = found else { return Err("look at the package first".into()) };
    let id = l.package.manifest.maker.clone();
    put(state, l.package, &l.bytes, l.repository, false)?;
    state.rescan();
    if let Err(e) = firmware::look(state, &id) {
        tracing::info!("{id:?}: looking for its firmware: {e:?}");
    }
    makers.wake();
    Ok(id)
}

/// Keeps a package that was checked and makes it the installed one. `fault`: it takes the
/// place of a version whose modules kept crashing.
fn put(state: &AppState, package: Package, bytes: &[u8], repository: Option<String>, fault: bool) -> Result<(), String> {
    let makers = &state.makers;
    let others = makers.for_rescue();
    in_the_way(&package.manifest, &others)?;
    let mut kept = lock(&makers.kept);
    if let Standing::Refused(why) = standing(kept.list.as_ref(), &package.manifest, &package.key, None) {
        return Err(why);
    }
    let m = &package.manifest;
    makers.held(&m.maker)?;
    let before = kept.items.get(&m.maker).map(|i| i.added.clone());
    if let Some(a) = &before {
        fits(&package, a)?;
    }
    let path = package_path(&makers.dir, &m.maker, &m.version);
    files::make_dir(&makers.dir)
        .and_then(|()| files::write(&path, bytes))
        .map_err(|e| format!("{}: {e}", shown(&path)))?;
    // The user took it back: it stays there, whatever else is newer, until it has passed
    // the version that was left.
    let left = before.as_ref().filter(|_| !fault).and_then(|a| {
        let earlier = a.choices.went_back.as_ref().and_then(|w| Version::parse(&w.from));
        earlier.into_iter().chain([a.version.clone()]).max().filter(|v| m.version < *v)
    });
    let went_back = left.map(|v| WentBack { from: v.to_string(), to: m.version.to_string(), auto: false, settings_before: None });
    let added = Added {
        maker: m.maker.clone(),
        name: m.name.clone(),
        repository: repository.or_else(|| before.as_ref().and_then(|a| a.repository.clone())),
        key: package.key.clone(),
        on: before.as_ref().is_none_or(|a| a.on),
        version: m.version.clone(),
        previous: match &before {
            // (The same version again leaves the one before as it is.)
            Some(a) if a.version == m.version => a.previous.clone(),
            Some(a) if !fault => Some(a.version.clone()),
            _ => None,
        },
        installed_at: now_s(),
        choices: Choices { went_back, ..Choices::default() },
        gave_up: before.as_ref().filter(|_| fault).map(|a| a.version.clone()),
        firmware: before.as_ref().map(|a| a.firmware.clone()).unwrap_or_default(),
        told: before.map(|a| a.told).unwrap_or_default(),
    };
    tracing::info!("{:?}: package {:?} installed (key {:?})", added.name, added.version.to_string(), signed::key_number(&added.key));
    let mut item = Item::new(added, Ok(Arc::new(package)));
    if let Some(old) = kept.items.remove(&item.added.maker) {
        (item.offers, item.checked_at, item.firmware) = (old.offers, old.checked_at, old.firmware);
    }
    kept.items.insert(item.added.maker.clone(), item);
    makers.save(&kept)?;
    makers.tidy(&kept);
    Ok(())
}

impl Makers {
    /// Deletes the packages nobody needs any more: only files that have the name of one.
    /// Not in a run that couldn't read `makers.json` whole: a package it named stays.
    fn tidy(&self, kept: &Kept) {
        if self.unsure {
            return;
        }
        let needed: Vec<PathBuf> = kept
            .items
            .values()
            .flat_map(|i| {
                let versions = std::iter::once(&i.added.version).chain(&i.added.previous);
                versions.map(|v| package_path(&self.dir, &i.added.maker, v)).collect::<Vec<_>>()
            })
            .collect();
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        for path in entries.flatten().map(|e| e.path()) {
            let is_package = path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(package::EXTENSION));
            if is_package
                && !needed.contains(&path)
                && let Err(e) = files::remove(&path)
            {
                tracing::debug!("{}: {e}", path.display());
            }
        }
    }
}

/// Switches a manufacturer's package on or off.
pub fn set_on(state: &AppState, id: &str, on: bool) -> Result<(), String> {
    {
        let mut kept = lock(&state.makers.kept);
        let item = kept.item(id)?;
        if item.added.on == on {
            return Ok(());
        }
        state.makers.held(id)?;
        item.added.on = on;
        item.gave_up = Arc::default();
        state.makers.save(&kept)?;
    }
    state.rescan();
    Ok(())
}

/// Removes a manufacturer: its devices go back to their own lighting and fans, or to
/// Candela's own driver.
pub fn remove(state: &AppState, id: &str) -> Result<(), String> {
    let makers = &state.makers;
    let _work = lock(&makers.work);
    makers.held(id)?;
    lock(&makers.kept).item(id)?.added.on = false;
    // First its devices are let go of; its package stays until then, for the emergency
    // service.
    state.rescan();
    let mut kept = lock(&makers.kept);
    kept.items.remove(id);
    makers.save(&kept)?;
    makers.tidy(&kept);
    makers.forget_firmware(id);
    Ok(())
}

/// Asks a repository which versions there are, unless that was done just now.
fn ask(state: &AppState, id: &str, again: bool) -> Result<Vec<Offer>, String> {
    let makers = &state.makers;
    let beta = lock(&state.config).updates.channel == Channel::Beta;
    let repository = {
        let mut kept = lock(&makers.kept);
        let item = kept.item(id)?;
        if let Some((_, offers)) = item.offers.as_ref().filter(|(at, _)| !again && at.elapsed() < OFFERS_KEPT) {
            return Ok(offers.clone());
        }
        item.added.repository.clone().ok_or("this package came as a file: a newer one is added the same way")?
    };
    let asked = fetch::offers(&makers.client(), &repository, beta).map(|mut offers| {
        offers.retain(|o| o.maker == id);
        offers
    });
    let mut kept = lock(&makers.kept);
    let item = kept.item(id)?;
    item.error = asked.as_ref().err().cloned();
    if let Ok(offers) = &asked {
        item.checked_at = Some(now_s());
        item.offers = Some((Instant::now(), offers.clone()));
    }
    asked
}

/// The versions of a manufacturer's package the user can choose from, newest first.
pub fn versions(state: &AppState, id: &str) -> Result<Vec<Value>, String> {
    let offers = ask(state, id, false)?;
    said_if_old(recent_list(state));
    let mut kept = lock(&state.makers.kept);
    let list = kept.list.clone();
    let item = kept.item(id)?;
    let withdrawn = |v: &Version| {
        let entry = list.as_ref()?.makers.iter().find(|e| e.id == id)?;
        entry.blocked.get(v).cloned()
    };
    Ok(offers
        .iter()
        .map(|o| {
            let mut v = json!(o);
            v["installed"] = json!(o.version == item.added.version);
            v["older"] = json!(o.version < item.added.version);
            v["withdrawn"] = json!(withdrawn(&o.version));
            v["gave_up"] = json!(item.added.gave_up.as_ref() == Some(&o.version));
            v
        })
        .collect())
}

/// Looks for a newer version now.
pub fn check(state: &AppState, id: &str) -> Result<(), String> {
    said_if_old(recent_list(state));
    ask(state, id, true)?;
    firmware::look(state, id)
}

/// Installs a version the user picked. Where it may do more than the installed one, that
/// is the answer and nothing is installed, until the user said yes to it (`agreed`).
pub fn install(state: &AppState, id: &str, version: &str, agreed: bool) -> Result<Vec<More>, String> {
    let wanted = Version::parse(version).ok_or_else(|| format!("{version:?} is not a version"))?;
    let _work = lock(&state.makers.work);
    said_if_old(recent_list(state));
    let done = fetched(state, id, &wanted).and_then(|(package, bytes, was_here)| {
        // (The kept file of the version before was agreed to.)
        let more = if agreed || was_here {
            Vec::new()
        } else {
            more_than_installed(&package.manifest, lock(&state.makers.kept).item(id)?)
        };
        if more.is_empty() { put(state, package, &bytes, None, false).map(|()| more) } else { Ok(more) }
    });
    match &done {
        Err(e) => lock(&state.makers.kept).item(id)?.error = Some(e.clone()),
        Ok(more) if more.is_empty() => {
            state.rescan();
        }
        Ok(_) => {}
    }
    done
}

/// A version's package: the kept file of the one before (then the last is true), or a
/// download.
fn fetched(state: &AppState, id: &str, wanted: &Version) -> Result<(Package, Vec<u8>, bool), String> {
    let makers = &state.makers;
    let added = lock(&makers.kept).item(id)?.added.clone();
    if added.previous.as_ref() == Some(wanted)
        && let Ok(package) = read_package(&makers.dir, &added, wanted)
        && let Ok(bytes) = files::read_regular(&package_path(&makers.dir, id, wanted), package::MAX_SIZE)
    {
        return Ok((package, bytes, true));
    }
    let offers = ask(state, id, false)?;
    let offer = offers.iter().find(|o| o.version == *wanted).ok_or_else(|| format!("there is no version {wanted}"))?;
    let (package, bytes) = fetch::package(&makers.client(), offer)?;
    fits(&package, &added)?;
    Ok((package, bytes, false))
}

/// Keeps what the user decided about a newer version.
pub fn decide(state: &AppState, id: &str, version: &str, what: Decide) -> Result<(), String> {
    let mut kept = lock(&state.makers.kept);
    let item = kept.item(id)?;
    if item.newer().is_none_or(|o| o.version.to_string() != version) {
        return Err(format!("{version} is not the version available"));
    }
    let choices = &mut item.added.choices;
    (choices.later, choices.skip) = match what {
        Decide::Later => (Some(Later { version: version.into(), until: now_s() + LATER_S }), None),
        Decide::Skip => (None, Some(version.into())),
        Decide::Offer => (None, None),
    };
    state.makers.save(&kept)
}

/// `GET /api/makers`: the manufacturers that were added, and those of the public list
/// whose devices are plugged in.
pub fn view(state: &AppState) -> Value {
    let experimental = state.overrides.experimental(&lock(&state.config));
    let devices = state.devices.snapshot();
    let kept = lock(&state.makers.kept);
    let now = now_s();
    let makers: Vec<Value> = kept
        .items
        .values()
        .map(|i| {
            let a = &i.added;
            let (mut v, why) = match &i.package {
                Ok(p) => {
                    let s = standing(kept.list.as_ref(), &p.manifest, &p.key, Some(a.installed_at));
                    let why = if let Standing::Refused(why) = &s { Some(why.clone()) } else { None };
                    let fans = p.manifest.products.iter().any(|p| !p.fans.is_empty() || (p.module.is_some() && found::cools(p)));
                    let mut v = about(p, &s, experimental);
                    // Its entry ended, and it stays verified as it was installed before.
                    v["verified_until"] = json!(ended(kept.list.as_ref(), &p.manifest, &p.key).filter(|_| s == Standing::Verified));
                    v["fans_off"] = json!(fans && s != Standing::Verified && !experimental);
                    (v, why)
                }
                Err(e) => {
                    let key = signed::key_number(&a.key);
                    (json!({ "id": a.maker, "name": a.name, "version": a.version, "key": key, "verified": false, "products": [] }), Some(e.clone()))
                }
            };
            let driver = candela_maker::driver(&a.maker);
            let here: Vec<Value> = devices
                .iter()
                .filter(|d| d.info.driver == driver)
                .map(|d| json!({ "id": d.info.id, "name": d.info.name, "kind": d.info.kind }))
                .collect();
            v["on"] = json!(a.on);
            // Why nothing of it runs although it is on.
            v["stopped"] = json!(why);
            v["repository"] = json!(a.repository);
            v["previous"] = json!(a.previous);
            v["installed_at"] = json!(a.installed_at);
            v["devices"] = json!(here);
            v["available"] = json!(i.newer());
            if let (Some(o), Some((asks, more))) = (i.newer(), &i.asks)
                && o.version == *asks
            {
                v["available"]["more"] = json!(more);
            }
            v["choice"] = json!(i.newer().and_then(|o| a.choices.about(&o.version.to_string(), now)));
            v["went_back_from"] = json!(a.choices.went_back.as_ref().map(|w| &w.from));
            v["gave_up"] = json!(a.gave_up);
            v["checked_at"] = json!(i.checked_at);
            v["error"] = json!(i.error);
            v
        })
        .collect();
    let listed: Vec<Value> = kept
        .list
        .iter()
        .flat_map(|l| &l.makers)
        .filter(|e| e.stopped.is_none() && !kept.items.contains_key(&e.id))
        .filter(|e| kept.plugged.iter().any(|&id| e.usb.iter().any(|r| r.holds(id))))
        .map(|e| json!({ "id": e.id, "name": e.name, "website": e.website, "repository": e.repository }))
        .collect();
    json!({ "makers": makers, "listed": listed })
}

// Once a day.

/// Starts the thread that looks for new versions.
pub fn spawn(state: Arc<AppState>) {
    let spawned = std::thread::Builder::new().name("makers".into()).spawn(move || run(&state));
    if let Err(e) = spawned {
        tracing::warn!("manufacturers: cannot start: {e}");
    }
}

fn run(state: &Arc<AppState>) {
    let mut next = Instant::now() + FIRST_CHECK;
    while !state.shutdown.load(Ordering::Relaxed) {
        let modules = !state.makers.in_use(false).is_empty();
        let until = next.saturating_duration_since(Instant::now());
        // (An empty wait would only spin while checks are switched off.)
        let wait = if modules { WATCH } else { until.clamp(WATCH, RETRY) };
        let (asked, wake) = &state.makers.wake;
        let mut asked = lock(asked);
        if !*asked {
            asked = wake.wait_timeout(asked, wait).unwrap_or_else(|e| e.into_inner()).0;
        }
        *asked = false;
        drop(asked);
        if state.shutdown.load(Ordering::Relaxed) {
            break;
        }
        go_back_from_faults(state);
        firmware::settle(state);
        let check = lock(&state.config).updates.check;
        if check && Instant::now() >= next {
            next = Instant::now() + if daily(state) { CHECK_EVERY } else { RETRY };
        }
    }
}

/// The daily look: the public list, then each manufacturer's repository; newer versions
/// are installed where that is wanted. Whether all of it worked.
fn daily(state: &AppState) -> bool {
    let makers = &state.makers;
    let _work = lock(&makers.work);
    let mut well = true;
    let mut changed = false;
    match fresh_list(state) {
        Ok(new) => changed |= new.unwrap_or_default(),
        Err(e) => {
            tracing::debug!("the list of manufacturers: {e:?}");
            well = false;
        }
    }
    let ids: Vec<String> = lock(&makers.kept).items.values().filter(|i| i.added.repository.is_some()).map(|i| i.added.maker.clone()).collect();
    for id in ids {
        if let Err(e) = ask(state, &id, true) {
            tracing::info!("{id:?}: looking for a new version of its package: {e:?}");
            well = false;
            continue;
        }
        if let Err(e) = firmware::look(state, &id) {
            tracing::info!("{id:?}: looking for new firmware: {e:?}");
            well = false;
        }
        match by_itself(state, &id) {
            Ok(installed) => changed |= installed,
            Err(e) => {
                tracing::warn!("{id:?}: its new package wasn't installed: {e:?}");
                if let Ok(i) = lock(&makers.kept).item(&id) {
                    i.error = Some(e);
                }
            }
        }
    }
    if changed {
        state.rescan();
    }
    well
}

/// Fetches the public list unless that was done just now, and has the device search follow
/// it when it is a newer one.
fn recent_list(state: &AppState) -> Result<(), String> {
    if lock(&state.makers.kept).list_at.is_some_and(|at| at.elapsed() < OFFERS_KEPT) {
        return Ok(());
    }
    match fresh_list(state)? {
        Some(true) => {
            state.rescan();
            Ok(())
        }
        Some(false) => Ok(()),
        None => Err("GitHub doesn't have it, or doesn't show it".into()),
    }
}

/// Without a fresh list the one from before counts.
fn said_if_old(list: Result<(), String>) {
    if let Err(e) = list {
        tracing::info!("the list of manufacturers may be old: {e:?}");
    }
}

/// Fetches the public list and has it count when it is newer. Whether it was; `None` when
/// there is none, and never was here.
fn fresh_list(state: &AppState) -> Result<Option<bool>, String> {
    let makers = &state.makers;
    let Some(bytes) = fetch::list(&Client::new(&makers.api))? else {
        let had = lock(&makers.kept).list.is_some();
        return if had { Err("it isn't where it was".into()) } else { Ok(None) };
    };
    let list = MakersList::open(&bytes, &makers.list_key)?;
    let mut kept = lock(&makers.kept);
    // Never back to an older one: that could lack a manufacturer that was stopped.
    let newer = kept.list.as_ref().is_none_or(|l| l.version < list.version);
    if newer {
        kept.list = Some(list);
        // (It counts now, also when it can't be kept for the next start.)
        if let Err(e) = files::make_dir(&makers.dir).and_then(|()| files::write(&makers.dir.join(LIST), &bytes)) {
            tracing::warn!("the list of manufacturers can't be saved: {e}");
        }
    }
    kept.list_at = Some(Instant::now());
    Ok(Some(newer))
}

/// Installs a manufacturer's newer version without asking, if the user has updates
/// installed by themselves, hasn't decided otherwise about this one, and it may do nothing
/// that the installed one may not. Whether it did.
fn by_itself(state: &AppState, id: &str) -> Result<bool, String> {
    if !lock(&state.config).updates.auto_install || !crate::update::quiet_enough(state) {
        return Ok(false);
    }
    let (wanted, old) = {
        let mut kept = lock(&state.makers.kept);
        let item = kept.item(id)?;
        let Some(offer) = item.newer() else { return Ok(false) };
        let choices = &item.added.choices;
        let decided = choices.went_back.is_some()
            || choices.about(&offer.version.to_string(), now_s()).is_some()
            || item.added.gave_up.as_ref() == Some(&offer.version);
        let Ok(package) = &item.package else { return Ok(false) };
        if decided || !item.added.on {
            return Ok(false);
        }
        (offer.version.clone(), Arc::clone(package))
    };
    let (package, bytes, _) = fetched(state, id, &wanted)?;
    let more = package.manifest.more_than(&old.manifest);
    if !more.is_empty() {
        tracing::info!("{:?} {:?} may do more than the installed version: the user decides", old.manifest.name, wanted.to_string());
        lock(&state.makers.kept).item(id)?.asks = Some((wanted, more));
        return Ok(false);
    }
    put(state, package, &bytes, None, false)?;
    Ok(true)
}

/// Brings the version before back where a new one's modules kept crashing.
fn go_back_from_faults(state: &AppState) {
    let faulty: Vec<(String, Version)> = {
        let kept = lock(&state.makers.kept);
        let now = now_s();
        let of = |i: &Item| {
            let a = &i.added;
            let soon = now.saturating_sub(a.installed_at) < ON_TRIAL_S;
            (soon && i.gave_up.load(Ordering::SeqCst)).then(|| Some((a.maker.clone(), a.previous.clone()?))).flatten()
        };
        kept.items.values().filter_map(of).collect()
    };
    for (id, previous) in faulty {
        let _work = lock(&state.makers.work);
        let done = fetched(state, &id, &previous).and_then(|(package, bytes, _)| put(state, package, &bytes, None, true));
        match done {
            Ok(()) => {
                tracing::warn!("{id:?}: the new package's module kept crashing, so version {:?} is back", previous.to_string());
                state.rescan();
            }
            Err(e) => {
                tracing::warn!("{id:?}: version {:?} couldn't be brought back: {e:?}", previous.to_string());
                // Not again and again.
                if let Ok(i) = lock(&state.makers.kept).item(&id) {
                    i.gave_up = Arc::default();
                    i.error = Some(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
