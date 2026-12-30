//! `dev`: shows a package in a Candela of its own, on its practice devices, and puts it in
//! again whenever a file changes.
//!
//! That Candela is the installed program with a settings file of its own, in this user's
//! folder for such things: it touches no device and none of the user's settings, and nothing
//! of it comes from the project. The package is signed with a key made for the project once.

use crate::{HELP, check, project, read, write, write_key};
use candela_maker::sign::SecretKey;
use candela_maker::{Package, Version, folder, package};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

const PORT: u16 = 7744;
/// How long Candela may take to start.
const START: Duration = Duration::from_secs(30);

/// The arguments after `dev`.
pub fn dev(args: &[&str]) -> Result<(), String> {
    let (mut candela, mut port, mut at) = (None, PORT, None);
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match *a {
            "--candela" => candela = rest.next().map(PathBuf::from),
            "--port" => port = rest.next().and_then(|p| p.parse().ok()).ok_or("--port needs a number")?,
            _ if at.is_none() && !a.starts_with('-') => at = Some(Path::new(*a)),
            _ => return Err(HELP.into()),
        }
    }
    let at = at.ok_or(HELP)?;
    let maker = check_built(at)?.manifest.maker;
    let dir = own_folder(at)?;
    let key = own_key(&dir.join("key"))?;
    let candela = candela.or_else(installed).ok_or("Candela isn't installed here. Say where it is with --candela <program>")?;
    let mut candela = Candela::start(&candela, &dir, port)?;
    let mut seen = times(at);
    put_in(&candela, at, &key, &maker)?;
    println!("\nOpen http://127.0.0.1:{port}/#/devices. Every change of a file is shown there. Ctrl+C ends it.");
    loop {
        std::thread::sleep(Duration::from_millis(400));
        if let Some(status) = candela.child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("Candela ended ({status}). Its log: {}", candela.log.display()));
        }
        let now = times(at);
        if now == seen {
            continue;
        }
        // An editor may still be writing the others.
        std::thread::sleep(Duration::from_millis(200));
        match check_built(at).and_then(|_| put_in(&candela, at, &key, &maker)) {
            Ok(()) => {}
            Err(e) => eprintln!("{e}"),
        }
        seen = times(at);
    }
}

/// The folder's package, its modules built first if there is a project for them.
fn check_built(at: &Path) -> Result<Package, String> {
    if at.join("Cargo.toml").exists() {
        project::build(at)?;
    }
    check(at)
}

/// Where this user's trials of the project `at` keep their settings and key.
fn own_folder(at: &Path) -> Result<PathBuf, String> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let cache = if cfg!(windows) { var("LOCALAPPDATA") } else { var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache"))) };
    let project = std::fs::canonicalize(at).map_err(|e| format!("{}: {e}", at.display()))?;
    let name = candela_maker::firmware::hash(project.as_os_str().as_encoded_bytes());
    let dir = cache.ok_or("this account has no folder for programs' files")?.join("candela-maker").join(&name[..16]);
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// The key of this folder's packages, made the first time.
fn own_key(file: &Path) -> Result<SecretKey, String> {
    if let Ok(text) = std::fs::read_to_string(file)
        && let Ok(key) = SecretKey::from_file(&text)
    {
        return Ok(key);
    }
    let key = SecretKey::new()?;
    write_key(file, &key)?;
    Ok(key)
}

/// When each file of the project changed, but for what is built from it.
fn times(at: &Path) -> BTreeMap<PathBuf, SystemTime> {
    let mut out = BTreeMap::new();
    let mut folders = vec![at.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = entry.metadata() else { continue };
            if name.starts_with('.') || name == "target" || name == "Cargo.lock" || name.ends_with(package::EXTENSION) {
                continue;
            }
            if meta.is_dir() {
                folders.push(entry.path());
            } else if let Ok(changed) = meta.modified() {
                out.insert(entry.path(), changed);
            }
        }
    }
    out
}

/// Packs the folder as the next try of its version and puts it into the running Candela.
fn put_in(candela: &Candela, at: &Path, key: &SecretKey, maker: &str) -> Result<(), String> {
    let makers = candela.ask("GET", "/api/makers", b"")?;
    let before = makers["makers"].as_array().into_iter().flatten().find(|m| m["id"] == maker);
    let tries = before
        .and_then(|m| m["version"].as_str())
        .and_then(|v| v.split_once("-dev.")?.1.parse::<u32>().ok())
        .map_or(1, |n| n + 1);
    let mut files = folder::files(at)?;
    let mut manifest: Value = serde_json::from_slice(&files[package::MANIFEST]).map_err(|e| e.to_string())?;
    let version = manifest["version"].as_str().unwrap_or_default();
    let version = format!("{}-dev.{tries}", version.split('-').next().unwrap_or_default());
    let parsed = Version::parse(&version).ok_or("the version in maker.json")?;
    manifest["version"] = json!(version);
    files.insert(package::MANIFEST.into(), manifest.to_string().into_bytes());
    let bytes = key.seal(&package::pack(&files)?, &format!("candela-maker {maker} {parsed}"))?;
    Package::open(&bytes)?;
    let looked = candela.ask("POST", "/api/makers/look_at_file", &bytes)?;
    candela.ask("POST", "/api/makers", json!({ "sha256": looked["sha256"] }).to_string().as_bytes())?;
    println!("{version} is in Candela.");
    Ok(())
}

/// Where Candela is: beside the kit, on the PATH, or where its setup puts it.
fn installed() -> Option<PathBuf> {
    let name = format!("candela{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>());
    beside
        .into_iter()
        .chain(var("ProgramFiles").map(|p| p.join("Candela")))
        .chain(var("LOCALAPPDATA").map(|p| p.join("Programs").join("Candela")))
        .chain(path.into_iter().flatten())
        .map(|folder| folder.join(&name))
        .find(|p| p.is_file())
}

struct Candela {
    child: Child,
    port: u16,
    log: PathBuf,
}

impl Candela {
    fn start(program: &Path, dir: &Path, port: u16) -> Result<Self, String> {
        // Another program there would get the package.
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Err(format!("another program uses the port {port}: choose one with --port"));
        }
        let config = dir.join("config.json");
        if !config.exists() {
            write(&config, json!({ "sensors": { "hwmon": false }, "tray_icon": false }).to_string().as_bytes())?;
        }
        let log = dir.join("log.txt");
        let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let both = out.try_clone().map_err(|e| e.to_string())?;
        let child = Command::new(program)
            .args(["--demo", "--no-hid", "--no-gpu-apply", "--experimental", "--open-local-api", "--bind", &format!("127.0.0.1:{port}"), "--config"])
            .arg(&config)
            .envs(["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"].map(|v| (v, dir)))
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(both)
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        let mut candela = Self { child, port, log };
        let begun = Instant::now();
        while candela.ask("GET", "/api/makers", b"").is_err() {
            if candela.child.try_wait().is_ok_and(|s| s.is_some()) || begun.elapsed() > START {
                let log = String::from_utf8_lossy(&read(&candela.log)?).into_owned();
                let last: Vec<&str> = log.lines().rev().take(3).collect();
                return Err(format!("Candela didn't start:\n{}", last.into_iter().rev().collect::<Vec<_>>().join("\n")));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(candela)
    }

    /// A request to its API: its JSON, or the reason it gave.
    fn ask(&self, how: &str, path: &str, body: &[u8]) -> Result<Value, String> {
        let at = format!("127.0.0.1:{}", self.port);
        let answer = (|| {
            let mut stream = TcpStream::connect(&at)?;
            stream.set_read_timeout(Some(START))?;
            let kind = if body.starts_with(b"{") { "application/json" } else { "application/octet-stream" };
            write!(
                stream,
                "{how} {path} HTTP/1.0\r\nHost: {at}\r\nOrigin: http://{at}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )?;
            stream.write_all(body)?;
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).map(|_| answer)
        })()
        .map_err(|e: std::io::Error| format!("Candela: {e}"))?;
        let answer = String::from_utf8_lossy(&answer);
        let (head, body) = answer.split_once("\r\n\r\n").ok_or("Candela's answer was cut off")?;
        let value: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        if head.split(' ').nth(1).is_some_and(|code| code.starts_with('2')) {
            return Ok(value);
        }
        Err(value["error"].as_str().unwrap_or(body).to_string())
    }
}

impl Drop for Candela {
    fn drop(&mut self) {
        if self.ask("POST", "/api/shutdown", b"").is_err() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
