//! The patcher's run, against section 13's "Patcher run" (no device involved): a
//! stand-in patcher (a shell script, so Unix only) that logs its command line and
//! behaves as asked, a synthetic stock image (whose own SHA-256 stands in for
//! ASUS's) and a synthetic patched one (whose SHA-256 stands in for the pinned
//! output's).

use super::*;
#[cfg(unix)]
use crate::lcd::firmware_download as dl;
use crate::lcd::firmware_download::Sources;
use std::fs;

#[test]
fn the_command_line_is_section_13s() {
    // `x870e-lcd-patcher patch ALDR4-S7R7-0109.bin --output ALDR4-S7R7-patched-0109.bin`
    assert_eq!(command_line(), ["patch", "ALDR4-S7R7-0109.bin", "--output", "ALDR4-S7R7-patched-0109.bin"]);
    assert_eq!(PROGRAM, "x870e-lcd-patcher.exe");
}

#[test]
fn the_pinned_output_is_section_12_1s() {
    assert_eq!(
        firmware::PATCHER_OUTPUT_SHA256,
        "6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b"
    );
    assert_eq!(Sources::default().patched_sha256, firmware::PATCHER_OUTPUT_SHA256);
}

#[test]
fn the_patcher_is_looked_for_beside_the_program() {
    let dir = temp_dir("bundled");
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(bundled_in(&dir, Some("AB")), Bundled::Missing { expected: dir.join(PROGRAM) });
    fs::write(dir.join(PROGRAM), b"MZ").unwrap();
    assert_eq!(
        bundled_in(&dir, Some("AB")),
        Bundled::Here { program: dir.join(PROGRAM), sha256: Some("ab".into()) }
    );
    if !cfg!(windows) {
        assert_eq!(bundled(), Bundled::NotThisSystem, "Candela ships the patcher on Windows only");
        assert_eq!(bundled().json()["bundled"], false);
    }
    let _ = fs::remove_dir_all(&dir);
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("candela-fw-patch-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

#[cfg(unix)]
fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(unix)]
/// A stand-in for ASUS's image (only its SHA-256 is compared).
fn stock() -> Vec<u8> {
    let mut b = vec![0u8; firmware::IMAGE_LEN];
    b[0x300..0x30F].copy_from_slice(b"ALDR4-S7R7-0109");
    b
}

#[cfg(unix)]
/// A synthetic image the flasher's check takes for the patched 0109: the stock
/// vector table, the project string, the patch's two markers (section 7) and the
/// Sum32 in the last word.
fn patched() -> Vec<u8> {
    let mut b = vec![0u8; firmware::IMAGE_LEN];
    b[..8].copy_from_slice(&[0x00, 0x00, 0x01, 0x20, 0x9D, 0x76, 0x00, 0x70]);
    b[0x300..0x30F].copy_from_slice(b"ALDR4-S7R7-0109");
    b[0x801A..0x801C].copy_from_slice(&[0x02, 0x22]);
    b[0xCFD8..0xCFDC].copy_from_slice(&[0x00, 0xBF, 0x00, 0xBF]);
    let (sum, _) = firmware::sum32(&b).unwrap();
    let n = b.len();
    b[n - 4..].copy_from_slice(&sum.to_le_bytes());
    b
}

/// A stand-in patcher in `dir`: logs its folder and arguments to `log`, refuses
/// with exit 2 another command line and with exit 1 an input other than `stock`,
/// then runs `body` (shell commands; `$4` is the output's name).
#[cfg(unix)]
fn fake_patcher(dir: &Path, stock: &Path, body: &str) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(dir).unwrap();
    let log = dir.join("args.log");
    let program = dir.join("x870e-lcd-patcher");
    let script = format!(
        "#!/bin/sh\n\
         {{ pwd; printf '%s\\n' \"$@\"; }} >> '{log}'\n\
         [ \"$#\" = 4 ] && [ \"$1\" = patch ] && [ \"$3\" = --output ] || {{ echo 'error: usage' >&2; exit 2; }}\n\
         cmp -s \"$2\" '{stock}' || {{ echo 'Error: not stock 0109' >&2; exit 1; }}\n\
         {body}\n",
        log = log.display(),
        stock = stock.display(),
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    (program, log)
}

/// Fixtures in a folder of their own: the stock and the patched image.
#[cfg(unix)]
fn fixtures(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let tools = temp_dir(&format!("{name}-tools"));
    fs::create_dir_all(&tools).unwrap();
    let stock_file = tools.join("stock.bin");
    let patched_file = tools.join("patched.bin");
    fs::write(&stock_file, stock()).unwrap();
    fs::write(&patched_file, patched()).unwrap();
    (tools, stock_file, patched_file)
}

#[cfg(unix)]
fn plan(program: PathBuf) -> Plan {
    Plan {
        program,
        program_sha256: None,
        stock_sha256: dl::sha256_hex(&stock()),
        output_sha256: dl::sha256_hex(&patched()),
        time_limit: Duration::from_secs(20),
    }
}

#[cfg(unix)]
#[test]
fn the_patchers_checked_output_is_saved_and_nothing_else_is_left() {
    let (tools, stock_file, patched_file) = fixtures("ok");
    let (program, log) = fake_patcher(&tools, &stock_file, &format!("cp '{}' \"$4\"\necho 'done ✓'", patched_file.display()));
    let dir = temp_dir("ok");
    let seen = std::sync::Mutex::new(Vec::new());
    let saved = make(&plan(program), &dir, &stock(), &|stage, _, _| seen.lock().unwrap().push(stage)).unwrap();
    assert_eq!(saved.path, dir.join(PATCHED_BIN));
    assert_eq!(fs::read(&saved.path).unwrap(), patched());
    assert_eq!(saved.sha256, dl::sha256_hex(&patched()));
    assert_eq!(files_in(&dir), [PATCHED_BIN], "the run's folder and the input's copy are gone");
    assert_eq!(*seen.lock().unwrap(), [Stage::Patching, Stage::Verifying, Stage::Done]);
    // One run, in a folder of its own inside the downloads folder, with section 13's
    // command line.
    let logged = fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = logged.lines().collect();
    assert_eq!(lines.len(), 5, "{logged}");
    let work = Path::new(lines[0]);
    assert_eq!(work.parent(), Some(dir.canonicalize().unwrap().as_path()), "{logged}");
    assert!(work.file_name().unwrap().to_string_lossy().starts_with("patcher-"));
    assert_eq!(lines[1..], command_line());
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}

#[cfg(unix)]
#[test]
fn exit_0_with_another_output_is_a_failure_and_the_output_is_deleted() {
    // Section 13: "Exit 0 with any output hash other than the pinned one".
    let (tools, stock_file, _) = fixtures("other");
    let (program, _) = fake_patcher(&tools, &stock_file, "cp \"$2\" \"$4\"");
    let dir = temp_dir("other");
    let err = make(&plan(program), &dir, &stock(), &|_, _, _| {}).unwrap_err();
    assert_eq!(err.problem, Problem::Mismatch, "{}", err.text);
    assert!(err.text.contains("nothing was flashed"), "{}", err.text);
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}

#[cfg(unix)]
#[test]
fn the_exit_codes_are_failures_with_the_patchers_words() {
    let (tools, stock_file, patched_file) = fixtures("codes");
    for (body, code) in [
        ("echo 'Error:' >&2; echo '  checksum failed' >&2; exit 1", "exit code 1"),
        ("echo 'error: unexpected argument' >&2; exit 2", "exit code 2"),
        ("exit 7", "exit code 7"),
    ] {
        // The output is even written: it doesn't count without exit 0.
        let (program, _) = fake_patcher(&tools, &stock_file, &format!("cp '{}' \"$4\"\n{body}", patched_file.display()));
        let dir = temp_dir("codes");
        let err = make(&plan(program), &dir, &stock(), &|_, _, _| {}).unwrap_err();
        assert_eq!(err.problem, Problem::Patcher, "{}", err.text);
        assert!(err.text.contains(code), "{code}: {}", err.text);
        assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
        let _ = fs::remove_dir_all(&dir);
    }
    // The stand-in's own refusal of a file that isn't stock reaches the user too.
    let (program, _) = fake_patcher(&tools, &patched_file, "exit 0");
    let dir = temp_dir("codes");
    let err = make(&plan(program), &dir, &stock(), &|_, _, _| {}).unwrap_err();
    assert!(err.text.contains("not stock 0109"), "{}", err.text);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}

#[cfg(unix)]
#[test]
fn a_patcher_that_doesnt_finish_is_stopped() {
    let (tools, stock_file, _) = fixtures("slow");
    let (program, _) = fake_patcher(&tools, &stock_file, "exec sleep 30");
    let dir = temp_dir("slow");
    let started = Instant::now();
    let plan = Plan { time_limit: Duration::from_millis(500), ..plan(program) };
    let err = make(&plan, &dir, &stock(), &|_, _, _| {}).unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(25), "not waited for until its 30 s are over");
    assert_eq!(err.problem, Problem::Patcher);
    assert!(err.text.contains("didn't finish"), "{}", err.text);
    assert!(files_in(&dir).is_empty(), "{:?}", files_in(&dir));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}

#[cfg(unix)]
#[test]
fn a_file_held_by_another_program_is_tried_once_more() {
    let (tools, stock_file, patched_file) = fixtures("held");
    let once = tools.join("once");
    let body = format!(
        "if [ ! -e '{once}' ]; then : > '{once}'; echo 'Error: The process cannot access the file (os error 32)' >&2; exit 1; fi\n\
         cp '{patched}' \"$4\"",
        once = once.display(),
        patched = patched_file.display(),
    );
    let (program, log) = fake_patcher(&tools, &stock_file, &body);
    let dir = temp_dir("held");
    make(&plan(program.clone()), &dir, &stock(), &|_, _, _| {}).unwrap();
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 10, "two runs");
    // Any other refusal is not retried.
    fs::remove_file(&log).unwrap();
    let (program, log) = fake_patcher(&tools, &stock_file, "echo 'Error: wrong size' >&2; exit 1");
    assert!(make(&plan(program), &dir, &stock(), &|_, _, _| {}).is_err());
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 5, "one run");
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}

#[cfg(unix)]
#[test]
fn nothing_but_asus_file_goes_in_and_only_the_bundled_program_runs() {
    let (tools, stock_file, patched_file) = fixtures("input");
    let (program, log) = fake_patcher(&tools, &stock_file, &format!("cp '{}' \"$4\"", patched_file.display()));
    let dir = temp_dir("input");
    // Not ASUS's image: refused before the patcher starts.
    let mut other = stock();
    other[0x2000] = 1;
    let err = make(&plan(program.clone()), &dir, &other, &|_, _, _| {}).unwrap_err();
    assert_eq!(err.problem, Problem::Mismatch);
    // A program that isn't the one this Candela was built with isn't started.
    let wrong = Plan { program_sha256: Some("00".repeat(32)), ..plan(program.clone()) };
    let err = make(&wrong, &dir, &stock(), &|_, _, _| {}).unwrap_err();
    assert_eq!(err.problem, Problem::NoPatcher, "{}", err.text);
    assert!(!log.exists(), "the patcher never ran");
    // With its own SHA-256 it runs.
    let right = Plan { program_sha256: Some(dl::sha256_hex(&fs::read(&program).unwrap())), ..plan(program) };
    make(&right, &dir, &stock(), &|_, _, _| {}).unwrap();
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}

/// The downloads job: no patcher, no download; ASUS's saved image is used again
/// when it still is ASUS's (nothing is downloaded: the address is a closed port).
#[cfg(unix)]
#[test]
fn the_job_uses_the_saved_image_and_needs_the_bundled_patcher() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (tools, stock_file, patched_file) = fixtures("job");
    let (program, _) = fake_patcher(&tools, &stock_file, &format!("cp '{}' \"$4\"", patched_file.display()));
    let dir = temp_dir("job");
    let src = |patcher: Bundled| Sources {
        asus_url: format!("http://127.0.0.1:{port}/asus.zip"),
        asus_hosts: vec!["127.0.0.1".into()],
        plain_http: true,
        any_image: true,
        patcher: Some(patcher),
        patched_sha256: dl::sha256_hex(&patched()),
        ..Sources::default()
    };
    for none in [Bundled::NotThisSystem, Bundled::Missing { expected: tools.join(PROGRAM) }] {
        let err = dl::make_patched(&src(none), &dir, &|_, _, _| {}).unwrap_err();
        assert_eq!(err.problem, Problem::NoPatcher, "before any download: {}", err.text);
    }
    let here = Bundled::Here { program, sha256: None };
    // Nothing saved yet: ASUS's address is tried (and can't be reached).
    let err = dl::make_patched(&src(here.clone()), &dir, &|_, _, _| {}).unwrap_err();
    assert_eq!(err.problem, Problem::Offline, "{}", err.text);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(dl::ASUS_BIN), stock()).unwrap();
    let saved = dl::make_patched(&src(here), &dir, &|_, _, _| {}).unwrap();
    assert_eq!(saved.name, PATCHED_BIN);
    assert_eq!(files_in(&dir), [dl::ASUS_BIN, PATCHED_BIN]);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&tools);
}
