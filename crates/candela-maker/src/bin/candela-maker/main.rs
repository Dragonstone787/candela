//! The kit for manufacturers: makes, checks, tries and signs a package. See
//! `docs/makers/README.md`.

mod dev;
mod project;

use candela_core::page::Item;
use candela_core::{Device, DeviceError, DeviceResult, Rgb};
use candela_drivers::Interface;
use candela_drivers::hid_util::{self, HidIo};
use candela_lcd::Frame;
use candela_maker::device::{Found, MakerScreen};
use candela_maker::firmware::{FORMAT, FirmwareList, TAG, file_name, hash};
use candela_maker::manifest::By;
use candela_maker::practice::{self, Practice};
use candela_maker::screen::Encoder;
use candela_maker::sign::SecretKey;
use candela_maker::{Connection, MakerDevice, MakersList, Manifest, Package, Product, folder, package, signed, texts, wire};
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const HELP: &str = "\
candela-maker: packages with a manufacturer's own devices for Candela

Begin:
  candela-maker new <folder> <id> <company> <product> <usb>
                                       a project to start from, for example
                                       new acme-hub acme \"Acme Lighting\" \"Acme Hub\" 1209:0001
  candela-maker library <folder>       put this kit's candela-sdk into a project

While you write:
  candela-maker build <folder>         build the modules (needs Rust)
  candela-maker check <folder>         look for mistakes in maker.json and its files
  candela-maker try <folder>           run the modules on a practice device
  candela-maker try <folder> --device  run them on the real ones that are connected
  candela-maker dev <folder>           show it in Candela, again after every change
                                       [--candela <program>] [--port <number>]

Publish:
  candela-maker key <file>             make a signing key (once; keep a copy offline)
  candela-maker pack <folder> <key>    check, pack and sign: <maker>-<version>.candela-maker
  candela-maker show <package>         what a package is, and which key signed it
  candela-maker firmware <folder> <key>
                                       check and sign the list of firmware versions:
                                       firmware/firmware.json, with the files beside it

With a key in minisign or in a hardware module instead:
  candela-maker zip <folder>                       the unsigned contents, and what to sign
  candela-maker join <zip> <minisig> <public key>  the package from its three parts

For whoever keeps the list of manufacturers:
  candela-maker list <list.json> <key>             check and sign it: makers.candela-list

The folder holds maker.json, the .wasm files it names, and practice/<product>.json for
the practice device.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["new", folder, maker, company, product, usb] => project::new(Path::new(folder), maker, company, product, usb),
        ["library", folder] => project::library(Path::new(folder)),
        ["build", folder] => project::build(Path::new(folder)),
        ["dev", ref rest @ ..] if !rest.is_empty() => dev::dev(rest),
        ["key", file] => key(Path::new(file)),
        ["check", folder] => check(Path::new(folder)).map(|p| say(&p)),
        ["try", folder] => try_it(Path::new(folder), false),
        ["try", folder, "--device"] => try_it(Path::new(folder), true),
        ["pack", folder, key] => pack(Path::new(folder), Path::new(key)),
        ["show", file] => read(Path::new(file)).and_then(|b| Package::open(&b)).map(|p| {
            say(&p);
            println!("Signed with key {} ({})", signed::key_number(&p.key), p.key);
        }),
        ["zip", folder] => zip(Path::new(folder)),
        ["join", zip, sig, key] => join(Path::new(zip), Path::new(sig), key),
        ["firmware", folder, key] => firmware(Path::new(folder), Path::new(key)),
        ["list", file, key] => list(Path::new(file), Path::new(key)),
        _ => {
            print!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes a secret key for this user alone, and never over one that exists: without it no
/// installed package gets an update.
fn write_key(file: &Path, key: &SecretKey) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(file)
        .and_then(|mut f| f.write_all(key.to_file().as_bytes()))
        .map_err(|e| format!("{}: {e}", file.display()))
}

fn key(file: &Path) -> Result<(), String> {
    let key = SecretKey::new()?;
    write_key(file, &key)?;
    println!("The secret key is in {}. Keep a copy offline: without it, PCs that have your", file.display());
    println!("package never take another version of it. Never publish it.\n");
    println!("Your public key: {}", key.public());
    println!("Its number:      {}", signed::key_number(&key.public()));
    Ok(())
}

/// The folder's package, checked as Candela checks it, signed with a key for this once.
fn check(folder: &Path) -> Result<Package, String> {
    let files = folder::files(folder)?;
    let m = Manifest::parse(&files[package::MANIFEST])?;
    let package = Package::open(&SecretKey::new()?.seal(&package::pack(&files)?, &package::comment(&m))?)?;
    for p in &m.products {
        Practice::new(package.file(&practice::file_name(&p.id))).map_err(|e| format!("product {}: {e}", p.id))?;
    }
    Ok(package)
}

fn say(p: &Package) {
    let m = &p.manifest;
    println!("{} {} ({})", m.name, m.version, m.maker);
    for p in &m.products {
        let ids: Vec<String> = p.usb.iter().map(|u| u.id().to_string()).collect();
        let how = match (&p.module, p.like) {
            (Some(module), _) => format!("{module}, {} kinds of message", p.messages.len()),
            (None, Some(like)) => format!("like {like}"),
            (None, None) => String::new(),
        };
        let stored = p.messages.iter().filter(|m| m.stores).count();
        println!("  {} [{}]: {how}{}", p.name, ids.join(", "), if stored > 0 { format!(", {stored} stored") } else { String::new() });
        for f in &p.fans {
            println!("    {} (at least {} %)", f.name, f.lowest);
        }
        for s in &p.screens {
            println!("    {}: {} x {}, up to {} pictures a second", s.name, s.width, s.height, s.fps);
        }
    }
}

const PRACTICE: &str = "practice";

/// What a device is tried through: it, and the messages it got.
type Tried<'a> = (&'a Product, Found, Connection, Got);
type Got = Arc<Mutex<VecDeque<Vec<u8>>>>;

/// The practice device of every product with a module.
fn practice_devices(package: &Package) -> Result<Vec<Tried<'_>>, String> {
    let products = package.manifest.products.iter().filter(|p| p.module.is_some());
    products
        .map(|p| {
            let io = Practice::new(package.file(&practice::file_name(&p.id)))?;
            let (got, u) = (io.got.clone(), &p.usb[0]);
            let found = Found { id: PRACTICE.into(), location: PRACTICE.into(), vid: u.vid, pid: u.pid, ..Default::default() };
            Ok((p, found, io.into(), got))
        })
        .collect()
}

/// The package's devices that are connected to this PC.
fn real_devices(package: &Package) -> Result<Vec<Tried<'_>>, String> {
    let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
    let infos: Vec<_> = api.device_list().collect();
    let listed: Vec<_> = infos.iter().map(|i| (i.path().to_string_lossy().into_owned(), Interface::of(i))).collect();
    let found = |location: String, serial, (vid, pid)| Found { id: "device".into(), location, serial, vid, pid, ..Default::default() };
    let mut keys = BTreeSet::new();
    let mut out = Vec::new();
    for (at, p) in package.manifest.driven(&listed) {
        let info = infos[at];
        if keys.insert(hid_util::physical_key(info)) {
            let (io, got) = heard(wire::connect(&api, info, p, false)?);
            let ids = (info.vendor_id(), info.product_id());
            out.push((p, found(listed[at].0.clone(), wire::serial(info), ids), io, got));
        }
    }
    // Those without HID.
    let hid = |p: &Product, ids| p.usb.iter().any(|u| u.by == By::Hid && (u.vid, u.pid) == ids);
    let raw = || package.manifest.by_wire(false).filter(|(p, u)| !hid(p, (u.vid, u.pid)));
    for place in wire::places(raw().map(|(_, u)| u)) {
        let Some((p, u)) = raw().find(|(_, u)| place.fits(u)) else { continue };
        let (io, got) = heard(Connection::new(None, Some(place.open(u)?)));
        out.push((p, found(place.path, place.serial, place.ids), io, got));
    }
    if out.is_empty() {
        return Err("none of the package's devices is connected".into());
    }
    Ok(out)
}

/// The same connection, and the last messages that go out on it.
fn heard(io: Connection) -> (Connection, Got) {
    let got = Got::default();
    let io = io.around(|io| Box::new(Heard { io, got: Arc::clone(&got) }));
    (io, got)
}

/// A real device that keeps the last messages it got, to print them.
struct Heard {
    io: Box<dyn HidIo>,
    got: Got,
}

impl Heard {
    fn heard(&self, data: &[u8]) {
        let mut got = self.got.lock().unwrap_or_else(|e| e.into_inner());
        got.push_back(data.to_vec());
        if got.len() > practice::KEPT {
            got.pop_front();
        }
    }
}

impl HidIo for Heard {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.heard(data);
        self.io.write(data)
    }
    fn write_within(&mut self, data: &[u8], limit: std::time::Duration) -> DeviceResult<usize> {
        self.heard(data);
        self.io.write_within(data, limit)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.heard(data);
        self.io.send_feature_report(data)
    }
    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.heard(data);
        self.io.send_output_report(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_input_report(buf)
    }
    fn get_input_report_within(&mut self, buf: &mut [u8], timeout: std::time::Duration) -> DeviceResult<usize> {
        self.io.get_input_report_within(buf, timeout)
    }
    fn feature_report_len(&mut self) -> Option<usize> {
        self.io.feature_report_len()
    }
}

/// Runs every module on its practice device, or on the real ones: opens it, shows a few
/// frames, sets every fan, stops it, and prints what it sent.
fn try_it(folder: &Path, real: bool) -> Result<(), String> {
    let package = check(folder)?;
    let mut words: BTreeSet<String> = package.manifest.texts().into_iter().map(str::to_string).collect();
    for (p, found, io, got) in if real { real_devices(&package)? } else { practice_devices(&package)? } {
        println!("{}", p.name);
        let shown = |what: &str| {
            let mut got = got.lock().unwrap_or_else(|e| e.into_inner());
            println!("  {what}: sent {}", got.len());
            for m in got.iter().take(3) {
                let text: Vec<String> = m.iter().take(24).map(|b| format!("{b:02x}")).collect();
                println!("    {}{}", text.join(" "), if m.len() > 24 { format!(" … ({} bytes)", m.len()) } else { String::new() });
            }
            got.clear();
        };
        let at = |what: &'static str| move |e: candela_core::DeviceError| format!("  {what}: {e}");
        let mut d = MakerDevice::open(&package, p, found, io, true).map_err(|e| format!("  opening: {e}"))?;
        for z in d.zones() {
            println!("  zone {:?}: {} LEDs", z.name, z.led_count);
        }
        for o in d.options() {
            println!("  option {:?}: {}", o.label, o.value);
        }
        shown("opened");
        d.start().map_err(at("starting"))?;
        shown("started");
        let leds = d.total_leds();
        let begun = std::time::Instant::now();
        for i in 0..20u8 {
            let frame: Vec<Rgb> = (0..leds).map(|l| Rgb { r: i * 12, g: l as u8, b: 255 - i * 12 }).collect();
            d.write_frame(&frame).map_err(at("a frame"))?;
        }
        println!("  a frame takes {:.2} ms on this PC", begun.elapsed().as_secs_f64() * 50.0);
        shown("20 frames");
        for c in d.fan_channels() {
            d.set_fan(&c.id, candela_core::FanSet::Duty(60.0)).map_err(at("a fan"))?;
            shown(&format!("{} at 60 %", c.name));
        }
        for r in d.fan_readings() {
            println!("  {}: {:?} rpm, {:?} %", r.channel, r.rpm, r.duty);
        }
        for s in d.sensor_readings() {
            println!("  {}: {} {}", s.label, s.value, s.unit);
        }
        shown("read");
        words.extend(d.options().iter().flat_map(|o| [o.label.clone(), o.help.clone()]));
        words.extend(d.sensor_readings().into_iter().map(|s| s.label));
        words.extend(d.zones().iter().map(|z| z.name.clone()));
        try_page(p, &mut d)?;
        shown("its page");
        for s in d.screens() {
            try_screen(&s)?;
            shown(&format!("a picture on {}", s.screen.name));
        }
        if let Some(e) = d.trouble() {
            println!("  look at {}: {e}", p.drawing.as_deref().unwrap_or_default());
        }
        d.stop().map_err(at("stopping"))?;
        shown("stopped");
    }
    words.remove("");
    untranslated(&package, &words);
    println!("Everything went well.");
    Ok(())
}

/// Shows a picture on a screen: four coloured corners, to see which way up it is, and
/// whether red and blue are where they belong.
fn try_screen(s: &MakerScreen) -> Result<(), String> {
    let at = |what: &'static str, e: DeviceError| format!("  {} {what}: {e}", s.screen.name);
    let (w, h) = (s.screen.width, s.screen.height);
    // Red, green; blue, white.
    let corner = |x: u32, y: u32| match (x < w / 2, y < h / 2) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        (false, false) => [255; 4],
    };
    let rgba = (0..h).flat_map(|y| (0..w).flat_map(move |x| corner(x, y))).collect();
    let frame = Frame::from_rgba(w, h, rgba).ok_or("a picture of no size")?;
    s.set(Some(100)).map_err(|e| at("being taken over", e))?;
    let picture = Encoder::new(&s.screen).encode(&frame).map_err(|e| at("a picture", e))?;
    let begun = std::time::Instant::now();
    s.show(&picture).map_err(|e| at("a picture", e))?;
    println!("  {}: {} bytes in {:.1} ms (red, green, below them blue, white)", s.screen.name, picture.len(), begun.elapsed().as_secs_f64() * 1000.0);
    std::thread::sleep(std::time::Duration::from_secs(if s.device.location == PRACTICE { 0 } else { 3 }));
    s.set(None).map_err(|e| at("its own picture", e))
}

/// Presses every button of the product's page and draws every area, and says what the page
/// names but the device doesn't have.
fn try_page(p: &Product, d: &mut MakerDevice) -> Result<(), String> {
    let settings: Vec<String> = d.options().into_iter().map(|o| o.key).collect();
    let read: Vec<String> = d
        .sensor_readings()
        .iter()
        .filter_map(|s| s.id.rsplit_once('/').map(|(_, id)| id.to_string()))
        .chain(p.fans.iter().map(|f| f.id.clone()))
        .collect();
    for i in p.page.iter().flat_map(|s| &s.items) {
        match i {
            Item::Option { key } if !settings.contains(key) => println!("  its page has a setting the module doesn't describe: {key}"),
            Item::Reading { of, .. } if !read.contains(of) => println!("  its page has a reading the module doesn't report: {of}"),
            Item::Button { key, .. } => d.press(key).map_err(|e| format!("  the button {key}: {e}"))?,
            Item::Area { id, .. } => {
                let begun = std::time::Instant::now();
                let shapes = d.draw(id).map_err(|e| format!("  the drawing area {id}: {e}"))?;
                println!("  the drawing area {id}: {} shapes in {:.2} ms", shapes.len(), begun.elapsed().as_secs_f64() * 1000.0);
            }
            _ => {}
        }
    }
    Ok(())
}

/// Which texts have no translation, for the languages that have some.
fn untranslated(package: &Package, words: &BTreeSet<String>) {
    for language in texts::LANGUAGES {
        let Some(t) = package.texts(language) else { continue };
        let missing: Vec<&str> = words.iter().map(String::as_str).filter(|w| !translated(t, w)).collect();
        if !missing.is_empty() {
            println!("{}: {} texts have no translation:", texts::file_name(language), missing.len());
            missing.iter().take(20).for_each(|w| println!("  {w:?}"));
        }
    }
}

/// Whether one of the texts says `text`: the same one, or one with a `{n}` where it has a
/// number.
fn translated(t: &texts::Texts, text: &str) -> bool {
    let mut like = String::new();
    for c in text.chars() {
        match (c.is_ascii_digit(), like.ends_with("{n}")) {
            (true, true) => {}
            (true, false) => like.push_str("{n}"),
            (false, _) => like.push(c),
        }
    }
    t.contains_key(text) || t.contains_key(&like)
}

fn finish(bytes: &[u8]) -> Result<(), String> {
    let package = Package::open(bytes)?;
    let name = PathBuf::from(package::file_name(&package.manifest));
    write(&name, bytes)?;
    say(&package);
    println!("\n{} is ready. Put it into a release of your repository tagged v{}.", name.display(), package.manifest.version);
    Ok(())
}

fn pack(folder: &Path, key: &Path) -> Result<(), String> {
    check(folder)?;
    let key = SecretKey::from_file(&String::from_utf8_lossy(&read(key)?))?;
    let files = folder::files(folder)?;
    let m = Manifest::parse(&files[package::MANIFEST])?;
    finish(&key.seal(&package::pack(&files)?, &package::comment(&m))?)
}

fn zip(folder: &Path) -> Result<(), String> {
    let m = check(folder)?.manifest;
    let name = format!("{}-{}.zip", m.maker, m.version);
    write(Path::new(&name), &package::pack(&folder::files(folder)?)?)?;
    println!("{name} is ready to be signed:\n  minisign -S -m {name} -t \"{}\"", package::comment(&m));
    Ok(())
}

fn join(zip: &Path, sig: &Path, key: &str) -> Result<(), String> {
    finish(&signed::join(key, &String::from_utf8_lossy(&read(sig)?), &read(zip)?)?)
}

/// Signs `firmware/firmware.json`: the products with their versions, each file by its name
/// alone. Its size and hash come from the file.
fn firmware(folder: &Path, key: &Path) -> Result<(), String> {
    let m = check(folder)?.manifest;
    let dir = folder.join("firmware");
    let path = dir.join("firmware.json");
    let mut products: Value = serde_json::from_slice(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    let versions = products.as_object_mut().into_iter().flat_map(|p| p.values_mut()).filter_map(Value::as_array_mut).flatten();
    for v in versions {
        let Some(name) = v["file"].as_str().map(str::to_string) else { continue };
        let bytes = read(&dir.join(&name))?;
        v["file"] = json!({ "name": name, "size": bytes.len(), "sha256": hash(&bytes) });
    }
    // Every list needs a higher number than the one before: the time is one.
    let number = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let list = json!({ "format": FORMAT, "maker": m.maker, "number": number, "products": products });
    let list: FirmwareList = serde_json::from_value(list).map_err(|e| format!("{}: {e}", path.display()))?;
    list.check()?;
    list.fits(&m)?;
    let key = SecretKey::from_file(&String::from_utf8_lossy(&read(key)?))?;
    let bytes = key.seal(&serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?, &list.comment())?;
    FirmwareList::open(&bytes, &m.maker, &key.public())?;
    let out = dir.join(file_name(&m.maker));
    write(&out, &bytes)?;
    println!("{} is ready. Put it into a release of your repository tagged {TAG}, with:", out.display());
    let files: BTreeSet<&str> = list.products.values().flatten().filter_map(|f| Some(f.file.as_ref()?.name.as_str())).collect();
    files.iter().for_each(|f| println!("  {f}"));
    for (id, versions) in &list.products {
        let installs = m.products.iter().any(|p| p.id == *id && p.update.is_some());
        if !installs && versions.iter().any(|v| v.file.is_some()) {
            println!("{id} has no update in maker.json: Candela says that there is a new version, but can't install it.");
        }
    }
    Ok(())
}

/// `list` names the entries that end within this many days.
const ENDING_WITHIN: i64 = 60;

fn list(file: &Path, key: &Path) -> Result<(), String> {
    let bytes = read(file)?;
    let list: MakersList = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    list.check()?;
    let key = SecretKey::from_file(&String::from_utf8_lossy(&read(key)?))?;
    let out = key.seal(&bytes, &list.comment())?;
    MakersList::open(&out, &key.public())?;
    write(Path::new("makers.candela-list"), &out)?;
    println!("makers.candela-list is ready: version {}, {} manufacturers.", list.version, list.makers.len());
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    for (e, left) in list.ending(&candela_maker::list::day_of(now), ENDING_WITHIN) {
        match left {
            ..0 => println!("{} ({}) ended on {}: renew it.", e.name, e.id, e.until),
            0 => println!("{} ({}) ends today: renew it.", e.name, e.id),
            _ => println!("{} ({}) ends on {}, in {left} days: renew it.", e.name, e.id, e.until),
        }
    }
    Ok(())
}
