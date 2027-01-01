//! Candela: RGB lighting, a hardware monitor and game effects in one small service.

mod adapters;
// Lights for coding agents, and the command their hooks run (`candela agent`).
mod agents;
mod alerts;
mod ask;
mod audio;
mod audio_apps;
mod audio_link;
mod batteries;
mod calculated;
mod capture;
mod chroma;
mod companions;
mod components;
mod config;
mod dashboards;
mod desktop;
#[cfg(target_os = "linux")]
mod desktop_notify;
mod device_rules;
mod devices;
mod displays;
// Administrator rights on Windows, shared with the tray app and Setup (each
// program uses its part).
#[allow(dead_code)]
mod elevation;
mod fans;
mod game_hold;
mod game_icons;
mod game_keys;
mod gamelog;
mod games;
// The emergency service: a second process that rescues the fans and pumps when the
// service crashes or freezes.
mod guard;
mod hardware_claim;
mod history;
mod hotkeys;
mod hotplug;
// Reading other programs' files for the imports: shared readers.
mod import_files;
mod instance;
// The list of Candela's files in its program folder, shared with Setup: the
// updater adds what each update brings.
mod installed_files;
// Shared with the tray app.
mod instance_file;
mod listening;
// The local token programs on this PC sign in with: the service's side and
// Candela's own commands' (`candela token`, `candela open`).
mod local_token;
// The local token's file, shared with the tray app and Setup.
mod local_token_file;
mod gpu;
mod gpu_sensors;
mod gpu_bench;
mod gpu_test;
mod gpu_tune;
mod graphics_handles;
mod handback;
mod handoff;
mod keyboard;
mod keyboards;
mod language;
mod lcd;
mod lighting_import;
mod audio_import;
mod logging;
mod micfx;
mod micfx_host;
mod micfx_measure;
mod micfx_test;
mod micfx_watch;
mod micfx_who;
mod minecraft_file;
mod mixes;
mod monitor_light;
mod makers;
mod modules;
mod netlights;
// Shared with the tray app and Setup; the login task is a Windows thing.
#[cfg_attr(not(windows), allow(dead_code))]
mod login_task;
mod monitor;
mod sensor_parts;
mod gpu_slots;
mod mqtt;
mod nvml_ids;
mod probe;
mod osd;
mod packs;
mod pc_power;
mod pre_release;
mod profile_devices;
mod profile_settings;
mod profiles;
// The program picker: running programs and installed games.
mod programs;
#[cfg(windows)]
mod program_icons;
mod quick;
mod render;
// One file for problem reports (Settings → Expert, `candela report`).
mod report;
mod request_checks;
mod session_events;
mod sessions;
mod setup;
mod shared_files;
mod shutdown;
mod sleep_lighting;
mod sounds;
mod state;
mod supervise;
mod system;
// Tailscale on this PC, for listening on its address (web/tailscale.rs).
mod tailscale;
// Colour themes and the appearance settings of the website.
mod themes;
// CPU per thread and memory, for Settings → Expert, Diagnostics.
mod threads;
mod tray;
mod tray_temps;
mod triggers;
mod update;
// USB power saving of the Corsair hubs that hang with it: Windows only, so the
// registry rules are only tested elsewhere.
#[cfg_attr(not(windows), allow(dead_code))]
mod usb_power;
mod usb_reset;
mod vendor_startup;
mod vendors;
mod virtual_cable;
mod watched;
mod wavelink;
mod web;
mod winctl;

use anyhow::Context;
use config::{Config, OpenRgbServer, Overrides};
use state::{AppState, lock};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

const USAGE: &str = "\
Candela controls the lights, fans and screens in your PC, whichever brands they come from.

Usage: candela [command] [options]

Commands:
  (none)                 Run the service in this terminal
  open                   Start the service in the background if it isn't running,
                         then open the control website, signed in
  token                  Print the local token: programs on this PC send it as
                         `Authorization: Bearer <token>` to use the API
  install [--user]       Windows: start Candela at login (with administrator
                         rights, which RAM lighting, motherboard fans, the CPU
                         temperature and graphics card tuning need; --user:
                         without), start the tray app (candela-app.exe) at login,
                         and add a Start-menu shortcut to the app
  events [--all]         Show the game log: what War Thunder (and other games) sent,
                         what Candela made of it and which effects that started.
                         Keeps showing new lines until Ctrl+C (--all: from the
                         start of the file, not the last 40 lines)
  uninstall [--keep-shortcut]
                         Windows: undo `install` (settings are kept;
                         --keep-shortcut: only stop starting at login)
  probe [--json]         Show what Candela would do with the hardware on this PC
                         (every USB and HID device and the driver that would take
                         it, other lighting programs, SMBus and NVAPI) without
                         doing it: opens and writes nothing. `candela probe
                         --help` says more
  probe astral           Read ASUS Power Detector+ and the thermal map of ROG
                         Astral cards once, to compare with GPU Tweak III
                         (reads the card's chip, writes nothing)
  probe capture [--json] Check whether device capture works here (Windows: its
                         USB tracing, for a few seconds, from an administrator
                         command prompt); counts events, keeps no data, writes
                         nothing
  report [--out FILE]    Print a problem report for an issue: versions, devices and
                         their errors, settings and the log's parts, without
                         passwords, addresses, serial numbers and names. Sends
                         nothing. `candela report --help` says more
  theme reset            Put the control website's look back to Candela Light and
                         Dark, like the system, with custom CSS off (themes are
                         kept): asks the running service, or changes the
                         settings file when none runs. `candela theme --help`
                         says more
  keys check GAME FILE   Print what Candela reads from a game's key file: each
                         action with its keys, unknown key names, complete or
                         not. Reads only the file named. `candela keys --help`
                         says more
  gpu-stock              Put every graphics card back to its stock clocks and
                         voltage (offsets first, then the clock limit): asks the
                         running service, or writes them itself when none runs.
                         `candela gpu-stock --help` says more
  do ACTION [VALUE...]   Do what a hotkey does, from a script or from a shortcut of
                         the desktop's own: `candela do profile Gaming`.
                         `candela do --list` shows every action
  agent waiting|working|done|off [--name NAME]
                         Tell the running service what a coding agent does, for
                         its lights: for the hooks of Claude Code and Codex.
                         Prints nothing, exit code always 0
  update [--install]     Look for a newer version (--install: download it, check
                         its SHA-256 and put it into this program's folder; the
                         service uses it from its next start). Starts and
                         restarts nothing; exit code 0: newer version found or
                         installed, 3: up to date. `candela update --help` says more

Options:
  --background           Run without output, logging to the log file instead
                         (what the login task and `open` use)
  --config PATH          Configuration file
                         (default: <config dir>/candela/config.json)
  --bind ADDR            Address of the control website (default 127.0.0.1:7733)
  --fps N                Render rate (default 60)
  --demo                 Add virtual demo devices
  --no-hid               Don't use the native USB drivers
  --experimental         Also open devices whose drivers are untested
  --openrgb HOST[:PORT]  Take devices from an OpenRGB SDK server (repeatable)
  --web-dir DIR          Serve the website from DIR instead of the built-in copy
  --no-gpu-apply         Apply no graphics card values at this start (neither
                         Apply at start nor profiles' presets); a file named
                         no-gpu-apply next to the configuration does the same
  --open-local-api       Let every program on this PC use the API without the
                         local token, as before it (demo, development and test
                         runs only)
  -h, --help             Show this help
  -V, --version          Show the version

Command-line options apply to this run only; settings changed on the website
are saved to the configuration file.
";

/// What to do, from the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Run,
    Open,
    Install { user_only: bool },
    Events { all: bool },
    Uninstall { keep_shortcut: bool },
}

/// The parsed command line.
struct Cli {
    action: Action,
    config: Option<PathBuf>,
    overrides: Overrides,
    background: bool,
    /// Set by the updater: the process of the replaced version, to wait for.
    wait_pid: Option<u32>,
    /// Set by the updater: the version this run replaced.
    updated_from: Option<String>,
    /// Set by `candelaw`, which started the service again after a crash: the
    /// crashed run's exit code.
    after_crash: Option<i64>,
    /// Set when the service started itself again because the session's end it had
    /// handed everything back for was cancelled (`session_events::after_stop`).
    after_cancelled_end: bool,
}

/// The commands `--help` lists (the first word of each line under "Commands").
fn commands() -> Vec<&'static str> {
    let list = USAGE.split("\nCommands:\n").nth(1).and_then(|r| r.split("\n\n").next()).unwrap_or("");
    let mut out: Vec<&str> = list
        .lines()
        .filter_map(|l| l.strip_prefix("  "))
        .filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase()))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    out.dedup();
    out
}

/// One line for a command that doesn't exist, with the nearest one there is: the
/// whole help would push it out of sight.
fn unknown_command(typed: &str) -> String {
    let near = commands().into_iter().map(|c| (typos(typed, c), c)).filter(|(d, c)| *d <= 2 && *d < c.len()).min();
    match near {
        Some((_, c)) => format!("unknown command {typed}. Did you mean {c}? `candela --help` lists all."),
        None => format!("unknown command {typed}. `candela --help` lists all."),
    }
}

/// How many letters must be changed, added, removed or swapped with the next to
/// make `a` into `b`, case aside.
fn typos(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.to_lowercase().chars().collect(), b.to_lowercase().chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let other = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + other);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

fn parse_args() -> Result<Cli, String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut action = Action::Run;
    if let Some(first) = args.peek().filter(|a| !a.starts_with('-')) {
        action = match first.as_str() {
            "open" => Action::Open,
            "install" => Action::Install { user_only: false },
            "uninstall" => Action::Uninstall { keep_shortcut: false },
            "events" => Action::Events { all: false },
            other => return Err(unknown_command(other)),
        };
        args.next();
    }
    let mut path = None;
    let mut ov = Overrides::default();
    let mut background = false;
    let mut wait_pid = None;
    let mut updated_from = None;
    let mut after_crash = None;
    let mut after_cancelled_end = false;
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--background" => background = true,
            "--all" if matches!(action, Action::Events { .. }) => action = Action::Events { all: true },
            "--user" if matches!(action, Action::Install { .. }) => {
                action = Action::Install { user_only: true }
            }
            // The tray app's "Start with Windows" off: keep the Start-menu shortcut.
            "--keep-shortcut" if matches!(action, Action::Uninstall { .. }) => {
                action = Action::Uninstall { keep_shortcut: true }
            }
            "--config" => path = Some(PathBuf::from(value("--config")?)),
            "--bind" => ov.bind = Some(value("--bind")?),
            "--fps" => {
                ov.fps = Some(
                    value("--fps")?
                        .parse()
                        .map_err(|_| "--fps needs a number".to_string())?,
                )
            }
            "--demo" => ov.demo = true,
            "--no-hid" => ov.no_hid = true,
            "--experimental" => ov.experimental = true,
            "--no-gpu-apply" => ov.no_gpu_apply = true,
            "--open-local-api" => ov.open_local_api = true,
            // Hidden: no emergency service (a debugger), or one in a demo (tests).
            guard::NO_GUARD_ARG => ov.no_guard = true,
            guard::DEMO_ARG => ov.guard_on_demo = true,
            "--openrgb" => {
                let v = value("--openrgb")?;
                let (host, port) = match v.rsplit_once(':') {
                    Some((h, p)) => (
                        h.to_string(),
                        p.parse().map_err(|_| format!("bad port in {v}"))?,
                    ),
                    None => (v, 6742),
                };
                ov.openrgb.push(OpenRgbServer {
                    host,
                    port,
                    enabled: true,
                });
            }
            "--web-dir" => ov.web_dir = Some(PathBuf::from(value("--web-dir")?)),
            // Added by the updater when it restarts the service (not for people).
            update::WAIT_PID_ARG => wait_pid = value(update::WAIT_PID_ARG)?.parse().ok(),
            update::UPDATED_FROM_ARG => updated_from = Some(value(update::UPDATED_FROM_ARG)?),
            // Added by candelaw when it starts the service again (not for people).
            "--after-crash" => after_crash = value("--after-crash")?.parse().ok(),
            session_events::AFTER_CANCELLED_END_ARG => after_cancelled_end = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("candela {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => return Err(format!("unknown option {other}\n\n{USAGE}")),
        }
    }
    Ok(Cli {
        action,
        config: path,
        overrides: ov,
        background,
        wait_pid,
        updated_from,
        after_crash,
        after_cancelled_end,
    })
}

fn main() {
    // Windows, first of all: a DLL asked for by name comes from System32 only, never
    // from the working folder or `PATH`, which the account's own programs can change
    // while this one may run with administrator rights (its login task). (It can't
    // fail on the Windows versions Candela runs on.)
    #[cfg(windows)]
    let _ = elevation::restrict_dll_search(false);
    // `candela agent …`: run by a coding agent's hooks at every step, so before
    // anything that takes time. Always 0: another code may stop the agent.
    if std::env::args_os().nth(1).is_some_and(|a| a == "agent") {
        agents::cli::command(&std::env::args_os().skip(2).map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>());
        std::process::exit(0);
    }
    // NVIDIA's I²C calls, in a process of their own started by the service (not for
    // people; `candela_smbus::card_bus`). It is ended after the service at a shutdown,
    // so the lighting can be handed back through it.
    #[cfg(windows)]
    if std::env::args_os().nth(1).is_some_and(|a| a == candela_smbus::card_bus::ARG) {
        guard::end_after_the_service();
        candela_smbus::card_bus::helper::main();
        return;
    }
    // Before any thread starts: Unix only lets the local time zone be read then.
    gamelog::init_local_time();
    candela_games::files::go_by_rights();
    #[cfg(windows)]
    windows_helpers();
    // HTTPS (updates) uses rustls with ring.
    let _ = update::crypto_provider().install_default();
    // `candela update`: the one-shot updater, which never starts the service.
    if std::env::args().nth(1).as_deref() == Some("update") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(update::command(&args));
    }
    // Run from the old program by an update's restart (not for people).
    if std::env::args_os().nth(1).is_some_and(|a| a == update::RESTART_HELPER_ARG) {
        std::process::exit(update::restart_helper());
    }
    // The emergency service, started by the service (not for people); after the
    // rules for files above, since it may run with administrator rights.
    if std::env::args().nth(1).as_deref() == Some(guard::ARG) {
        std::process::exit(guard::command(&std::env::args().skip(2).collect::<Vec<_>>()));
    }
    // Run by `candelaw` after a service that ended without handing its fans back (not
    // for people).
    if std::env::args().nth(1).as_deref() == Some(fans::leftover::ARG) {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(fans::leftover::command(&args));
    }
    // The GPU stability test's load, started by the service in a process of its
    // own (not for people; `gpu_test.rs`).
    if std::env::args().nth(1).as_deref() == Some(candela_gputest::protocol::WORKER_ARG) {
        std::process::exit(candela_gputest::worker::main());
    }
    // The benchmark's work, likewise (`gpu_bench.rs`).
    if std::env::args().nth(1).as_deref() == Some(candela_gputest::bench::WORKER_ARG) {
        std::process::exit(candela_gputest::bench::main());
    }
    // `candela probe`: read-only, never starts the service.
    if std::env::args().nth(1).as_deref() == Some("probe") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(probe::command(&args));
    }
    // `candela gpu-stock`: every graphics card back to stock, with or without the
    // service.
    if std::env::args().nth(1).as_deref() == Some("gpu-stock") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(gpu::emergency::command(&args));
    }
    // `candela do`: a quick control action, through the running service.
    if std::env::args().nth(1).as_deref() == Some("do") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(quick::command::run(&args));
    }
    // `candela token`: the local token, for scripts on this PC.
    if std::env::args().nth(1).as_deref() == Some("token") {
        std::process::exit(token_command(&std::env::args().skip(2).collect::<Vec<_>>()));
    }
    // `candela theme reset`: the way back from a theme, with or without the service.
    if std::env::args().nth(1).as_deref() == Some("theme") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(themes::cli::command(&args));
    }
    // `candela keys check`: what Candela reads from a game's key file.
    if std::env::args().nth(1).as_deref() == Some("keys") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(game_keys::cli::command(&args));
    }
    // `candela report`: the problem report, with or without the service.
    if std::env::args().nth(1).as_deref() == Some("report") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(report::cli::command(&args));
    }
    let cli = match parse_args() {
        Ok(cli) => cli,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };
    let result = match cli.action {
        // A new version on trial after an update that fails puts the old one back.
        Action::Run => update::trial_guard(|| run(cli)),
        Action::Open => open(&cli),
        Action::Install { .. } | Action::Uninstall { .. } => setup(cli.action),
        Action::Events { all } => gamelog::show(&gamelog::path(), if all { None } else { Some(40) }),
    };
    if let Err(e) = result {
        tracing::error!("{e:#}");
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

/// What `candela.exe` does before reading its command line on Windows:
/// - double-clicked (no arguments, a console window of its own) next to the tray
///   app, it opens the app instead of running the service in that window;
/// - `--stop-services NAME...`, `--autostart-task on|off`, `--micfx-host JOB
///   [MICROPHONE]`, `--usb-power-saving-off VID:PID`, `--usb-reset INSTANCE`,
///   `--keyboard-layout JOB` and `--restart-via-task PID` are run by the service itself
///   (the first six with administrator rights) and exit when done; `--log-window` is the
///   log window ("Show terminal"), which runs
///   until the service stops feeding it; `--restore-mixes` (Candela's uninstaller, as the user) puts back the
///   programs' Windows levels the audio mixes changed, and `--restore-startups` other programs' start with
///   Windows (see vendor_startup.rs).
#[cfg(windows)]
fn windows_helpers() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--stop-services") => std::process::exit(winctl::stop_services_command(&args[1..])),
        // A Corsair hub's USB power saving turned off, with administrator rights
        // (see usb_power.rs).
        Some(usb_power::HELPER_ARG) => std::process::exit(usb_power::helper_command(&args[1..])),
        // A hung Corsair hub's USB connection reset, with administrator rights (see
        // usb_reset.rs).
        Some(usb_reset::HELPER_ARG) => std::process::exit(usb_reset::helper_command(&args[1..])),
        // Audio effects: Candela's audio plugin on a microphone, with
        // administrator rights (see micfx_host).
        Some(micfx_host::ARG) => std::process::exit(micfx_host::helper(&args[1..])),
        // Audio mixes: the uninstaller puts back the Windows levels they changed
        // (as the user, once the service has stopped; see mixes.rs).
        Some("--restore-mixes") => std::process::exit(mixes::restore_command()),
        // Other programs' start with Windows that "Stop and keep off" turned off: the
        // uninstaller turns it back on (see vendor_startup.rs).
        Some("--restore-startups") => std::process::exit(vendor_startup::restore_command(&args[1..])),
        // Keyboard layouts: one put on the PC or taken away, with administrator rights
        // (see keyboard/jobs.rs); the uninstaller takes them all away with it.
        Some(keyboard::jobs::ARG) => std::process::exit(keyboard::helper(&args[1..])),
        // "Show terminal": the log window, fed by the service (see logging.rs).
        Some(logging::LOG_WINDOW_ARG) => std::process::exit(logging::log_window()),
        // Settings → This PC and Setup, run with administrator rights: only this
        // account's login task (see login_task.rs), pointing at this copy.
        Some("--autostart-task") => {
            let ok = match args.get(1).map(String::as_str) {
                // Never from a folder the account can change without administrator
                // rights (see elevation.rs).
                Some("on") => match admin_task_refusal() {
                    Some(why) => {
                        eprintln!("error: {why}");
                        false
                    }
                    None => desktop::create_login_task()
                        .map_err(|e| eprintln!("error: {e:#}"))
                        .is_ok(),
                },
                Some("off") => {
                    desktop::delete_login_task()
                        .map_err(|e| eprintln!("error: {e:#}"))
                        .is_ok()
                        && !winctl::login_task_exists()
                }
                _ => false,
            };
            std::process::exit(i32::from(!ok));
        }
        Some("--restart-via-task") => {
            let pid = args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0);
            let code = i32::from(winctl::restart_via_task(pid).is_err());
            std::process::exit(code);
        }
        None if winctl::owns_console() => {
            if let Some(app) = std::env::current_exe().ok().map(|e| e.with_file_name("candela-app.exe"))
                && app.is_file()
                && winctl::spawn_detached(&app, &[]).is_ok()
            {
                std::process::exit(0);
            }
        }
        _ => {}
    }
}

/// `candela token`: prints the local token from its file (see `local_token.rs`).
fn token_command(args: &[String]) -> i32 {
    if let Some(arg) = args.first() {
        if arg == "-h" || arg == "--help" {
            println!(
                "Usage: candela token\n\nPrints the local token. Programs on this PC send it as \
                 `Authorization: Bearer <token>` to use Candela's API (see docs/develop/api/README.md). Only \
                 this account can read it; Settings › Connections makes a new one."
            );
            return 0;
        }
        eprintln!("error: unknown option {arg} (candela token --help)");
        return 2;
    }
    match token_text(instance::local_data().as_deref()) {
        Ok(token) => {
            println!("{token}");
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// The token in the file under `local_data`, or why it can't be read.
fn token_text(local_data: Option<&std::path::Path>) -> Result<String, String> {
    let local = local_data.ok_or("this account has no local app-data folder, so there is no local token")?;
    let path = local_token_file::path(local);
    local_token_file::read(local).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!(
            "there is no local token at {} yet: the Candela service makes it when it starts (run `candela open`)",
            path.display()
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "cannot read the local token at {}: only the Windows account (or user) Candela runs as can read it",
            path.display()
        ),
        _ => format!("cannot read the local token at {}: {e}", path.display()),
    })
}

/// Whether a run with settings file `config` (`--config`) is the account's own
/// service (see instance.rs).
fn own_service(config: Option<&PathBuf>) -> bool {
    config.is_none_or(|p| *p == Config::default_path())
}

/// `candela open`.
fn open(cli: &Cli) -> anyhow::Result<()> {
    let path = cli.config.clone().unwrap_or_else(Config::default_path);
    // The service recovers a file that can't be read; until then the default address.
    let config = Config::load(&path).unwrap_or_else(|e| {
        eprintln!("warning: {e:#}");
        Config::default()
    });
    // The account's own service: wherever its instance file says it listens, and
    // only once it proves it knows the file's secret (another account's program may
    // have taken the address). A `--bind` or another settings file: that address.
    if own_service(cli.config.as_ref())
        && cli.overrides.bind.is_none()
        && let Some(local) = instance::local_data()
    {
        return instance::open(&local);
    }
    desktop::open(&cli.overrides.bind(&config), cli.config.as_deref())
}

/// Why this copy's login task can't start it with administrator rights: the
/// account can change its folder without them (see elevation.rs).
#[cfg(windows)]
fn admin_task_refusal() -> Option<elevation::TaskRefusal> {
    let exe = std::env::current_exe().ok()?;
    elevation::admin_task_refusal(exe.parent()?)
}

/// `candela install` or `candela uninstall`.
#[cfg(windows)]
fn setup(action: Action) -> anyhow::Result<()> {
    // The login task, with administrator rights: checked before Windows asks.
    if action == (Action::Install { user_only: false })
        && let Some(why) = admin_task_refusal()
    {
        anyhow::bail!("{why} (`candela install --user` sets up starting without them)");
    }
    let notes = match action {
        Action::Install { user_only } => desktop::install(user_only)?,
        Action::Uninstall { keep_shortcut } => desktop::uninstall(keep_shortcut)?,
        Action::Run | Action::Open | Action::Events { .. } => Vec::new(),
    };
    for n in notes {
        println!("{n}");
    }
    Ok(())
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn setup(_action: Action) -> anyhow::Result<()> {
    anyhow::bail!(
        "install/uninstall are for Windows; on Linux, run `candela --background` from a \
         systemd user service (see docs/guide/install-linux.md)"
    )
}

#[cfg(target_os = "macos")]
fn setup(_action: Action) -> anyhow::Result<()> {
    anyhow::bail!(
        "install/uninstall are for Windows; on macOS, run `candela --background` from a \
         launchd agent in ~/Library/LaunchAgents (see README.txt)"
    )
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let Cli {
        config: path,
        overrides,
        background,
        wait_pid,
        updated_from,
        after_crash,
        after_cancelled_end,
        ..
    } = cli;
    logging::init(background);
    supervise::install_panic_hook();
    if let Some(code) = after_crash {
        tracing::warn!("started again after a crash (exit code {:#x})", code as u32);
    }
    if let Some(pid) = wait_pid {
        // Restarted by an update: the old version is still handing devices back.
        tracing::info!("waiting for the previous version (process {pid}) to finish");
        update::wait_for_exit(pid, Duration::from_secs(30));
    }
    // The account's own service runs once per account (see instance.rs): a second
    // one stops here, before it changes anything. After an update (also one the
    // update's helper started, which has only `--updated-from`) it waits longer,
    // and for as long as the version it replaces still runs: never stopping early.
    let own = own_service(path.as_ref());
    let local_data = own.then(instance::local_data).flatten();
    let after_update = wait_pid.is_some() || updated_from.is_some();
    let replaced_runs = || wait_pid.is_some_and(update::process_alive);
    let Ok(_claim) = instance::claim_own(own, local_data.as_deref(), after_update, replaced_runs) else {
        return Ok(());
    };
    // And one service per computer drives the hardware, whatever its account or
    // settings file (see hardware_claim.rs): with fast user switching another
    // account's service may run. A second one stops here too, saying whose it is.
    let Ok(_hardware) = hardware_claim::claim_for_service(after_update, replaced_runs) else {
        return Ok(());
    };
    // An earlier update: undone if cut short or failed, else on trial or done.
    if !update::starting() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        winctl::refresh_installed_version(env!("CARGO_PKG_VERSION"));
        // On a thread of its own: reading shortcuts goes through the shell, and
        // nothing here waits for it.
        let _ = std::thread::Builder::new().name("start-menu".into()).spawn(desktop::remove_old_game_log_entries);
    }
    if let Some(v) = &updated_from {
        tracing::info!("updated from {v} to {}", env!("CARGO_PKG_VERSION"));
    }
    if after_cancelled_end {
        tracing::info!("started again: the shutdown or sign-out was cancelled after Candela had handed everything back");
    }
    // Windows: closed after ordinary programs at a shutdown or sign-out, so fan
    // control, alerts and the temperature shutdown run until Candela's own turn.
    session_events::shut_down_last();

    let path = path.unwrap_or_else(Config::default_path);
    // A file that can't be read is moved aside, not a reason not to start.
    let (mut config, loaded) = config::load_for_service(&path)?;
    guard::start(&path, &overrides, overrides.demo(&config));
    // Before any device is opened.
    #[cfg(windows)]
    candela_smbus::card_bus::use_a_process(guard::process_may_start);
    config.ensure_profiles();
    // Choices of "Belongs to" the API would refuse (a file edited by hand).
    let dropped = sensor_parts::clean(&mut config.sensor_parts);
    if !dropped.is_empty() {
        tracing::warn!("sensors' parts: {} choices dropped, as the API would refuse them: {dropped:?}", dropped.len());
    }
    let dropped = sensor_parts::clean_cards(&mut config.graphics_cards);
    if !dropped.is_empty() {
        tracing::warn!("graphics cards' settings: {} dropped, as the API would refuse them: {dropped:?}", dropped.len());
    }
    // NVIDIA sensor ids saved by earlier versions name the card by NVML's number.
    nvml_ids::migrate(&mut config);
    if config.developer.debug_log {
        logging::set_debug(true);
    }
    if config.developer.console
        && let Err(e) = logging::set_console(true)
    {
        tracing::warn!("{e}");
    }
    let bind = overrides.bind(&config);
    // Listening comes before any device is opened, so a service that can't listen
    // stops without touching one. The default address gives way to the next free
    // port (another account's Candela may have it); one set with `--bind` or in the
    // settings doesn't. One saved in the settings that can't be had at all gives way
    // to this PC only, so fans and alerts still run (`listening.rs`).
    let saved = overrides.bind.is_none() && config.bind != Config::default().bind;
    let strict = overrides.bind.is_some() || saved;
    let (listener, fallback) = listening::listen(&bind, strict, saved)?;
    listening::remember(fallback);
    let addr = listener.local_addr()?;
    // Where the tray app and `candela open` find this account's service.
    let _published = instance::publish_own(local_data.as_deref(), addr);
    tracing::info!("configuration: {}", path.display());

    let open_local_api = overrides.open_local_api;
    let state = AppState::new(config, path, overrides);
    // Programs on this PC sign in with the account's token (see local_token.rs),
    // before the website answers anything.
    if open_local_api {
        tracing::warn!(
            "--open-local-api: every program on this PC can use Candela's API without the local token (for demo, development and test runs only)"
        );
    } else {
        match instance::local_data() {
            Some(local) => {
                let (token, file) = local_token::load(&local);
                state.local_token.require(token, file);
            }
            None => {
                tracing::warn!(
                    "this account has no local app-data folder: no program on this PC can sign in to Candela's API in this run"
                );
                state.local_token.require(local_token::unknown(), None);
            }
        }
    }
    // Where Candela's Minecraft mod finds this service (see minecraft_file.rs).
    state.minecraft_file.set_place(local_data.as_deref(), addr);
    game_keys::keep_places_in(local_data.as_deref());
    let held = loaded.held();
    state.config_store.loaded(loaded);
    state.game_log.start(gamelog::path());
    tracing::info!("game log: {}", gamelog::path().display());
    state.updates.set_updated_from(updated_from);
    state.save_config();
    // Closing the log window ("Show terminal") turns the setting off.
    let weak = Arc::downgrade(&state);
    logging::on_window_closed(move || {
        if let Some(st) = weak.upgrade() {
            lock(&st.config).developer.console = false;
            st.save_config();
        }
    });
    {
        let brightness = lock(&state.config).brightness;
        lock(&state.engine).set_master_brightness(brightness);
        let mut ps = lock(&state.profile);
        let name = ps.active.clone();
        if let Err(e) = state.run_profile(&mut ps, &name) {
            tracing::warn!("profile {name:?} is invalid: {e}");
        }
    }
    // Components (fans of known controllers, made or installed by the user) before
    // the controllers that use them open.
    components::reload(&state);
    // The motherboard's fan headers (Super I/O): what a crash left taken over is
    // handed back before any device opens, start-up delay or not (7.6 of
    // docs/protocols/super-io.md); their saved settings sit next to the
    // configuration. Native drivers off (or `--no-hid`) leave the hardware alone.
    hand_back_motherboard_fans(&state);
    // What an earlier run left on USB, before any device opens; then the emergency
    // service is followed.
    guard::at_start(&state);
    // What memory-stick searches did in this boot is kept (`memo_place`), so a
    // restart of the service in the same boot doesn't search the bus again.
    if let Some(dir) = state.config_path.parent() {
        let boot = gpu::marker::Boot::current();
        // Corsair's older Asetek coolers whose Corsair driver hung in this boot (the
        // marks in `candela_drivers::asetek::MARK_FILE`) are left alone until the PC
        // restarts.
        candela_drivers::asetek::set_mark_place(dir, mark_start(&boot), candela_games::files::write_private);
        candela_smbus::dram_lighting::set_memo_place(memo_place(dir, &boot));
    }
    // Before a device is opened: its worker is told when nothing goes through its handle
    // any more, whatever its driver says of it. When a write timed out, the device's USB
    // power values are logged too.
    candela_drivers::hid_util::on_dead_handle(|dead| {
        #[cfg(windows)]
        if let candela_drivers::hid_util::Dead::TimedOut(path) = dead {
            usb_power::log_values(path);
        }
        devices::handle_dead(dead);
    });
    // Started with Windows: the start-up delay, if one is set, before any device is
    // opened (the website answers meanwhile). The presence check starts after it, too.
    let delay = if background { startup_delay(&lock(&state.config).startup) } else { None };
    let plugged_in = match delay {
        Some(wait) => {
            tracing::info!("started at sign-in: opening the devices in {} s", wait.as_secs());
            let st = Arc::clone(&state);
            std::thread::Builder::new()
                .name("startup-delay".into())
                .spawn(move || {
                    let until = std::time::Instant::now() + wait;
                    while std::time::Instant::now() < until && !st.shutdown.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    if !st.shutdown.load(Ordering::SeqCst) {
                        let plugged_in = hotplug::before_the_first_search(&st);
                        for n in st.rescan() {
                            tracing::info!("{n}");
                        }
                        hotplug::spawn(st, plugged_in);
                    }
                })
                .context("starting the start-up delay")?;
            None
        }
        None => {
            let plugged_in = hotplug::before_the_first_search(&state);
            state.rescan();
            Some(plugged_in)
        }
    };
    // The accent colour, for lighting that shows it (idle while none does).
    themes::accent::spawn(Arc::clone(&state));
    // The render thread, started again should it panic.
    let render = supervise::spawn_render(Arc::clone(&state)).context("starting the render thread")?;
    monitor::spawn(Arc::clone(&state));
    graphics_handles::watch();
    // A USB trace session a killed run left behind stops tracing now.
    capture::stop_stale_trace();
    // Fan control. On shutdown the managed channels get their exit settings first
    // (`session_events::hand_back` below).
    fans::spawn(Arc::clone(&state));
    // Devices plugged in, unplugged and due to be opened again; waking from sleep.
    if let Some(plugged_in) = plugged_in {
        hotplug::spawn(Arc::clone(&state), plugged_in);
    }
    handoff::spawn(Arc::clone(&state));
    // Windows: the session's end, sleep, the screen and the lock.
    session_events::spawn(Arc::clone(&state));
    for e in games::spawn_all(&state).errors {
        match e.split_once(": ") {
            Some((file, why)) => tracing::warn!("adapter {file:?}: {why}"),
            None => tracing::warn!("adapter: {e:?}"),
        }
    }
    profiles::spawn(Arc::clone(&state));
    // Graphics card and RAM lighting holds still while a game runs.
    game_hold::spawn(Arc::clone(&state));
    // Programs that start with a game.
    companions::spawn(Arc::clone(&state));
    // Alert rules: a sensor too hot, a pump stopped; notify, switch, shut down.
    alerts::spawn(Arc::clone(&state));
    // Other lighting programs the user keeps from starting with Windows: looked at
    // again when they start or update (Windows; idle while there are none).
    vendor_startup::spawn(Arc::clone(&state));
    // Sensor history: chosen readings logged every second to the data folder.
    // The games' records are kept there too, and made on its thread.
    history::start(&state, history::folder(own, &state.config_path), history::OPEN_AGAIN);
    if after_cancelled_end {
        state.history.event(
            history::EventKind::Power,
            "end_cancelled",
            "The shutdown or sign-out was cancelled after Candela had handed the devices back: Candela took them back",
            None,
        );
    }
    let started = match after_crash {
        Some(_) => format!("Candela {} started again after a crash", env!("CARGO_PKG_VERSION")),
        None => format!("Candela {} started", env!("CARGO_PKG_VERSION")),
    };
    state.history.event(history::EventKind::Service, "started", started, None);
    update::spawn(Arc::clone(&state));
    if held {
        // Another program holds the settings file: once it can be read, Candela
        // starts again and loads it, as at any start (nothing was saved meanwhile).
        let st = Arc::downgrade(&state);
        config::watch_held(state.config_path.clone(), config::HELD_LOOK, move || {
            let Some(st) = st.upgrade() else { return };
            match update::Restart::again() {
                Ok(restart) => *lock(&st.restart) = Some(restart),
                Err(e) => tracing::error!("Candela can't start again to load its settings: {e}"),
            }
            st.stop.notify_one();
        });
    }
    makers::spawn(Arc::clone(&state));
    netlights::keep_changes(&state);
    // A search of the automatic tuning that a crash ended: stock goes back on the
    // card first, and "Apply at start" skips this once.
    gpu_tune::recover(&state);
    // GPU values only if the user turned on "Apply at start"; otherwise no GPU
    // driver is even opened until the GPU page asks.
    gpu::start(&state);
    // The on-screen display, when it is on (Windows).
    osd::apply(&state);
    // Global hotkeys, the on-screen display's key among them (Windows).
    hotkeys::start(&state);
    // Home Assistant over MQTT, when it is on.
    mqtt::apply(&state);
    // Elgato Wave Link: re-arming its effects after sign-in and wake (Windows), when
    // its module is installed.
    wavelink::start(&state);
    // Candela's microphone effects: each microphone's settings where Candela's
    // audio plugin on it reads them (Windows).
    micfx::sync(&state);
    // A message when a microphone's effects dropped off: looks a while after the
    // start, after a wake and when a device came (Windows).
    micfx_watch::start(&state);
    // Audio mixes: what a crash left changed goes back, and the channels start
    // (while the Audio effects module is installed).
    mixes::apply(&state);
    // Programs' outputs, ChatMix and game profiles: what a crash left turned
    // down goes back; the thread waits until one of them is used.
    audio_apps::spawn(Arc::clone(&state));
    // What profiles set on the monitors (HDR, refresh rate): what a crash or a
    // shutdown left changed goes back first.
    displays::spawn(&state);
    profile_devices::changed(&state);
    // The GPU stability test, when its module is installed: runs a crash left
    // open are counted, and the crash watcher starts.
    gpu_test::sync(&state);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let served = runtime.block_on(async {
        // Games that light the devices: the endpoints run on this runtime.
        state.chroma.apply(&lock(&state.config).games.game_lighting());
        // Copies of the game libraries from an older version: replaced (detached).
        drop(tokio::task::spawn_blocking(chroma::library::refresh));
        let listener = tokio::net::TcpListener::from_std(listener)
            .with_context(|| format!("cannot listen on {addr}"))?;
        update::serving(listener.local_addr().ok());
        tracing::info!("control website: {}", desktop::ui_url(&addr.to_string()));
        // Started: a configuration file that loaded cleanly is the next fallback.
        state.config_store.keep_last_good();
        // Windows: Candela's icon in the notification area comes with the service
        // (the Candela app's icon; see tray.rs).
        if background && lock(&state.config).tray_icon {
            tray::ensure_app();
        }
        // Somebody starts it again after a crash, however it was started.
        watched::ensure(Arc::clone(&state), background);
        // With each connection's address, so actions that only make sense from this
        // PC (administrator rights, ending programs) can refuse other computers. Once
        // told to stop, connections get a moment to finish, never more: the devices
        // are handed back after this.
        web::serve_service(
            listener,
            Arc::clone(&state),
            shutdown_signal(Arc::clone(&state)),
            web::STOP_GRACE,
        )
        .await?;
        anyhow::Ok(())
    });

    tracing::info!("shutting down");
    // Saves still waiting are written before anything else can go wrong.
    state.flush_config();
    state.shutdown.store(true, Ordering::SeqCst);
    // Fans first: their exit settings before anything else is handed back.
    state.devices.hand_back_fans(Duration::from_secs(3));
    // The graphics cards' fans back to the cards' own control.
    fans::gpu::hand_back(&state, "Candela is stopping", true);
    // The emergency service hears that the fans are handed back.
    guard::handed_back(&state);
    // The history's last seconds and minutes to its files.
    state.history.event(history::EventKind::Service, "stopped", "Candela stopped", None);
    state.history.close();
    // A game that still runs goes on in its record when Candela is back.
    state.sessions.save();
    // A running device capture is stopped and saved.
    capture::shutdown(&state);
    // A running GPU test stops (its step without a verdict); the watcher ends.
    gpu_test::shutdown(&state);
    state.chroma.shutdown();
    state.osd.shutdown();
    // The keys go back to Windows, and a microphone hold to talk left muted is on again.
    hotkeys::stop(&state);
    // Home Assistant hears "offline" (waits up to 2 seconds for the broker).
    state.mqtt.shutdown();
    let _ = render.join();
    lock(&state.screen).shutdown();
    state.sounds.shutdown();
    state.audio.shutdown();
    // A test recording stops; a comparison take's microphone gets its effects
    // back.
    state.micfx_test.shutdown(&state);
    state.micfx_measure.shutdown(&state);
    // ChatMix and game profiles stop: every program's level ChatMix turned down
    // and what a game profile set go back.
    state.audio_apps.stop(&state);
    // The monitors get back what they had before a profile set them; when the
    // session ends, at the next start.
    state.displays.end(state.session.is_ending());
    // Audio mixes stop: every program's Windows level they changed goes back, after a
    // level moved in Windows' Volume mixer was taken into the settings.
    mixes::stop(&state);
    // The Wave Link connection closes; an effect being re-armed is switched back on
    // first.
    state.wavelink.shutdown();
    // Ends script adapters' processes, which would otherwise outlive the service.
    games::stop_all(&state);
    // Then the LCD screens (an ASUS panel to a wallpaper, a Lian Li AIO to its own
    // screen; one stuck in a slow start is not waited for long) and the lighting.
    // Waits for a hand-back the session's end started, if one runs.
    session_events::hand_back(&state, Duration::from_secs(3), Duration::from_secs(10));
    // Nothing goes to an NVIDIA card's I²C port any more. Before this process ends, so
    // the program file is free for whoever waits for that (an update, Setup).
    candela_smbus::card_bus::end();
    state.flush_config();
    runtime.shutdown_timeout(Duration::from_secs(1));
    // Stopped for the session's end: Windows ends the process now, unless the end
    // was cancelled; then the service starts again and takes everything back.
    if session_events::after_stop(&state) {
        if let Err(e) = session_events::start_again() {
            tracing::error!("Candela could not be started again: {e}");
            return Err(e).context("starting again after a cancelled shutdown");
        }
        return served;
    }
    if let Some(restart) = lock(&state.restart).take() {
        tracing::info!("{}", if restart.is_update() { "starting the new version" } else { "starting again" });
        if let Err(e) = restart.run() {
            tracing::error!("the new version could not be started: {e}");
            return Err(e).context("restarting after the update");
        }
    }
    served
}

/// Sets where the motherboard fan headers' saved settings go, and hands back what
/// an earlier run left taken over (it opens nothing when nothing was).
fn hand_back_motherboard_fans(state: &AppState) {
    use candela_sensors::superio;
    let records = state.config_path.with_file_name(superio::RECORDS_FILE);
    superio::set_records_file(records.clone());
    let hid_on = {
        let cfg = lock(&state.config);
        state.overrides.hid(&cfg)
    };
    if hid_on {
        for note in superio::recover_at_start() {
            tracing::warn!("motherboard fans: {note}");
        }
    } else if records.exists() {
        tracing::warn!(
            "motherboard fans: headers Candela had taken over stay as they are while native drivers are off; \
             turn them on to hand the headers back to the board"
        );
    }
}

/// Resolves on Ctrl+C (or SIGTERM on Unix) and tells long-lived connections to close.
/// How long to wait before opening the devices: the start-up delay, when one is
/// set and this run began at sign-in (Windows: within two minutes of it).
fn startup_delay(startup: &config::StartupConfig) -> Option<Duration> {
    let delay = startup.delay_s.min(config::MAX_STARTUP_DELAY_S);
    if delay == 0 {
        return None;
    }
    #[cfg(windows)]
    let at_sign_in = system::win::seconds_since_logon().is_some_and(|s| s < 120);
    #[cfg(not(windows))]
    let at_sign_in = false;
    at_sign_in.then(|| Duration::from_secs(u64::from(delay)))
}

async fn shutdown_signal(state: Arc<AppState>) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    // Windows: closing the console window (or Ctrl+Break) also hands the devices
    // back; Windows allows about five seconds for it.
    #[cfg(windows)]
    let terminate = async {
        use tokio::signal::windows::{ctrl_break, ctrl_close};
        match (ctrl_close(), ctrl_break()) {
            (Ok(mut close), Ok(mut brk)) => {
                tokio::select! {
                    _ = close.recv() => {}
                    _ = brk.recv() => {}
                }
            }
            (Ok(mut close), Err(_)) => {
                close.recv().await;
            }
            _ => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(any(unix, windows)))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
        // An update or `POST /api/shutdown` asks the service to stop.
        _ = state.stop.notified() => {}
    }
    state.shutdown.store(true, Ordering::SeqCst);
    state.shutdown_notify.notify_waiters();
}

/// This start of the PC for the Asetek coolers' marks: the whole value, as the file
/// keeps it, and its own comparison ([`gpu::marker::Boot::same`]), so a shutdown with
/// Fast Startup counts as a new start and no change of the clock does.
fn mark_start(boot: &gpu::marker::Boot) -> candela_drivers::asetek::MarkStart {
    candela_drivers::asetek::MarkStart { now: serde_json::to_value(boot).unwrap_or_default(), same: same_start }
}

/// Where the memory sticks' memo of this boot's DDR5 searches is kept (7.1 of
/// docs/protocols/dram-lighting.md). Windows with administrator rights: a value of
/// the machine's registry key that lives in memory only
/// ([`candela_gpu::boot::machine_value`]): every account's service reads it, and only
/// a restart or a full shutdown drops it, so nothing is compared; the file an older
/// version kept next to the settings is taken over once. Writing it takes those
/// rights. Without them (PawnIO's default access list refuses such a service the
/// memory bus, but that list can be replaced: docs/research/windows-system.md), and
/// on every other system: a file next to the settings, kept with this boot.
fn memo_place(dir: &std::path::Path, boot: &gpu::marker::Boot) -> candela_smbus::dram_lighting::MemoPlace {
    #[cfg(windows)]
    let store = elevation::is_elevated();
    #[cfg(not(windows))]
    let store = false;
    memo_place_for(dir, boot, store)
}

/// [`memo_place`]: the machine's key when `store` (Windows with administrator
/// rights), otherwise the file next to the settings.
fn memo_place_for(dir: &std::path::Path, boot: &gpu::marker::Boot, store: bool) -> candela_smbus::dram_lighting::MemoPlace {
    use candela_smbus::dram_lighting::MemoPlace;
    if store {
        MemoPlace::Store { read: read_memo, write: write_memo, older: Some((dir.to_path_buf(), memo_boot(boot))) }
    } else {
        MemoPlace::File { dir: dir.to_path_buf(), boot: memo_boot(boot) }
    }
}

/// The name of the memory sticks' memo in the machine's registry key.
const MEMO_VALUE: &str = "dram-lighting-boot";

/// The memo in the machine's key (Windows; elsewhere there is none).
fn read_memo() -> Option<String> {
    candela_gpu::boot::machine_value(MEMO_VALUE)
}

/// Writes the memo into the machine's key (Windows; elsewhere refused).
fn write_memo(text: &str) -> std::io::Result<()> {
    candela_gpu::boot::set_machine_value(MEMO_VALUE, text)
}

/// This boot for the memory sticks' memo file: the whole value, as the file keeps
/// it, and the file's own comparison ([`same_memo_boot`]).
fn memo_boot(boot: &gpu::marker::Boot) -> candela_smbus::dram_lighting::MemoBoot {
    candela_smbus::dram_lighting::MemoBoot { now: serde_json::to_value(boot).unwrap_or_default(), same: same_memo_boot }
}

/// Two start times of the PC this close are the same boot for a memory sticks' memo
/// file without a boot id.
const MEMO_SAME_START_MS: u64 = 5_000;

/// Whether the boot a memory sticks' memo file keeps (`kept`, the file last written
/// at `written`) is this one (`now`); `None` when one isn't a boot or there is
/// nothing to go by (the memo then counts). Linux's files: by the kernel's boot id. A
/// file without one (on Windows, the time the PC started only): the same boot when
/// its start time is within 5 s of this boot's, or the file was last written at or
/// after this boot's start (a file of an earlier boot was written before this boot
/// began). That time is the clock minus the time since the PC started, and Windows'
/// time sync corrects the clock but not the time since start, so over a boot kept
/// for days through Fast Startup the start times drift apart by its corrections. A
/// file whose time can't be read goes by the start time alone.
fn same_memo_boot(kept: &serde_json::Value, written: Option<SystemTime>, now: &serde_json::Value) -> Option<bool> {
    let read = |v: &serde_json::Value| serde_json::from_value::<gpu::marker::Boot>(v.clone()).ok();
    let (kept, now) = (read(kept)?, read(now)?);
    if let (Some(x), Some(y)) = (&kept.id, &now.id) {
        return Some(x == y);
    }
    let start = now.started_ms;
    let close = kept.started_ms.zip(start).map(|(x, y)| x.abs_diff(y) <= MEMO_SAME_START_MS);
    let written_ms = written
        .and_then(|w| w.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let after = written_ms.zip(start).map(|(w, s)| w >= s);
    match (close, after) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (None, None) => None,
        _ => Some(false),
    }
}

/// Whether two starts of the PC as the marks' file keeps them are the same; `None`
/// when one isn't a start or that can't be told.
fn same_start(a: &serde_json::Value, b: &serde_json::Value) -> Option<bool> {
    let read = |v: &serde_json::Value| serde_json::from_value::<gpu::marker::Boot>(v.clone()).ok();
    read(a)?.same(&read(b)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_command_answers_in_one_line_with_the_nearest_one() {
        let all = commands();
        for c in ["open", "token", "install", "events", "uninstall", "probe", "report", "theme", "keys", "gpu-stock", "do", "agent", "update"] {
            assert!(all.contains(&c), "{c} in {all:?}");
        }
        assert!(!all.contains(&"astral") && !all.contains(&"capture"), "{all:?}");
        assert_eq!(unknown_command("updaet"), "unknown command updaet. Did you mean update? `candela --help` lists all.");
        assert_eq!(unknown_command("instal"), "unknown command instal. Did you mean install? `candela --help` lists all.");
        assert_eq!(unknown_command("Tokne"), "unknown command Tokne. Did you mean token? `candela --help` lists all.");
        assert_eq!(unknown_command("frobnicate"), "unknown command frobnicate. `candela --help` lists all.");
        // Two letters are no word to be near.
        assert_eq!(unknown_command("xy"), "unknown command xy. `candela --help` lists all.");
        assert!(!unknown_command("stauts").contains('\n'));
        assert_eq!((typos("stauts", "status"), typos("abc", "abc"), typos("", "do")), (1, 0, 2));
    }

    /// Third fix round, point 2: the Asetek coolers' marks tell a start of the PC by the
    /// service's whole value. A shutdown with Fast Startup (the same tick count, so the
    /// same time the PC started, but another sign-in and the time it was off counted)
    /// is another start.
    #[test]
    fn a_shutdown_with_fast_startup_is_another_start_for_the_asetek_marks() {
        let before = gpu::marker::Boot {
            started_ms: Some(1_000_000),
            session: Some("s1".into()),
            machine: Some("m1".into()),
            suspended_ms: Some(0),
            ..Default::default()
        };
        let after = gpu::marker::Boot { session: Some("s2".into()), suspended_ms: Some(3_600_000), ..before.clone() };
        let (kept, now) = (mark_start(&before), mark_start(&after));
        assert_eq!((now.same)(&kept.now, &now.now), Some(false));
        assert_eq!((kept.same)(&kept.now, &kept.now), Some(true));
    }

    /// Third fix round, point 2: a clock set forward by a minute between two services
    /// of one sign-in leaves them in the same start of the PC.
    #[test]
    fn a_clock_set_forward_is_the_same_start_for_the_asetek_marks() {
        let before = gpu::marker::Boot {
            started_ms: Some(1_000_000),
            session: Some("s1".into()),
            machine: Some("m1".into()),
            suspended_ms: Some(0),
            ..Default::default()
        };
        let after = gpu::marker::Boot { started_ms: Some(1_060_000), ..before.clone() };
        let (kept, now) = (mark_start(&before), mark_start(&after));
        assert_eq!((now.same)(&kept.now, &now.now), Some(true));
        assert_eq!((now.same)(&serde_json::json!("not a start"), &now.now), None);
    }

    /// A Windows boot as the service reads it, for the memory sticks' memo.
    fn windows_boot() -> gpu::marker::Boot {
        gpu::marker::Boot {
            started_ms: Some(1_000_000),
            session: Some("s1".into()),
            machine: Some("m1".into()),
            suspended_ms: Some(0),
            ..Default::default()
        }
    }

    /// Whether the memory sticks' memo takes `kept`'s boot for `now`'s, with the time
    /// the file was last written unknown.
    fn memo_same(kept: &gpu::marker::Boot, now: &gpu::marker::Boot) -> Option<bool> {
        memo_boot(now).is(&memo_boot(kept).now, None)
    }

    /// A time as ms since 1970.
    fn at_ms(ms: u64) -> Option<SystemTime> {
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms))
    }

    /// Third part of the memo's fix, decision 4: a memo file is told by the kernel's boot
    /// id or the time the PC started alone. A sign-in or a system's id kept with it (only
    /// unpublished versions wrote them) doesn't count: the same sign-in a minute apart is
    /// another boot, and so is the same system's id at another start time.
    #[test]
    fn a_memory_memo_file_is_told_by_the_boot_id_or_the_start_time_alone() {
        let before = windows_boot();
        let later = gpu::marker::Boot { started_ms: Some(1_060_000), ..before.clone() };
        assert_eq!(memo_same(&before, &later), Some(false), "the same sign-in, a minute apart");
        let fast_startup =
            gpu::marker::Boot { session: Some("s2".into()), suspended_ms: Some(3_600_000), ..before.clone() };
        assert_eq!(memo_same(&before, &fast_startup), Some(true), "the same start time");
        let other_ids = gpu::marker::Boot { session: Some("s2".into()), machine: Some("m2".into()), ..before.clone() };
        assert_eq!(memo_same(&before, &other_ids), Some(true), "the same start time, other ids");
        let other = gpu::marker::Boot { started_ms: Some(1_006_000), ..before.clone() };
        assert_eq!(memo_same(&before, &other), Some(false));
    }

    /// Fourth part of the memo's fix, point 1: the clock moved by a minute between the
    /// file and now (Windows' time sync corrects the clock, not the time since start),
    /// so the start times are a minute apart. A file last written at or after this
    /// boot's start is this boot's; one written before it isn't. A file whose time
    /// can't be read goes by the start time alone, and a boot id still decides alone.
    #[test]
    fn a_memory_memo_file_written_since_this_boot_began_is_this_boots() {
        let kept = memo_boot(&windows_boot()).now;
        for moved in [gpu::marker::Boot { started_ms: Some(1_060_000), ..windows_boot() }, gpu::marker::Boot {
            started_ms: Some(940_000),
            ..windows_boot()
        }] {
            let start = moved.started_ms.unwrap();
            let now = memo_boot(&moved);
            assert_eq!(now.is(&kept, at_ms(start + 3_600_000)), Some(true), "written an hour after this start");
            assert_eq!(now.is(&kept, at_ms(start)), Some(true), "written at this start");
            assert_eq!(now.is(&kept, at_ms(start - 1)), Some(false), "written before this start");
            assert_eq!(now.is(&kept, None), Some(false), "the start times alone");
        }
        let now = memo_boot(&windows_boot());
        assert_eq!(now.is(&kept, at_ms(500_000)), Some(true), "the start times within 5 s");
        // Nothing kept but the time it was written.
        assert_eq!(now.is(&serde_json::json!({}), at_ms(1_000_000)), Some(true));
        assert_eq!(now.is(&serde_json::json!({}), at_ms(999_999)), Some(false));
        assert_eq!(now.is(&serde_json::json!({}), None), None);
        assert_eq!(now.is(&serde_json::json!("not a boot"), at_ms(2_000_000)), None);
        // Linux: the boot id alone.
        let linux = |id: &str| gpu::marker::Boot { id: Some(id.into()), started_ms: Some(1_000_000), ..Default::default() };
        assert_eq!(memo_boot(&linux("a")).is(&memo_boot(&linux("b")).now, at_ms(2_000_000)), Some(false));
    }

    /// Third part of the memo's fix, decision 1, and the fourth part's point 3: on
    /// Windows with administrator rights the memo lives in the machine's registry key
    /// and takes over the older file next to the settings; without them, and on every
    /// other system, it is that file. The test only builds the places: it calls neither
    /// the key's reader nor its writer, so on a PC with an installed Candela the key's
    /// memo stays as it is.
    #[test]
    fn the_memory_memo_lives_in_the_machines_key_on_windows_and_next_to_the_settings_elsewhere() {
        use candela_smbus::dram_lighting::MemoPlace;
        let dir = std::path::Path::new("settings-folder");
        let now = memo_boot(&windows_boot()).now;
        match memo_place_for(dir, &windows_boot(), true) {
            MemoPlace::Store { older: Some((older, boot)), .. } => assert_eq!((older.as_path(), &boot.now), (dir, &now)),
            other => panic!("{other:?}"),
        }
        match memo_place_for(dir, &windows_boot(), false) {
            MemoPlace::File { dir: kept, boot } => assert_eq!((kept.as_path(), &boot.now), (dir, &now)),
            other => panic!("{other:?}"),
        }
        // This PC: the key only on Windows with administrator rights.
        #[cfg(windows)]
        let store = elevation::is_elevated();
        #[cfg(not(windows))]
        let store = false;
        let place = memo_place(dir, &windows_boot());
        assert_eq!(matches!(place, MemoPlace::Store { .. }), store, "{place:?}");
    }

    /// Linux tells a boot by the kernel's boot id. A boot with nothing to tell it by, or
    /// a value that isn't a boot, can't be told (the memo then counts: `candela_smbus`'s
    /// tests). A memo file of the older form, which
    /// kept the boot's id and start time only, is told by those, as before: the id, or
    /// the start time within 5 s.
    #[test]
    fn the_memory_memo_tells_a_linux_boot_by_its_id_and_an_older_file_by_the_old_rule() {
        let linux = |id: &str| gpu::marker::Boot {
            id: Some(id.into()),
            started_ms: Some(1_000_000),
            ..Default::default()
        };
        assert_eq!(memo_same(&linux("a"), &linux("a")), Some(true));
        assert_eq!(memo_same(&linux("a"), &linux("b")), Some(false));
        // Can't be told.
        let nothing = gpu::marker::Boot::default();
        assert_eq!(memo_same(&nothing, &nothing), None);
        assert_eq!(memo_boot(&windows_boot()).is(&serde_json::json!({}), None), None);
        assert_eq!(memo_boot(&windows_boot()).is(&serde_json::json!("not a boot"), None), None);
        // The older form.
        let now = memo_boot(&windows_boot());
        assert_eq!(now.is(&serde_json::json!({"started_ms": 1_003_000}), None), Some(true));
        assert_eq!(now.is(&serde_json::json!({"started_ms": 1_060_000}), None), Some(false));
        assert_eq!(memo_boot(&linux("a")).is(&serde_json::json!({"id": "a", "started_ms": 5}), None), Some(true));
        assert_eq!(memo_boot(&linux("a")).is(&serde_json::json!({"id": "b", "started_ms": 1_000_000}), None), Some(false));
    }

    /// Fourth fix round: a start of the PC with nothing known of it can't be told from
    /// another (the mark is removed, the cooler opened as usual).
    #[test]
    fn a_start_with_nothing_known_cant_be_told_for_the_asetek_marks() {
        let empty = mark_start(&gpu::marker::Boot::default());
        assert_eq!((empty.same)(&empty.now, &empty.now), None);
    }

    /// `candela token`: the token in the file, or why there is none to print.
    #[test]
    fn the_token_command_prints_the_file_or_says_why_not() {
        let local = std::env::temp_dir().join(format!("candela-token-command-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&local);
        let missing = token_text(Some(&local)).unwrap_err();
        assert!(missing.contains("no local token") && missing.contains("local-token.txt"), "{missing}");
        assert!(token_text(None).unwrap_err().contains("no local app-data folder"));
        let (token, _) = local_token::load(&local);
        assert_eq!(token_text(Some(&local)), Ok(token));
        std::fs::write(local_token_file::path(&local), "damaged").unwrap();
        assert!(token_text(Some(&local)).unwrap_err().contains("cannot read the local token"));
        #[cfg(unix)]
        if !std::env::var("USER").is_ok_and(|u| u == "root") {
            use std::os::unix::fs::PermissionsExt;
            let path = local_token_file::path(&local);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
            let refused = token_text(Some(&local)).unwrap_err();
            assert!(refused.contains("only the Windows account (or user) Candela runs as"), "{refused}");
        }
        assert_eq!(token_command(&["--help".into()]), 0);
        assert_eq!(token_command(&["--nope".into()]), 2);
        let _ = std::fs::remove_dir_all(&local);
    }
}
