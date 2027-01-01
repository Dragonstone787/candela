//! "Start with Windows" for other programs, on a made-up PC: the description's
//! golden values (section 13 of docs/protocols/windows-autostart.md), the plan
//! and its exact undo, keeping a program off after it turned itself back on, and
//! what is never switched. Nothing here touches this machine's autostart.

use super::*;
use std::cell::RefCell;

/// 2026-12-17 12:00:00 UTC.
const NOON: u64 = 1_797_508_800;

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

fn env() -> Env {
    [
        ("PROGRAMFILES", r"C:\Program Files"),
        ("PROGRAMFILES(X86)", r"C:\Program Files (x86)"),
        ("PROGRAMW6432", r"C:\Program Files"),
        ("LOCALAPPDATA", r"C:\Users\Jo\AppData\Local"),
        ("APPDATA", r"C:\Users\Jo\AppData\Roaming"),
        ("SYSTEMROOT", r"C:\Windows"),
        ("WINDIR", r"C:\Windows"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// A PC's autostart entries in memory, with every write it was asked for.
struct Fake {
    found: RefCell<Vec<Found>>,
    /// "Startup apps" values whose Run value or file is gone.
    orphans: RefCell<Vec<(ApprovedAt, String, Vec<u8>)>>,
    writes: RefCell<Vec<Write>>,
    admin: bool,
    users_hive: bool,
    now: u64,
}

impl Fake {
    fn new(found: Vec<Found>) -> Self {
        Fake { found: RefCell::new(found), orphans: RefCell::default(), writes: RefCell::default(), admin: true, users_hive: true, now: NOON }
    }

    fn switch(&self, kind: Kind, name: &str) -> Switch {
        self.read(kind, name).unwrap()
    }

    fn set(&self, kind: Kind, name: &str, switch: Switch) {
        let mut found = self.found.borrow_mut();
        let f = found.iter_mut().find(|f| f.kind == kind && f.name == name).unwrap();
        f.switch = switch;
    }

    fn taken(&self) -> Vec<Write> {
        std::mem::take(&mut *self.writes.borrow_mut())
    }
}

impl Host for Fake {
    fn env(&self) -> Env {
        env()
    }

    fn list(&self) -> Result<Vec<Found>, String> {
        Ok(self.found.borrow().clone())
    }

    fn read(&self, kind: Kind, name: &str) -> Option<Switch> {
        if let Some(f) = self.found.borrow().iter().find(|f| f.kind == kind && f.name.eq_ignore_ascii_case(name)) {
            return Some(f.switch.clone());
        }
        let at = kind.approved_at()?;
        let orphans = self.orphans.borrow();
        Some(Switch::Approved(orphans.iter().find(|(a, n, _)| *a == at && n == name).map(|(_, _, v)| v.clone())))
    }

    fn write(&self, w: &Write) -> Result<(), WriteError> {
        // What the Windows side does first, too.
        w.check().map_err(WriteError::Failed)?;
        let (kind, name) = w.target();
        if kind.needs_admin() && !self.admin {
            return Err(WriteError::Denied);
        }
        self.writes.borrow_mut().push(w.clone());
        let mut found = self.found.borrow_mut();
        let entry = found.iter_mut().find(|f| f.kind == kind && f.name == name);
        match (w, entry) {
            (Write::Approved { bytes, .. }, Some(f)) => f.switch = Switch::Approved(Some(bytes.clone())),
            (Write::ApprovedRemove { .. }, Some(f)) => f.switch = Switch::Approved(None),
            (Write::Approved { at, bytes, .. }, None) => {
                let mut orphans = self.orphans.borrow_mut();
                orphans.retain(|(a, n, _)| !(a == at && n == name));
                orphans.push((*at, name.to_string(), bytes.clone()));
            }
            (Write::ApprovedRemove { at, .. }, None) => self.orphans.borrow_mut().retain(|(a, n, _)| !(a == at && n == name)),
            (Write::TaskEnabled { enabled, .. }, Some(f)) => f.switch = Switch::Task { enabled: *enabled },
            (Write::ServiceStart { start, .. }, Some(f)) => {
                if let Switch::Service { delayed, .. } = f.switch {
                    f.switch = Switch::Service { start: start.code(), delayed };
                }
            }
            (Write::ServiceDelayed { delayed, .. }, Some(f)) => {
                if let Switch::Service { start, .. } = f.switch {
                    f.switch = Switch::Service { start, delayed: *delayed };
                }
            }
            (_, None) => return Err(WriteError::Gone),
        }
        Ok(())
    }

    fn now(&self) -> u64 {
        self.now
    }

    fn admin(&self) -> bool {
        self.admin
    }

    fn users_hive(&self) -> bool {
        self.users_hive
    }
}

fn run_value(kind: Kind, name: &str, command: &str, value: Option<Vec<u8>>) -> Found {
    Found { kind, name: name.into(), label: None, command: command.into(), program: None, switch: Switch::Approved(value) }
}

fn service(name: &str, program: &str, start: u32, delayed: bool) -> Found {
    Found {
        kind: Kind::Service,
        name: name.into(),
        label: Some(name.into()),
        command: program.into(),
        program: None,
        switch: Switch::Service { start, delayed },
    }
}

fn task(path: &str, program: &str, args: &str, enabled: bool) -> Found {
    Found {
        kind: Kind::Task,
        name: path.into(),
        label: None,
        command: format!("\"{program}\" {args}").trim().to_string(),
        program: Some(program.into()),
        switch: Switch::Task { enabled },
    }
}

fn ids(f: &Fake, app: &str) -> Vec<String> {
    entries_of(&f.list().unwrap(), &env(), app, &[], true).into_iter().map(|(e, _)| e.id).collect()
}

const ICUE4: &str = r#""C:\Program Files\Corsair\CORSAIR iCUE 4 Software\iCUE Launcher.exe" --autorun"#;
const ICUE5: &str = r#""C:\Program Files\Corsair\Corsair iCUE5 Software\iCUE Launcher.exe" --autorun"#;

/// A PC with iCUE 4, Windows' own parts and a part iCUE shares.
fn icue_pc() -> Fake {
    Fake::new(vec![
        run_value(Kind::RunMachine, "CORSAIR iCUE 4 Software", ICUE4, None),
        run_value(Kind::RunMachine, "SecurityHealth", r"%windir%\system32\SecurityHealthSystray.exe", None),
        service("CorsairService", r"C:\Program Files\Corsair\CORSAIR iCUE 4 Software\Corsair.Service.exe", 2, true),
        service("CorsairLLAService", r#""C:\Program Files\Corsair\CORSAIR iCUE 4 Software\CueLLAccessService.exe""#, 3, false),
        service(
            "CorsairDeviceControlService",
            r"C:\Program Files\Corsair\Corsair Device Control Service\bin\CorsairDeviceControlService.exe",
            2,
            false,
        ),
        service("CorsairGamingAudioConfig", r"C:\Windows\System32\CorsairGamingAudioCfgService64.exe", 2, false),
        run_value(Kind::RunUser, "Candela", r#""C:\Program Files\Candela\candelaw.exe" --background"#, None),
    ])
}

#[test]
fn golden_run_entry_off_and_back() {
    // 13.1: no value yet; off writes Task Manager's form with the time, and on
    // removes the value again.
    let pc = Fake::new(vec![run_value(Kind::RunUser, "LGHUB", r"C:\Program Files\LGHUB\lghub.exe --background", None)]);
    let off = turn_off(&pc, "Logitech G HUB", ServiceChoice::Manual, &[], None).unwrap();
    assert_eq!(off.changed, ["Run value LGHUB"]);
    assert_eq!(
        pc.taken(),
        [Write::Approved { at: ApprovedAt::UserRun, name: "LGHUB".into(), bytes: hex("03 00 00 00 00 60 4a 24 1e 8e dd 01") }]
    );
    assert_eq!(off.records, [Record::Approved { at: ApprovedAt::UserRun, name: "LGHUB".into(), before: None }]);
    let on = turn_on(&pc, "Logitech G HUB", &off.records).unwrap();
    assert_eq!(pc.taken(), [Write::ApprovedRemove { at: ApprovedAt::UserRun, name: "LGHUB".into() }]);
    assert!(on.records.is_empty() && on.failed.is_empty());
    assert_eq!(pc.switch(Kind::RunUser, "LGHUB"), Switch::Approved(None));
}

#[test]
fn golden_settings_forms_go_back_byte_for_byte() {
    // 13.2 and 13.3.
    let zero = hex("00 00 00 00 00 00 00 00 00 00 00 00");
    let machine = hex("04 00 00 00 00 00 00 00 00 00 00 00");
    let pc = Fake::new(vec![
        run_value(Kind::RunUser, "NZXT.CAM", r#""C:\Program Files\NZXT CAM\NZXT CAM.exe" --startup"#, Some(zero.clone())),
        run_value(Kind::RunMachine32, "Launch LCore", r#""C:\Program Files\Logitech Gaming Software\LCore.exe" /minimized"#, Some(machine.clone())),
    ]);
    let off = turn_off(&pc, "NZXT CAM", ServiceChoice::Manual, &[], None).unwrap();
    assert_eq!(pc.switch(Kind::RunUser, "NZXT.CAM"), Switch::Approved(Some(hex("01 00 00 00 00 60 4a 24 1e 8e dd 01"))));
    let lgs = turn_off(&pc, "Logitech Gaming Software", ServiceChoice::Manual, &[], None).unwrap();
    assert_eq!(
        pc.taken().last(),
        Some(&Write::Approved { at: ApprovedAt::MachineRun32, name: "Launch LCore".into(), bytes: hex("05 00 00 00 00 60 4a 24 1e 8e dd 01") })
    );
    turn_on(&pc, "NZXT CAM", &off.records).unwrap();
    turn_on(&pc, "Logitech Gaming Software", &lgs.records).unwrap();
    assert_eq!(pc.switch(Kind::RunUser, "NZXT.CAM"), Switch::Approved(Some(zero)));
    assert_eq!(pc.switch(Kind::RunMachine32, "Launch LCore"), Switch::Approved(Some(machine)));
}

#[test]
fn golden_already_off_writes_nothing() {
    // 13.5.
    let off = hex("03 00 00 00 73 3e 1b 64 92 7a dd 01");
    let pc = Fake::new(vec![run_value(Kind::RunUser, "SignalRgb", r"%LOCALAPPDATA%\VortxEngine\SignalRgbLauncher.exe --silent", Some(off))]);
    let out = turn_off(&pc, "SignalRGB", ServiceChoice::Manual, &[], None).unwrap();
    assert!(out.changed.is_empty() && out.records.is_empty() && pc.taken().is_empty());
}

#[test]
fn golden_service_manual_and_back_with_its_delayed_flag() {
    // 13.7: "Automatic (Delayed Start)" goes to Manual, and back to both.
    let pc = icue_pc();
    let out = turn_off(&pc, "iCUE", ServiceChoice::Manual, &[], None).unwrap();
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    let writes = pc.taken();
    assert!(writes.contains(&Write::ServiceStart { name: "CorsairService".into(), start: StartType::Manual }));
    // Manual already: not a start with Windows, nothing written.
    assert!(!writes.iter().any(|w| matches!(w, Write::ServiceStart { name, .. } if name == "CorsairLLAService")));
    assert!(out.records.contains(&Record::Service { name: "CorsairService".into(), start: 2, delayed: true }));
    turn_on(&pc, "iCUE", &out.records).unwrap();
    assert_eq!(
        pc.taken(),
        [
            Write::ApprovedRemove { at: ApprovedAt::MachineRun, name: "CORSAIR iCUE 4 Software".into() },
            Write::ServiceStart { name: "CorsairService".into(), start: StartType::Automatic },
            Write::ServiceDelayed { name: "CorsairService".into(), delayed: true },
        ]
    );
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 2, delayed: true });
}

#[test]
fn golden_task_enabled_flag() {
    // 13.8, with G-Helper's own task; its charge-limit task stays on.
    let exe = r"C:\Tools\GHelper\GHelper.exe";
    let pc = Fake::new(vec![
        task(r"\GHelper_S-1-5-21-1-2-3-1001", exe, "", true),
        task(r"\GHelperCharge", exe, "charge", true),
    ]);
    let list = pc.list().unwrap();
    let entries = entries_of(&list, &env(), "G-Helper", &[], true);
    assert_eq!(entries.iter().find(|(e, _)| e.name == r"\GHelperCharge").unwrap().0.kept, Some(Kept::Battery));
    let out = turn_off(&pc, "G-Helper", ServiceChoice::Manual, &[], None).unwrap();
    assert_eq!(pc.taken(), [Write::TaskEnabled { path: r"\GHelper_S-1-5-21-1-2-3-1001".into(), enabled: false }]);
    turn_on(&pc, "G-Helper", &out.records).unwrap();
    assert_eq!(pc.taken(), [Write::TaskEnabled { path: r"\GHelper_S-1-5-21-1-2-3-1001".into(), enabled: true }]);
}

#[test]
fn store_apps_are_shown_and_never_written() {
    // 13.6 is not written until question 4 is answered: Windows' Settings switches them.
    let store = |state| Found {
        kind: Kind::Packaged,
        name: "ASUSTeK.ArmouryCrate_x!SessionHelper".into(),
        label: None,
        command: r"C:\Program Files\WindowsApps\ASUSTeK.ArmouryCrate_1\ArmouryCrate.UserSessionHelper.exe".into(),
        program: Some(r"C:\Program Files\WindowsApps\ASUSTeK.ArmouryCrate_1\ArmouryCrate.UserSessionHelper.exe".into()),
        switch: Switch::Packaged { state },
    };
    for (state, kept) in [(2, Kept::StoreApp), (4, Kept::Policy)] {
        let pc = Fake::new(vec![store(state)]);
        let list = pc.list().unwrap();
        let entries = entries_of(&list, &env(), "Armoury Crate / Aura", &[], true);
        assert_eq!(entries.len(), 1);
        assert!(entries[0].0.on && entries[0].0.kept == Some(kept) && !entries[0].0.switchable);
        let all = ids(&pc, "Armoury Crate / Aura");
        turn_off(&pc, "Armoury Crate / Aura", ServiceChoice::Disabled, &[], Some(&all)).unwrap();
        assert!(pc.taken().is_empty());
    }
}

#[test]
fn shared_windows_and_candela_entries_are_refused() {
    let pc = icue_pc();
    let list = pc.list().unwrap();
    let entries = entries_of(&list, &env(), "iCUE", &[], true);
    let names: Vec<&str> = entries.iter().map(|(e, _)| e.name.as_str()).collect();
    // Windows' Security tray icon, the headset driver's service and Candela's own
    // entry aren't iCUE's; the device control service is shown as shared.
    assert_eq!(names, ["CORSAIR iCUE 4 Software", "CorsairDeviceControlService", "CorsairLLAService", "CorsairService"]);
    let shared = &entries.iter().find(|(e, _)| e.name == "CorsairDeviceControlService").unwrap().0;
    assert_eq!(shared.kept, Some(Kept::Shared));
    assert!(shared.with.contains(&"Gigabyte Control Center / RGB Fusion"));
    // Even confirmed by name, the shared one and the others stay as they are.
    let everything: Vec<String> = pc.list().unwrap().iter().map(Found::id).collect();
    turn_off(&pc, "iCUE", ServiceChoice::Disabled, &[], Some(&everything)).unwrap();
    for w in pc.taken() {
        let (_, name) = w.target();
        assert!(["CORSAIR iCUE 4 Software", "CorsairService", "CorsairLLAService"].contains(&name), "{w:?}");
    }
    assert_eq!(pc.switch(Kind::Service, "CorsairDeviceControlService"), Switch::Service { start: 2, delayed: false });
    assert_eq!(pc.switch(Kind::Service, "CorsairGamingAudioConfig"), Switch::Service { start: 2, delayed: false });
    assert_eq!(pc.switch(Kind::RunUser, "Candela"), Switch::Approved(None));
    // Windows' own tasks and a task named after an ASUS service whose action is
    // Windows' library aren't listed at all; neither are driver start types.
    let pc = Fake::new(vec![
        task(r"\Microsoft\Windows\PLA\AsusLinkNear", r"C:\Windows\system32\pla.dll", "", true),
        task(r"\Microsoft\Windows\Foo", r"C:\Program Files\LGHUB\lghub.exe", "", true),
        service("LightingService", r"C:\Program Files (x86)\LightingService\LightingService.exe", 1, false),
    ]);
    assert!(ids(&pc, "Armoury Crate / Aura").is_empty() && ids(&pc, "Logitech G HUB").is_empty());
}

#[test]
fn only_confirmed_entries_are_turned_off() {
    let pc = icue_pc();
    let confirmed = ["service:CorsairService".to_string()];
    let out = turn_off(&pc, "iCUE", ServiceChoice::Manual, &[], Some(&confirmed)).unwrap();
    assert_eq!(out.changed, ["service CorsairService"]);
    assert_eq!(pc.switch(Kind::RunMachine, "CORSAIR iCUE 4 Software"), Switch::Approved(None));
}

#[test]
fn disabled_is_the_users_choice_and_goes_back_too() {
    let pc = icue_pc();
    let out = turn_off(&pc, "iCUE", ServiceChoice::Disabled, &[], None).unwrap();
    // Manual services become Disabled too, recorded as Manual.
    assert_eq!(pc.switch(Kind::Service, "CorsairLLAService"), Switch::Service { start: 4, delayed: false });
    assert!(out.records.contains(&Record::Service { name: "CorsairLLAService".into(), start: 3, delayed: false }));
    // Back to Manual while still off: only what Candela disabled.
    let again = turn_off(&pc, "iCUE", ServiceChoice::Manual, &out.records, None).unwrap();
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 3, delayed: true });
    assert_eq!(again.records, out.records, "the first record stays");
    turn_on(&pc, "iCUE", &again.records).unwrap();
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 2, delayed: true });
    assert_eq!(pc.switch(Kind::Service, "CorsairLLAService"), Switch::Service { start: 3, delayed: false });
    // A service the user set to Disabled themselves isn't made Manual.
    let pc = Fake::new(vec![service("LGHUBUpdaterService", r"C:\Program Files\LGHUB\lghub_updater.exe", 4, false)]);
    turn_off(&pc, "Logitech G HUB", ServiceChoice::Manual, &[], None).unwrap();
    assert!(pc.taken().is_empty());
}

#[test]
fn a_program_that_turned_itself_back_on_is_turned_off_again() {
    let pc = icue_pc();
    let first = turn_off(&pc, "iCUE", ServiceChoice::Manual, &[], None).unwrap();
    pc.taken();
    // An update: the service is automatic again, the Startup apps value is
    // deleted (as Electron's login-item call does), and iCUE 5 adds a Run value
    // under a new name.
    pc.set(Kind::Service, "CorsairService", Switch::Service { start: 2, delayed: false });
    pc.set(Kind::RunMachine, "CORSAIR iCUE 4 Software", Switch::Approved(None));
    pc.found.borrow_mut().push(run_value(Kind::RunMachine, "Corsair iCUE5 Software", ICUE5, None));
    let again = turn_off(&pc, "iCUE", ServiceChoice::Manual, &first.records, None).unwrap();
    assert_eq!(again.changed.len(), 3, "{:?}", again.changed);
    // The records keep how things were before Candela's first change.
    assert!(again.records.contains(&Record::Service { name: "CorsairService".into(), start: 2, delayed: true }));
    assert_eq!(again.records.iter().filter(|r| matches!(r, Record::Approved { .. })).count(), 2);
    // Nothing on: nothing to do.
    pc.taken();
    let quiet = turn_off(&pc, "iCUE", ServiceChoice::Manual, &again.records, None).unwrap();
    assert!(quiet.changed.is_empty() && pc.taken().is_empty());
    // On puts back the first state, delayed flag included.
    turn_on(&pc, "iCUE", &again.records).unwrap();
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 2, delayed: true });
    assert_eq!(pc.switch(Kind::RunMachine, "Corsair iCUE5 Software"), Switch::Approved(None));
}

#[test]
fn on_leaves_what_the_user_turned_on_meanwhile() {
    let pc = icue_pc();
    let off = turn_off(&pc, "iCUE", ServiceChoice::Manual, &[], None).unwrap();
    pc.taken();
    // The user turned the Run entry on in Task Manager, and set the service to Automatic.
    pc.set(Kind::RunMachine, "CORSAIR iCUE 4 Software", Switch::Approved(Some(hex("06 00 00 00 00 00 00 00 00 00 00 00"))));
    pc.set(Kind::Service, "CorsairService", Switch::Service { start: 2, delayed: true });
    let on = turn_on(&pc, "iCUE", &off.records).unwrap();
    assert!(pc.taken().is_empty() && on.records.is_empty());
}

#[test]
fn a_value_left_behind_by_a_removed_entry_still_goes_back() {
    let pc = Fake::new(vec![run_value(Kind::RunUser, "NZXT.CAM", r"C:\Program Files\NZXT CAM\NZXT CAM.exe", None)]);
    let off = turn_off(&pc, "NZXT CAM", ServiceChoice::Manual, &[], None).unwrap();
    // Uninstalled: the Run value is gone, Candela's value stays (section 4.2).
    let bytes = match pc.switch(Kind::RunUser, "NZXT.CAM") {
        Switch::Approved(Some(b)) => b,
        other => panic!("{other:?}"),
    };
    pc.found.borrow_mut().clear();
    pc.orphans.borrow_mut().push((ApprovedAt::UserRun, "NZXT.CAM".into(), bytes));
    pc.taken();
    let on = turn_on(&pc, "NZXT CAM", &off.records).unwrap();
    assert_eq!(pc.taken(), [Write::ApprovedRemove { at: ApprovedAt::UserRun, name: "NZXT.CAM".into() }]);
    assert!(on.records.is_empty() && pc.orphans.borrow().is_empty());
}

#[test]
fn records_never_reach_another_programs_entries() {
    // A settings file naming a service that isn't the program's: nothing is written.
    let pc = Fake::new(vec![service("Spooler", r"C:\Program Files\Other\spool.exe", 3, false)]);
    let forged = [Record::Service { name: "Spooler".into(), start: 2, delayed: false }];
    let on = turn_on(&pc, "iCUE", &forged).unwrap();
    assert!(pc.taken().is_empty() && on.records.is_empty());
    // Nor a boot start type.
    let pc = Fake::new(vec![service("CorsairService", r"C:\Program Files\Corsair\CORSAIR iCUE 4 Software\Corsair.Service.exe", 3, false)]);
    let forged = [Record::Service { name: "CorsairService".into(), start: 0, delayed: false }];
    turn_on(&pc, "iCUE", &forged).unwrap();
    assert!(pc.taken().is_empty());
}

#[test]
fn without_administrator_rights_it_says_so() {
    let mut pc = icue_pc();
    pc.admin = false;
    let out = turn_off(&pc, "iCUE", ServiceChoice::Manual, &[], None).unwrap();
    assert!(out.needs_admin && out.records.is_empty() && out.changed.is_empty());
    assert!(out.failed.iter().all(|f| f.ends_with(NEEDS_ADMIN)), "{:?}", out.failed);
    let view = view(&pc.list().unwrap(), &env(), "iCUE", None, false, true, None);
    assert_eq!(view["admin_needed"], true);
    assert_eq!(view["on"], true);
}

#[test]
fn another_accounts_registry_is_left_alone() {
    let mut pc = Fake::new(vec![run_value(Kind::RunUser, "LGHUB", r"C:\Program Files\LGHUB\lghub.exe", None)]);
    pc.users_hive = false;
    let list = pc.list().unwrap();
    let entries = entries_of(&list, &env(), "Logitech G HUB", &[], false);
    assert_eq!(entries[0].0.kept, Some(Kept::OtherAccount));
    turn_off(&pc, "Logitech G HUB", ServiceChoice::Manual, &[], None).unwrap();
    assert!(pc.taken().is_empty());
    let record = Record::Approved { at: ApprovedAt::UserRun, name: "LGHUB".into(), before: None };
    let on = turn_on(&pc, "Logitech G HUB", std::slice::from_ref(&record)).unwrap();
    assert!(pc.taken().is_empty());
    assert_eq!(on.records, [record], "kept for later");
}

#[test]
fn the_allow_list_refuses_what_is_forbidden() {
    let bytes = hex("03 00 00 00 00 60 4a 24 1e 8e dd 01");
    let ok = [
        Write::Approved { at: ApprovedAt::UserRun, name: "LGHUB".into(), bytes: bytes.clone() },
        Write::ApprovedRemove { at: ApprovedAt::MachineRun32, name: "Launch LCore".into() },
        Write::TaskEnabled { path: r"\ASUS\ArmourySocketServer".into(), enabled: false },
        Write::ServiceStart { name: "CorsairService".into(), start: StartType::Manual },
        Write::ServiceDelayed { name: "CorsairService".into(), delayed: true },
    ];
    for w in &ok {
        assert_eq!(w.check(), Ok(()), "{w:?}");
    }
    let refused = [
        Write::TaskEnabled { path: r"\Microsoft\Windows\PLA\AsusLinkNear".into(), enabled: false },
        Write::TaskEnabled { path: r"\microsoft\x".into(), enabled: true },
        Write::TaskEnabled { path: "no folder".into(), enabled: false },
        Write::TaskEnabled { path: r"\Candela (Jo)".into(), enabled: false },
        Write::Approved { at: ApprovedAt::UserRun, name: "Candela".into(), bytes: bytes.clone() },
        Write::Approved { at: ApprovedAt::UserRun, name: "Candela App".into(), bytes },
        Write::Approved { at: ApprovedAt::UserRun, name: "x".into(), bytes: hex("03 00 00 00") },
        Write::ServiceStart { name: " ".into(), start: StartType::Manual },
    ];
    for w in &refused {
        assert!(w.check().is_err(), "{w:?}");
    }
    // No start type below automatic can be named at all.
    assert_eq!(StartType::from_code(0), None);
    assert_eq!(StartType::from_code(1), None);
    assert_eq!([StartType::Automatic, StartType::Manual, StartType::Disabled].map(StartType::code), [2, 3, 4]);
}

#[test]
fn every_write_of_a_whole_round_is_on_the_allow_list() {
    // Off, an update turning things on, off again, then on: every write the PC
    // saw is one of the on/off writes of section 6, for one of iCUE's entries.
    let pc = icue_pc();
    let off = turn_off(&pc, "iCUE", ServiceChoice::Disabled, &[], None).unwrap();
    pc.set(Kind::Service, "CorsairService", Switch::Service { start: 2, delayed: false });
    let again = turn_off(&pc, "iCUE", ServiceChoice::Disabled, &off.records, None).unwrap();
    turn_on(&pc, "iCUE", &again.records).unwrap();
    let writes = pc.taken();
    assert!(!writes.is_empty());
    let icue = ["CORSAIR iCUE 4 Software", "CorsairService", "CorsairLLAService"];
    for w in writes {
        assert_eq!(w.check(), Ok(()));
        assert!(icue.contains(&w.target().1), "{w:?}");
        match &w {
            Write::Approved { bytes, .. } => assert_eq!(bytes.len(), approved::LEN),
            Write::ServiceDelayed { delayed, .. } => assert!(*delayed),
            _ => {}
        }
    }
}

#[test]
fn the_choice_is_saved_readably() {
    let choice = ProgramChoice {
        keep_off: true,
        services: ServiceChoice::Disabled,
        changed: vec![
            Record::Approved { at: ApprovedAt::MachineRun, name: "X".into(), before: Some(hex("04 00 00 00 00 00 00 00 00 00 00 00")) },
            Record::Approved { at: ApprovedAt::UserStartupFolder, name: "OpenRGB.lnk".into(), before: None },
            Record::Service { name: "CorsairService".into(), start: 2, delayed: true },
            Record::Task { path: r"\GHelper".into(), enabled: true },
        ],
        include: vec!["service:ROG Live Service".into()],
        keep_stopped: true,
    };
    let text = serde_json::to_value(&choice).unwrap();
    assert_eq!(text["changed"][0]["before"], "040000000000000000000000");
    assert_eq!(text["changed"][0]["kind"], "approved");
    assert_eq!(text["services"], "disabled");
    assert_eq!(text["include"], json!(["service:ROG Live Service"]));
    assert_eq!(text["keep_stopped"], true);
    let back: ProgramChoice = serde_json::from_value(text).unwrap();
    assert_eq!(back, choice);
    // An older file has none of it.
    let cfg: crate::config::Config = serde_json::from_str("{}").unwrap();
    assert!(cfg.vendor_autostart.is_empty());
    assert!(ProgramChoice::default().is_empty());
    // Keep it stopped alone is a choice to keep; off, it isn't written.
    assert!(!ProgramChoice { keep_stopped: true, ..Default::default() }.is_empty());
    let text = serde_json::to_value(ProgramChoice { keep_off: true, ..Default::default() }).unwrap();
    assert!(text.get("keep_stopped").is_none() && text.get("include").is_none(), "{text}");
}

#[test]
fn the_view_lists_entries_with_their_state() {
    let pc = icue_pc();
    let choice = ProgramChoice { keep_off: true, ..Default::default() };
    let note = Note { text: "iCUE turned it back on".into(), at: NOON };
    let v = view(&pc.list().unwrap(), &env(), "iCUE", Some(&choice), true, true, Some(&note));
    assert_eq!(v["supported"], true);
    assert_eq!(v["known"], true);
    assert_eq!(v["keep_off"], true);
    assert_eq!(v["on"], true);
    assert_eq!(v["has_services"], true);
    assert_eq!(v["note"]["text"], "iCUE turned it back on");
    let first = &v["entries"][0];
    assert_eq!(first["kind"], "run_machine");
    assert_eq!(first["id"], "run_machine:CORSAIR iCUE 4 Software");
    assert_eq!(first["command"], ICUE4);
    let svc = v["entries"].as_array().unwrap().iter().find(|e| e["name"] == "CorsairService").unwrap();
    assert_eq!(svc["start"], "automatic_delayed");
    // A program Candela knows nothing about starting (T-Force Blitz until
    // 2026-12-24, when it left the watched programs).
    let v = view(&[], &env(), "ASTRO Command Center", None, true, true, None);
    assert_eq!(v["known"], false);
    assert_eq!(v["entries"], json!([]));
}

/// The service's state, with its settings file in a folder of its own.
fn app_state(name: &str) -> Arc<crate::state::AppState> {
    let dir = std::env::temp_dir().join(format!("candela-vendor-startup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let overrides = crate::config::Overrides { no_hid: true, ..Default::default() };
    crate::state::AppState::new(crate::config::Config::default(), dir.join("config.json"), overrides)
}

#[test]
fn the_choice_is_remembered_kept_and_forgotten() {
    let state = app_state("choice");
    let pc = icue_pc();
    let entries = ids(&pc, "iCUE");
    let change = Change { app: "iCUE".into(), start_with_windows: false, entries, services: None };
    let done = apply_with(&state, &pc, change).unwrap();
    assert_eq!(done["changed"].as_array().unwrap().len(), 2, "{done}");
    assert_eq!(done["autostart"]["keep_off"], true);
    assert_eq!(done["autostart"]["on"], false);
    let saved = lock(&state.config).vendor_autostart.get("iCUE").cloned().unwrap();
    assert!(saved.keep_off && saved.changed.len() == 2);
    // The program turns its service back on; the next look turns it off again, once.
    pc.set(Kind::Service, "CorsairService", Switch::Service { start: 2, delayed: false });
    recheck(&state, &pc, "iCUE", "after it started");
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 3, delayed: false });
    let note = lock(&state.system.startups.notes).get("iCUE").cloned().unwrap();
    assert!(note.text.contains("service CorsairService"), "{}", note.text);
    // On again: everything back, the choice forgotten.
    let change = Change { app: "iCUE".into(), start_with_windows: true, entries: vec![], services: None };
    let done = apply_with(&state, &pc, change).unwrap();
    assert_eq!(done["failed"], json!([]));
    assert!(lock(&state.config).vendor_autostart.is_empty());
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 2, delayed: true });
    // Nothing kept off: a look does nothing.
    pc.taken();
    recheck(&state, &pc, "iCUE", "when Candela started");
    assert!(pc.taken().is_empty());
    // Unknown programs are refused.
    let change = Change { app: "explorer".into(), start_with_windows: false, entries: vec![], services: None };
    assert!(apply_with(&state, &pc, change).unwrap_err().contains("unknown program"));
}

#[test]
fn a_store_apps_task_is_found_in_its_manifest() {
    let manifest = r#"<Package><Applications>
  <Application Id="App" Executable="App\Main.exe" EntryPoint="Windows.FullTrustApplication">
    <Extensions>
      <uap5:Extension Category="windows.startupTask" Executable="Helper\SessionHelper.exe" EntryPoint="Windows.FullTrustApplication">
        <uap5:StartupTask TaskId="HelperTask" Enabled="true" DisplayName="Session helper" />
      </uap5:Extension>
      <desktop:Extension Category="windows.startupTask">
        <desktop:StartupTask TaskId="Other" Enabled="false" DisplayName="Other" />
      </desktop:Extension>
    </Extensions>
  </Application></Applications></Package>"#;
    assert_eq!(
        manifest_task(manifest, "HelperTask"),
        Some((r"Helper\SessionHelper.exe".to_string(), Some("Session helper".to_string())))
    );
    // Without a program of its own, the application's.
    assert_eq!(manifest_task(manifest, "Other"), Some((r"App\Main.exe".to_string(), Some("Other".to_string()))));
    assert_eq!(manifest_task(manifest, "Missing"), None);
    assert_eq!(manifest_task(manifest, "Task"), None, "a whole id only");
}

/// A gaming PC with many makers' programs (a PowerShell listing of 2026-12-19): what
/// Candela had turned off already, and what it didn't know. The listing gives no
/// programs for the Armoury Crate tasks and some services, nor the Store apps'
/// task ids: those are made up in the folders the description names.
fn owners_pc() -> Fake {
    let off = hex("03 00 00 00 00 60 4a 24 1e 8e dd 01");
    let icue = r"C:\Program Files\Corsair\Corsair iCUE5 Software (1)";
    let store = |family: &str, task: &str, exe: &str| Found {
        kind: Kind::Packaged,
        name: format!("{family}!{task}"),
        label: None,
        command: format!(r"C:\Program Files\WindowsApps\{family}\{exe}"),
        program: Some(format!(r"C:\Program Files\WindowsApps\{family}\{exe}")),
        switch: Switch::Packaged { state: 2 },
    };
    Fake::new(vec![
        // Already off.
        service("ArmouryCrateService", r#""C:\Program Files\ASUS\Armoury Crate Service\ArmouryCrate.Service.exe""#, 4, false),
        service("LightingService", r"C:\Program Files (x86)\LightingService\LightingService.exe", 4, false),
        service("AsusFanControlService", r"C:\Program Files (x86)\ASUS\AsusFanControlService\2.04.17\AsusFanControlService.exe", 4, false),
        service("CorsairService", &format!(r"{icue}\clink\Corsair.Service.exe"), 4, false),
        service("CorsairCpuIdService", &format!(r"{icue}\CorsairCpuIdService.exe"), 4, false),
        service("CorsairDeviceListerService", &format!(r"{icue}\CorsairDeviceListerService.exe"), 4, false),
        service("iCUEUpdateService", &format!(r"{icue}\iCUEUpdateService.exe"), 4, false),
        service(
            "CorsairDeviceControlService",
            r"C:\Program Files\Corsair\Corsair Device Control Service\bin\CorsairDeviceControlService.exe",
            3,
            false,
        ),
        task(r"\ASUS\AcPowerNotification", r"C:\Program Files\ASUS\ARMOURY CRATE Service\AcPowerNotification.exe", "", false),
        task(r"\ASUS\ArmourySocketServer", r"C:\Program Files\ASUS\ARMOURY CRATE Service\ArmourySocketServer.exe", "", false),
        task(r"\ASUS\P508PowerAgent_sdk", r"C:\Program Files (x86)\ASUS\ArmouryDevice\asus_framework.exe", "", false),
        run_value(Kind::RunMachine, "Corsair iCUE5 Software", &format!(r#""{icue}\iCUE Launcher.exe" --autorun"#), Some(off)),
        // Not known to beta.20.
        store("B9ECED6F.ArmouryCrate_qmba6cd70vzyy", "ArmouryCrateTask", "ArmouryCrate.exe"),
        store("B9ECED6F.AURACreator_qmba6cd70vzyy", "AuraCreatorTask", "AuraCreator.exe"),
        store("ASUSAmbientHAL64_ecvjzhf6c4w7r", "AmbientTask", "AsusAmbientHAL.exe"),
        service("ROG Live Service", r#""C:\Program Files\ASUS\ROG Live Service\ROGLiveService.exe""#, 2, false),
        service("asComSvc", r"C:\Program Files (x86)\ASUS\AXSP\5.00.06\atkexComSvc.exe", 2, false),
        service("AsusCertService", r"C:\Program Files (x86)\ASUS\AsusCertService\AsusCertService.exe", 2, false),
        service("AsusUpdateCheck", r"C:\Windows\System32\AsusUpdateCheck.exe", 2, false),
        service("AsusROGLSLService", r"C:\Program Files (x86)\ASUS\AsusROGLSLService\AsusROGLSLService.exe", 2, false),
        service("asus", r#""C:\Program Files (x86)\ASUS\Update\AsusUpdate.exe" /svc"#, 2, true),
        service("asusm", r#""C:\Program Files (x86)\ASUS\Update\AsusUpdate.exe" /medsvc"#, 3, false),
        service(
            "ArmouryCrateDownloadTool",
            r"C:\Windows\System32\DriverStore\FileRepository\rogms.inf_amd64_8b5c2e01\ArmouryLiveUpdate.exe",
            3,
            false,
        ),
        task(r"\ASUS\ASUS MB Manager.exe", r"C:\Program Files\ASUS\AsusMBManager\ASUS MB Manager.exe", "", true),
        task(r"\ASUS\AsusDriverHub", r"C:\Program Files\ASUS\AsusDriverHub\ADU.exe", "", true),
        // Windows' own.
        service("AsusSystemPart", r"C:\Windows\System32\AsusSystemPart.exe", 2, false),
    ])
}

const AC: &str = "Armoury Crate / Aura";

#[test]
fn the_owners_pc_entries_and_their_owners() {
    let pc = owners_pc();
    let list = pc.list().unwrap();
    let ac = entries_of(&list, &env(), AC, &[], true);
    let by = |name: &str| &ac.iter().find(|(e, _)| e.name == name).unwrap_or_else(|| panic!("{name} missing")).0;
    // Armoury Crate's own, switched with it (all off already).
    for name in ["ArmouryCrateService", "LightingService", "AsusFanControlService", r"\ASUS\AcPowerNotification", r"\ASUS\ArmourySocketServer", r"\ASUS\P508PowerAgent_sdk"] {
        let e = by(name);
        assert!(e.switchable && e.shared.is_none() && !e.on, "{name}");
    }
    // Its Store apps: its own, only shown.
    for name in ["B9ECED6F.ArmouryCrate_qmba6cd70vzyy!ArmouryCrateTask", "B9ECED6F.AURACreator_qmba6cd70vzyy!AuraCreatorTask"] {
        let e = by(name);
        assert!(!e.switchable && e.kept == Some(Kept::StoreApp) && e.shared.is_none(), "{name}");
    }
    // ASUS's lighting layer: shared, never switched.
    let hal = by("ASUSAmbientHAL64_ecvjzhf6c4w7r!AmbientTask");
    assert!(hal.kept == Some(Kept::Shared) && !hal.opt_in);
    // ASUS's shared services and tools: shown, off only when the user picks them.
    for name in [
        "ROG Live Service", "asComSvc", "AsusCertService", "AsusUpdateCheck", "AsusROGLSLService", "asus", "asusm",
        r"\ASUS\ASUS MB Manager.exe", r"\ASUS\AsusDriverHub",
    ] {
        let e = by(name);
        assert!(e.kept == Some(Kept::Shared) && e.opt_in && !e.included && !e.switchable, "{name}");
        assert!(e.with.contains(&"other ASUS programs"), "{name}");
    }
    // The download tool from the driver store: shown, never switched.
    let tool = by("ArmouryCrateDownloadTool");
    assert!(tool.kept == Some(Kept::Driver) && !tool.opt_in && !tool.switchable);
    // Windows' own and Corsair's aren't Armoury Crate's.
    assert_eq!(ac.len(), 6 + 2 + 1 + 9 + 1, "{:?}", ac.iter().map(|(e, _)| &e.name).collect::<Vec<_>>());
    // iCUE: the Run value in the "(1)" folder is found, with its services.
    let icue = entries_of(&list, &env(), "iCUE", &[], true);
    let names: Vec<&str> = icue.iter().map(|(e, _)| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Corsair iCUE5 Software", "CorsairCpuIdService", "CorsairDeviceControlService", "CorsairDeviceListerService",
            "CorsairService", "iCUEUpdateService",
        ]
    );
    assert!(icue.iter().all(|(e, _)| !e.on), "all off already");
    assert_eq!(icue.iter().find(|(e, _)| e.name == "CorsairDeviceControlService").unwrap().0.kept, Some(Kept::Shared));
}

#[test]
fn on_the_owners_pc_nothing_shared_is_switched_by_default() {
    let pc = owners_pc();
    // Every entry confirmed, Disabled asked for: only Armoury Crate's own
    // (already Disabled, so nothing), never a shared part or the Store apps.
    let all: Vec<String> = pc.list().unwrap().iter().map(Found::id).collect();
    let out = turn_off(&pc, AC, ServiceChoice::Disabled, &[], Some(&all)).unwrap();
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    assert_eq!(pc.taken(), [], "nothing to write");
    assert!(out.included.is_empty());
    // Keeping it off later doesn't reach them either.
    turn_off(&pc, AC, ServiceChoice::Disabled, &out.records, None).unwrap();
    assert!(pc.taken().is_empty());
    // iCUE likewise: the Run value is off already, its services Disabled.
    turn_off(&pc, "iCUE", ServiceChoice::Manual, &[], None).unwrap();
    assert!(pc.taken().is_empty());
}

#[test]
fn shared_asus_parts_go_off_only_when_picked_and_come_back() {
    let state = app_state("opt-in");
    let pc = owners_pc();
    let picked = ["service:ROG Live Service".to_string(), r"task:\ASUS\ASUS MB Manager.exe".to_string()];
    // What the page sends: Armoury Crate's own entries and the two the user picked.
    let mut entries: Vec<String> = entries_of(&pc.list().unwrap(), &env(), AC, &[], true)
        .into_iter()
        .filter(|(e, _)| e.switchable)
        .map(|(e, _)| e.id)
        .collect();
    entries.extend(picked.iter().cloned());
    // An id the page made up for another program's or a never-switched entry.
    entries.push("service:ArmouryCrateDownloadTool".into());
    entries.push("service:CorsairDeviceControlService".into());
    let change = Change { app: AC.into(), start_with_windows: false, entries, services: None };
    let done = apply_with(&state, &pc, change).unwrap();
    assert_eq!(done["failed"], json!([]), "{done}");
    assert_eq!(
        pc.taken(),
        [
            Write::TaskEnabled { path: r"\ASUS\ASUS MB Manager.exe".into(), enabled: false },
            Write::ServiceStart { name: "ROG Live Service".into(), start: StartType::Manual },
        ]
    );
    let saved = lock(&state.config).vendor_autostart.get(AC).cloned().unwrap();
    let mut include = saved.include.clone();
    include.sort();
    assert_eq!(include, ["service:ROG Live Service", r"task:\ASUS\ASUS MB Manager.exe"]);
    let rog = done["autostart"]["entries"].as_array().unwrap().iter().find(|e| e["name"] == "ROG Live Service").unwrap().clone();
    assert_eq!((rog["included"].clone(), rog["switchable"].clone(), rog["by_candela"].clone()), (json!(true), json!(true), json!(true)));
    // ROG Live turns itself back on: kept off like the program's own.
    pc.set(Kind::Service, "ROG Live Service", Switch::Service { start: 2, delayed: false });
    recheck(&state, &pc, AC, "after it started");
    assert_eq!(pc.taken(), [Write::ServiceStart { name: "ROG Live Service".into(), start: StartType::Manual }]);
    // The services' choice sent again keeps the picked ones picked.
    let again = Change { app: AC.into(), start_with_windows: false, entries: vec![], services: Some(ServiceChoice::Manual) };
    apply_with(&state, &pc, again).unwrap();
    assert_eq!(lock(&state.config).vendor_autostart.get(AC).unwrap().include.len(), 2);
    // On again: both back exactly, the pick forgotten.
    let on = Change { app: AC.into(), start_with_windows: true, entries: vec![], services: None };
    let done = apply_with(&state, &pc, on).unwrap();
    assert_eq!(done["failed"], json!([]), "{done}");
    let writes = pc.taken();
    assert!(writes.contains(&Write::TaskEnabled { path: r"\ASUS\ASUS MB Manager.exe".into(), enabled: true }), "{writes:?}");
    assert!(writes.contains(&Write::ServiceStart { name: "ROG Live Service".into(), start: StartType::Automatic }), "{writes:?}");
    for w in &writes {
        assert_eq!(w.check(), Ok(()));
        assert!(["ROG Live Service", r"\ASUS\ASUS MB Manager.exe"].contains(&w.target().1), "{w:?}");
    }
    assert_eq!(pc.switch(Kind::Service, "ROG Live Service"), Switch::Service { start: 2, delayed: false });
    assert!(lock(&state.config).vendor_autostart.is_empty());
    // Untouched all along: the other ASUS parts, the download tool, the Store apps.
    for (kind, name, was) in [
        (Kind::Service, "asComSvc", Switch::Service { start: 2, delayed: false }),
        (Kind::Service, "asus", Switch::Service { start: 2, delayed: true }),
        (Kind::Service, "ArmouryCrateDownloadTool", Switch::Service { start: 3, delayed: false }),
        (Kind::Task, r"\ASUS\AsusDriverHub", Switch::Task { enabled: true }),
        (Kind::Packaged, "B9ECED6F.ArmouryCrate_qmba6cd70vzyy!ArmouryCrateTask", Switch::Packaged { state: 2 }),
    ] {
        assert_eq!(pc.switch(kind, name), was, "{name}");
    }
}

#[test]
fn keep_stopped_backs_off_and_gives_up() {
    use keep_stopped::{Decision, FIRST_WAIT, Guard, LIMIT, WINDOW};
    let t0 = Instant::now();
    let s = Duration::from_secs;
    let mut g = Guard::default();
    // Waits of 5, 10, 20 and 40 seconds between stops.
    let mut at = t0;
    for n in 0..LIMIT {
        assert_eq!(g.decide(at), Decision::Stop, "stop {n}");
        g.stopped(at);
        let wait = FIRST_WAIT * 2u32.pow(n as u32);
        if n + 1 < LIMIT {
            assert_eq!(g.decide(at + wait - s(1)), Decision::Wait, "after stop {n}");
        }
        at += wait;
    }
    // Back after the fifth stop within ten minutes: Candela gives up, once.
    assert_eq!(g.decide(at - s(70)), Decision::GiveUp);
    assert!(g.gave_up());
    assert_eq!(g.decide(at + WINDOW * 2), Decision::GivenUp);
    // Stops spread over more than the window never give up.
    let mut g = Guard::default();
    let mut at = t0;
    for _ in 0..LIMIT * 3 {
        assert_eq!(g.decide(at), Decision::Stop);
        g.stopped(at);
        at += WINDOW / (LIMIT as u32 - 1);
    }
    assert!(!g.gave_up());
}

#[test]
fn keep_stopped_stops_the_program_again_until_it_gives_up() {
    let state = app_state("keep-stopped");
    let set = |on| keep_stopped::set(&state, keep_stopped::Change { app: "iCUE".into(), keep_stopped: on }).unwrap();
    let running: Vec<String> = ["explorer", "icue", "icue launcher", "lghub"].map(String::from).to_vec();
    let calls: RefCell<Vec<(String, Vec<String>)>> = RefCell::default();
    let mut stop = |app: &str, procs: &[String]| {
        calls.borrow_mut().push((app.to_string(), procs.to_vec()));
        Ok(crate::vendors::Stopped { app: app.into(), stopped: procs.to_vec(), failed: vec![] })
    };
    let t0 = Instant::now();
    // Off: nothing is stopped.
    keep_stopped::tick(&state, &running, t0, NOON, &mut stop);
    assert!(calls.borrow().is_empty());
    let v = set(true);
    assert_eq!(v["keep_stopped"]["on"], true);
    assert!(lock(&state.config).vendor_autostart.get("iCUE").unwrap().keep_stopped, "saved");
    // On: iCUE's processes, and only iCUE's (G HUB isn't kept stopped).
    keep_stopped::tick(&state, &running, t0, NOON, &mut stop);
    assert_eq!(*calls.borrow(), [("iCUE".to_string(), vec!["icue".to_string(), "icue launcher".to_string()])]);
    let v = keep_stopped::view(&state, "iCUE");
    assert!(v["note"]["text"].as_str().unwrap().contains("icue launcher"), "{v}");
    // Back at once: Candela waits before stopping again.
    keep_stopped::tick(&state, &running, t0 + Duration::from_secs(3), NOON, &mut stop);
    assert_eq!(calls.borrow().len(), 1);
    // It keeps coming back: after the limit Candela leaves it, and says so.
    let mut at = t0;
    for _ in 0..40 {
        at += Duration::from_secs(30);
        keep_stopped::tick(&state, &running, at, NOON, &mut stop);
    }
    assert_eq!(calls.borrow().len(), keep_stopped::LIMIT);
    let v = keep_stopped::view(&state, "iCUE");
    assert_eq!(v["gave_up"], true);
    assert!(v["note"]["text"].as_str().unwrap().contains("leaves it running"), "{v}");
    // The user's click starts over.
    state.system.startups.stopped.reset("iCUE");
    keep_stopped::tick(&state, &running, at, NOON, &mut stop);
    assert_eq!(calls.borrow().len(), keep_stopped::LIMIT + 1);
    // Gone by itself meanwhile, or refused: neither is a fight unless tried.
    let mut gone = |app: &str, _: &[String]| Ok(crate::vendors::Stopped { app: app.into(), ..Default::default() });
    for n in 1..20 {
        keep_stopped::tick(&state, &running, at + Duration::from_secs(n * 60), NOON, &mut gone);
    }
    assert_eq!(keep_stopped::view(&state, "iCUE")["gave_up"], false);
    // A service Candela may not stop (no administrator rights): left, not fought,
    // until something else of the program appears.
    state.system.startups.stopped.reset("iCUE");
    let service = ["corsairservice".to_string()];
    let tries = RefCell::new(0);
    let mut refused = |app: &str, procs: &[String]| {
        *tries.borrow_mut() += 1;
        let stopped = procs.iter().filter(|p| !p.starts_with("corsair")).cloned().collect();
        Ok(crate::vendors::Stopped { app: app.into(), stopped, failed: vec!["service CorsairService: needs administrator rights".into()] })
    };
    for n in 0..20 {
        keep_stopped::tick(&state, &service, at + Duration::from_secs(n * 60), NOON, &mut refused);
    }
    assert_eq!(*tries.borrow(), 1, "tried once");
    let later = at + Duration::from_secs(30 * 60);
    let both = ["corsairservice".to_string(), "icue".to_string()];
    keep_stopped::tick(&state, &both, later, NOON, &mut refused);
    assert_eq!(*tries.borrow(), 2, "the window came back");
    // Stopped, with the service still running: that alone isn't stopped again.
    keep_stopped::tick(&state, &service, later + Duration::from_secs(600), NOON, &mut refused);
    assert_eq!(*tries.borrow(), 2);
    assert_eq!(keep_stopped::view(&state, "iCUE")["gave_up"], false);
    // Start with Windows on again leaves Keep it stopped as it is.
    let pc = icue_pc();
    let off = Change { app: "iCUE".into(), start_with_windows: false, entries: ids(&pc, "iCUE"), services: None };
    apply_with(&state, &pc, off).unwrap();
    let on = Change { app: "iCUE".into(), start_with_windows: true, entries: vec![], services: None };
    apply_with(&state, &pc, on).unwrap();
    assert!(lock(&state.config).vendor_autostart.get("iCUE").unwrap().keep_stopped);
    // Off: forgotten when nothing else is kept.
    let v = set(false);
    assert_eq!(v["keep_stopped"], json!({ "on": false, "gave_up": false, "note": null }));
    assert!(lock(&state.config).vendor_autostart.is_empty());
    let before = calls.borrow().len();
    keep_stopped::tick(&state, &running, at + keep_stopped::WINDOW * 3, NOON, &mut stop);
    assert_eq!(calls.borrow().len(), before);
    assert!(keep_stopped::set(&state, keep_stopped::Change { app: "explorer".into(), keep_stopped: true }).is_err());
}

/// Turned back on without administrator rights: the service stays off, and the
/// choice with its record stays until the next start with them puts it back.
#[test]
fn what_couldnt_be_turned_back_on_is_kept_and_put_back_at_the_next_start() {
    let state = app_state("on-later");
    let mut pc = icue_pc();
    let entries = ids(&pc, "iCUE");
    let change = Change { app: "iCUE".into(), start_with_windows: false, entries, services: Some(ServiceChoice::Disabled) };
    apply_with(&state, &pc, change).unwrap();
    pc.admin = false;
    let change = Change { app: "iCUE".into(), start_with_windows: true, entries: vec![], services: None };
    let done = apply_with(&state, &pc, change).unwrap();
    assert!(done["needs_admin"] == true && !done["failed"].as_array().unwrap().is_empty(), "{done}");
    let kept = lock(&state.config).vendor_autostart.get("iCUE").cloned().unwrap();
    assert!(!kept.keep_off && kept.services == ServiceChoice::Disabled, "{kept:?}");
    assert!(kept.changed.iter().any(|r| matches!(r, Record::Service { .. })), "{kept:?}");
    // The uninstaller's job says what needs the rights.
    let restored = restore_all(&pc, &lock(&state.config).vendor_autostart);
    assert!(restored.needs_admin && restored.failed.iter().all(|f| f.starts_with("iCUE: ")), "{restored:?}");
    // With them, at the next start: back, and the choice forgotten.
    pc.admin = true;
    finish_turning_on(&state, &pc);
    assert_eq!(pc.switch(Kind::Service, "CorsairService"), Switch::Service { start: 2, delayed: true });
    assert!(lock(&state.config).vendor_autostart.is_empty());
    assert!(restore_all(&pc, &BTreeMap::new()) == Restored::default());
}
