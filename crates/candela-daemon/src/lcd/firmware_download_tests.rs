//! The downloads against a local server (plain HTTP on 127.0.0.1: the real client
//! takes HTTPS only, on the sources' own hosts).

use super::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

/// One answer: status line, extra headers, body.
#[derive(Clone)]
struct Answer {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn ok(body: &[u8]) -> Answer {
    Answer { status: "200 OK", headers: Vec::new(), body: body.to_vec() }
}

fn redirect(to: &str) -> Answer {
    Answer { status: "302 Found", headers: vec![("Location".into(), to.into())], body: Vec::new() }
}

/// Serves the answers `make` gives for its address, by path, as many times as
/// asked, on a local port; returns the address, `http://127.0.0.1:<port>`.
fn serve(make: impl FnOnce(&str) -> HashMap<String, Answer>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answers = make(&base);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
            }
            let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
            let a = answers.get(&path).cloned().unwrap_or(Answer {
                status: "404 Not Found",
                headers: Vec::new(),
                body: b"gone".to_vec(),
            });
            let mut out = format!(
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                a.status,
                a.body.len()
            );
            for (k, v) in &a.headers {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            let _ = s.write_all(out.as_bytes());
            let _ = s.write_all(&a.body);
        }
    });
    base
}

fn local_net() -> Net {
    Net::new(&["127.0.0.1".to_string()], true)
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("candela-fw-dl-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

const TARBALL: &str = "x870e-lcd-tools-linux-x86_64-add-glacial-support.tar.gz";

/// A release list as GitHub's API answers it: a draft first (skipped), then the
/// newest release with its files, `digest` GitHub's own checksum of the package.
fn releases(base: &str, package_url: &str, sums: Option<&str>, digest: Option<&str>) -> Vec<u8> {
    let mut assets = vec![
        json!({ "name": "x870e-lcd-patcher", "size": 10, "browser_download_url": format!("{base}/dl/x870e-lcd-patcher") }),
        json!({ "name": TARBALL, "size": 300_000, "browser_download_url": package_url, "digest": digest.map(|d| format!("sha256:{d}")) }),
    ];
    if let Some(s) = sums {
        assets.push(json!({ "name": format!("{TARBALL}.sha256"), "size": 122, "browser_download_url": s }));
    }
    json!([
        { "tag_name": "v9-draft", "draft": true, "prerelease": false, "assets": [] },
        { "tag_name": "v0.1.1-RC2", "draft": false, "prerelease": true,
          "html_url": "https://github.com/FireRat666/X870E-LCD-Tool/releases/tag/v0.1.1-RC2", "assets": assets },
    ])
    .to_string()
    .into_bytes()
}

fn package() -> Vec<u8> {
    (0..300_000u32).map(|i| (i % 253) as u8).collect()
}

fn no_progress(_: Stage, _: u64, _: Option<u64>) {}

/// A download never goes through a file that is already in the folder under a
/// name it could guess (`<name>.part`): a link put there would send the bytes to
/// whatever it points to.
#[cfg(unix)]
#[test]
fn a_link_waiting_in_the_folder_is_not_written_through() {
    let body = package();
    let hash = sha256_hex(&body);
    let base = serve(|base| {
        let mut answers = HashMap::new();
        answers.insert("/releases".to_string(), ok(&releases(base, &format!("{base}/dl/package"), None, Some(&hash))));
        answers.insert("/dl/package".to_string(), ok(&body));
        answers
    });
    let dir = temp_dir("link");
    fs::create_dir_all(&dir).unwrap();
    let victim = dir.join("victim.txt");
    fs::write(&victim, "mine").unwrap();
    std::os::unix::fs::symlink(&victim, dir.join(format!("{TARBALL}.part"))).unwrap();
    fetch_tool(&local_net(), &format!("{base}/releases"), "linux", "x86_64", &dir, &no_progress).unwrap();
    assert_eq!(fs::read(&victim).unwrap(), b"mine", "the linked file is untouched");
    assert_eq!(fs::read(dir.join(TARBALL)).unwrap(), body);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_package_for_this_pc_is_downloaded_and_checked_against_its_sha256() {
    let body = package();
    let hash = sha256_hex(&body);
    let base = serve(|base| {
        let mut answers = HashMap::new();
        answers.insert("/releases".to_string(), ok(&releases(base, &format!("{base}/dl/package"), Some(&format!("{base}/dl/sums")), Some(&hash))));
        // GitHub sends release files on to its download server: followed, on the
        // source's own hosts.
        answers.insert("/dl/package".to_string(), redirect("/assets/package?sig=1"));
        answers.insert("/assets/package?sig=1".to_string(), ok(&body));
        answers.insert("/dl/sums".to_string(), ok(format!("{hash}  {TARBALL}\n").as_bytes()));
        answers
    });
    let dir = temp_dir("tool");
    let seen = std::cell::Cell::new((Stage::Asking, 0u64));
    let saved = fetch_tool(&local_net(), &format!("{base}/releases"), "linux", "x86_64", &dir, &|st, n, _| seen.set((st, n))).unwrap();
    assert_eq!(saved.name, TARBALL);
    assert_eq!((saved.version.as_str(), saved.prerelease), ("v0.1.1-RC2", true));
    assert_eq!(saved.sha256, hash);
    assert!(saved.checked.contains(".sha256"), "{}", saved.checked);
    assert_eq!(saved.release.as_deref(), Some("https://github.com/FireRat666/X870E-LCD-Tool/releases/tag/v0.1.1-RC2"));
    assert_eq!(fs::read(dir.join(TARBALL)).unwrap(), body, "saved unchanged");
    assert_eq!(files_in(&dir), [TARBALL], "nothing else: no .part left, nothing unpacked");
    assert_eq!(seen.get(), (Stage::Done, body.len() as u64));
    let _ = fs::remove_dir_all(&dir);
}

/// GitHub as the tools' source: the release list, the package's answer at
/// `/dl/package`, and its `.sha256` file (when `sums`) at `/dl/sums`.
fn tool_server(package: Option<Answer>, sums: Option<String>, digest: Option<&str>) -> String {
    serve(|base| {
        let mut answers = HashMap::new();
        let sums_url = sums.as_ref().map(|_| format!("{base}/dl/sums"));
        answers.insert("/releases".to_string(), ok(&releases(base, &format!("{base}/dl/package"), sums_url.as_deref(), digest)));
        if let Some(p) = package {
            answers.insert("/dl/package".to_string(), p);
        }
        if let Some(text) = sums {
            answers.insert("/dl/sums".to_string(), ok(text.as_bytes()));
        }
        answers
    })
}

fn fetch_from(base: &str, os: &str, arch: &str, dir: &Path) -> Result<Saved, Fail> {
    fetch_tool(&local_net(), &format!("{base}/releases"), os, arch, dir, &no_progress)
}

#[test]
fn a_package_that_doesnt_match_its_checksum_is_deleted() {
    let body = package();
    let real = sha256_hex(&body);
    let wrong = "0".repeat(64);
    let dir = temp_dir("mismatch");
    let base = tool_server(Some(ok(&body)), Some(format!("{wrong}  {TARBALL}\n")), None);
    let e = fetch_from(&base, "linux", "x86_64", &dir).unwrap_err();
    assert_eq!(e.problem, Problem::Mismatch, "{e:?}");
    assert!(e.text.contains("wasn't saved"), "{}", e.text);
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));

    // A server that sends less than the release lists: refused.
    let base = tool_server(Some(ok(&body[..1000])), Some(format!("{real}  {TARBALL}\n")), None);
    assert_eq!(fetch_from(&base, "linux", "x86_64", &dir).unwrap_err().problem, Problem::Mismatch);
    assert!(files_in(&dir).is_empty());

    // The .sha256 file and GitHub's digest disagree: not even downloaded.
    let base = tool_server(None, Some(format!("{real}  {TARBALL}\n")), Some(&wrong));
    let e = fetch_from(&base, "linux", "x86_64", &dir).unwrap_err();
    assert_eq!(e.problem, Problem::Mismatch, "{e:?}");
    assert!(e.text.contains("disagree"), "{}", e.text);

    // GitHub's digest alone stands in for a missing .sha256 file; neither: refused.
    let base = tool_server(Some(ok(&body)), None, Some(&real));
    let saved = fetch_from(&base, "linux", "x86_64", &dir).unwrap();
    assert!(saved.checked.contains("GitHub lists"), "{}", saved.checked);
    fs::remove_file(&saved.path).unwrap();
    let base = tool_server(Some(ok(&body)), None, None);
    let e = fetch_from(&base, "linux", "x86_64", &dir).unwrap_err();
    assert_eq!(e.problem, Problem::NoChecksum, "{e:?}");
    assert!(files_in(&dir).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_redirect_to_another_host_is_refused() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let sums = format!("{}  {TARBALL}\n", sha256_hex(&package()));
    let dir = temp_dir("redirect");
    // `localhost` is the same machine, but not one of the source's hosts.
    let base = tool_server(Some(redirect(&format!("http://localhost:{elsewhere}/evil"))), Some(sums), None);
    let e = fetch_from(&base, "linux", "x86_64", &dir).unwrap_err();
    assert_eq!(e.problem, Problem::Refused, "{e:?}");
    assert!(e.text.contains("localhost isn't one of the source's servers"), "{}", e.text);
    assert!(files_in(&dir).is_empty());

    // Nor is a package address on another host asked at all.
    let base = serve(|_| {
        let list = releases("http://localhost:1", "http://localhost:1/dl/package", Some("http://localhost:1/dl/sums"), None);
        HashMap::from([("/releases".to_string(), ok(&list))])
    });
    let e = fetch_from(&base, "linux", "x86_64", &dir).unwrap_err();
    assert_eq!(e.problem, Problem::Refused, "{e:?}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_release_without_a_package_for_this_system_says_so() {
    let base = tool_server(None, None, None);
    let dir = temp_dir("no-asset");
    for (os, arch, says) in [("windows", "x86_64", "Windows (x86_64)"), ("linux", "aarch64", "Linux (aarch64)")] {
        let e = fetch_from(&base, os, arch, &dir).unwrap_err();
        assert_eq!(e.problem, Problem::NoAsset, "{e:?}");
        assert!(e.text.contains(says) && e.text.contains("v0.1.1-RC2"), "{}", e.text);
    }
    assert!(!dir.exists(), "nothing saved, not even the folder");
}

#[test]
fn the_package_is_picked_by_its_name() {
    let a = |name: &str| Asset { name: name.into(), size: 1, url: String::new(), digest: None };
    let assets = vec![
        a("x870e-lcd"),
        a("x870e-lcd.zip"),
        a("x870e-lcd-tools-linux-x86_64-v0.1.0.tar.gz.sha256"),
        a("x870e-lcd-tools-linux-x86_64-v0.1.0.tar.gz"),
        a("x870e-lcd-tools-windows-x86_64-v0.2.0.zip"),
    ];
    assert_eq!(pick_asset(&assets, "linux", "x86_64").unwrap().name, "x870e-lcd-tools-linux-x86_64-v0.1.0.tar.gz");
    assert_eq!(pick_asset(&assets, "windows", "x86_64").unwrap().name, "x870e-lcd-tools-windows-x86_64-v0.2.0.zip");
    assert!(pick_asset(&assets, "linux", "aarch64").is_none());
    assert!(pick_asset(&assets[..4], "windows", "x86_64").is_none());
    assert!(pick_asset(&[a("x870e-lcd-tools-linux-x86_64-../../x.tar.gz")], "linux", "x86_64").is_none(), "only plain names");
    assert!(pick_asset(&[a("x870e-lcd-tools-linux-x86_64x-1.tar.gz")], "linux", "x86_64").is_none());

    let h = "75cc6b200df2e1c04a5bf9234e39a35af212165b8f0ae3808de981ab60214c93";
    assert_eq!(sha256_for(&format!("{h}  x.tar.gz\n"), "x.tar.gz").as_deref(), Some(h));
    assert_eq!(sha256_for(&format!("{h} *x.tar.gz"), "x.tar.gz").as_deref(), Some(h));
    assert_eq!(sha256_for(&h.to_uppercase(), "x.tar.gz").as_deref(), Some(h));
    assert_eq!(sha256_for(&format!("{h}  y.tar.gz"), "x.tar.gz"), None);
    assert_eq!(sha256_for("abc  x.tar.gz", "x.tar.gz"), None);
}

#[test]
fn only_https_on_the_sources_hosts() {
    let net = Net::new(&["github.com".to_string()], false);
    assert_eq!(net.allowed("https://github.com/a").unwrap(), "github.com");
    assert_eq!(net.allowed("https://GitHub.com:443/a").unwrap(), "github.com");
    for bad in [
        "http://github.com/a",
        "https://github.com:8443/a",
        "https://github.com@evil.example/a",
        "https://github.com.evil.example/a",
        "https://evil.example/github.com",
        "not an address",
    ] {
        assert_eq!(net.allowed(bad).unwrap_err().problem, Problem::Refused, "{bad}");
    }
    assert_eq!(resolve("https://github.com/a/b", "/c"), "https://github.com/c");
    assert_eq!(resolve("https://github.com/a/b", "//x.example/c"), "https://x.example/c");
    assert_eq!(resolve("https://github.com/a/b", "https://y.example/"), "https://y.example/");
    assert_eq!(resolve("https://github.com/a/b", "c"), "https://github.com/a/c");
}

#[test]
fn offline_is_said_in_plain_words() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = local_net().bytes(&format!("http://127.0.0.1:{port}/x"), "*/*", 10, &|_, _| {}).unwrap_err();
    assert_eq!(e.problem, Problem::Offline, "{e:?}");
    assert!(e.text.contains("couldn't reach 127.0.0.1") && e.text.contains("online"), "{}", e.text);
}

/// A zip of `files` (stored), as bytes.
fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// ASUS's package as it is made: a zip holding a self-extracting program (a
/// program, then a zip appended) whose zip holds the image.
fn asus_like(image: &[u8]) -> Vec<u8> {
    let inner = zip_of(&[("data/AIOFanFWUpdate.exe", b"MZ program"), (&format!("data/{ASUS_BIN}"), image), ("data/update_tool.bat", b"x")]);
    let program = [b"MZ\x90\x00 self-extracting stub ".repeat(100), inner].concat();
    zip_of(&[("ASUS_MB20245InchLCD_FW0109_UpdateTool_1.0.0.13/ASUS_MB20245InchLCD_FW0109_UpdateTool_1.0.0.13.exe", &program)])
}

fn image() -> Vec<u8> {
    let mut b = vec![0u8; firmware::IMAGE_LEN];
    b[0x300..0x30F].copy_from_slice(b"ALDR4-S7R7-0109");
    b
}

#[test]
fn asus_image_is_taken_out_of_the_package_and_checked() {
    let img = image();
    let zip = asus_like(&img);
    assert_eq!(image_in_zip(&zip).unwrap(), img);
    assert!(image_in_zip(&zip_of(&[("readme.txt", b"hi")])).unwrap_err().contains("no ALDR4-S7R7-0109.bin"));
    assert!(image_in_zip(b"not a zip").is_err());
    let short = zip_of(&[(ASUS_BIN, b"short")]);
    assert!(image_in_zip(&short).unwrap_err().contains("bytes"));

    let hash = sha256_hex(&zip);
    let base = serve(|_| HashMap::from([("/asus.zip".to_string(), ok(&zip))]));
    let url = format!("{base}/asus.zip");
    let dir = temp_dir("asus");
    let accept = |b: Vec<u8>| Ok(sha256_hex(&b));
    let saved = fetch_asus(&local_net(), &url, zip.len() as u64, &hash, &accept, &dir, &no_progress).unwrap();
    assert_eq!(saved.path, dir.join(ASUS_BIN));
    assert_eq!(fs::read(&saved.path).unwrap(), img);
    assert_eq!(files_in(&dir), [ASUS_BIN], "only the image: the zip stays in memory");
    fs::remove_file(&saved.path).unwrap();

    // ASUS's published SHA-256 doesn't match: nothing saved.
    let e = fetch_asus(&local_net(), &url, zip.len() as u64, &"0".repeat(64), &accept, &dir, &no_progress).unwrap_err();
    assert_eq!(e.problem, Problem::Mismatch);
    assert!(e.text.contains("deleted and nothing was flashed"), "{}", e.text);
    // A larger file than ASUS's is cut off.
    let e = fetch_asus(&local_net(), &url, zip.len() as u64 - 1, &hash, &accept, &dir, &no_progress).unwrap_err();
    assert_eq!(e.problem, Problem::TooLarge, "{e:?}");
    // The image isn't the stock one: nothing saved. (The real check: this image
    // isn't ASUS's.)
    let e = fetch_asus(&local_net(), &url, zip.len() as u64, &hash, &|b| check_stock(b, false), &dir, &no_progress).unwrap_err();
    assert_eq!(e.problem, Problem::Mismatch, "{e:?}");
    assert!(e.text.contains("nothing was flashed"), "{}", e.text);
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_pins_are_asus_published_values() {
    assert_eq!(ASUS_SHA256.len(), 64);
    assert!(ASUS_SHA256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert!(ASUS_SHA256.starts_with("7d0f17ff") && ASUS_SHA256.ends_with("2c3a"), "doc §15's ends");
    let net = Net::new(&Sources::default().asus_hosts, false);
    assert_eq!(net.allowed(ASUS_URL).unwrap(), "dlcdnets.asus.com");
    let tool = Net::new(&Sources::default().tool_hosts, false);
    assert_eq!(tool.allowed(TOOL_API).unwrap(), "api.github.com");
    assert!(TOOL_RELEASES.starts_with("https://github.com/"));
}

/// A release with the patcher on its own (GitHub's digest `digest`) beside the
/// package, the patcher's answer at `/dl/x870e-lcd-patcher`.
fn patcher_server(patcher: &[u8], digest: &str) -> String {
    let patcher = patcher.to_vec();
    let digest = digest.to_string();
    serve(move |base| {
        let list = json!([{ "tag_name": "v0.1.1-RC2", "draft": false, "prerelease": true,
            "html_url": "https://github.com/FireRat666/X870E-LCD-Tool/releases/tag/v0.1.1-RC2",
            "assets": [
                { "name": PATCHER, "size": patcher.len(), "browser_download_url": format!("{base}/dl/x870e-lcd-patcher"),
                  "digest": format!("sha256:{digest}") },
                { "name": TARBALL, "size": 300_000, "browser_download_url": format!("{base}/dl/package") },
            ] }]);
        HashMap::from([
            ("/releases".to_string(), ok(list.to_string().as_bytes())),
            ("/dl/x870e-lcd-patcher".to_string(), ok(&patcher)),
        ])
    })
}

/// The start of a Linux x86_64 program, then filler.
fn elf_program() -> Vec<u8> {
    let mut b = vec![0u8; 4096];
    b[..4].copy_from_slice(b"\x7fELF");
    b[4] = 2;
    b[5] = 1;
    b[18] = 0x3e;
    b
}

#[test]
fn on_linux_the_patcher_alone_is_downloaded() {
    let body = elf_program();
    let hash = sha256_hex(&body);
    let base = patcher_server(&body, &hash);
    let dir = temp_dir("patcher");
    let saved = fetch_from(&base, "linux", "x86_64", &dir).unwrap();
    assert_eq!(saved.name, PATCHER);
    assert_eq!(saved.sha256, hash);
    assert!(saved.checked.contains("GitHub lists"), "{}", saved.checked);
    assert_eq!(fs::read(dir.join(PATCHER)).unwrap(), body, "saved unchanged");
    assert_eq!(files_in(&dir), [PATCHER], "the package isn't fetched");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(dir.join(PATCHER)).unwrap().permissions().mode() & 0o111, 0o111, "runnable");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_patcher_that_isnt_a_linux_x86_64_program_is_deleted() {
    let mut arm = elf_program();
    arm[18] = 0xb7; // aarch64
    for body in [vec![b'M', b'Z', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], arm, b"\x7fELF".to_vec()] {
        let base = patcher_server(&body, &sha256_hex(&body));
        let dir = temp_dir("patcher-wrong");
        let e = fetch_from(&base, "linux", "x86_64", &dir).unwrap_err();
        assert_eq!(e.problem, Problem::Mismatch, "{e:?}");
        assert!(e.text.contains("isn't a Linux x86_64 program"), "{}", e.text);
        assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_patcher_isnt_taken_on_other_systems() {
    let body = elf_program();
    let base = patcher_server(&body, &sha256_hex(&body));
    let dir = temp_dir("patcher-windows");
    for (os, arch) in [("windows", "x86_64"), ("linux", "aarch64")] {
        assert_eq!(fetch_from(&base, os, arch, &dir).unwrap_err().problem, Problem::NoAsset);
    }
    assert!(!dir.exists());
}
