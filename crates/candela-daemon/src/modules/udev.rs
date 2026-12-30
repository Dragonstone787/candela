//! The Linux udev rules in `docs/linux-permissions.md` against the drivers: every
//! USB id a driver opens has a rule for the way it is reached (`hidraw` for HID,
//! `usb` for raw USB, `scsi_generic` for the screens that are a disk, exactly theirs),
//! the HID devices on I²C have a rule by their HID name, the SMBus drivers have the
//! I²C rule, the motherboard's fan headers have the hwmon
//! rule naming exactly the chips Candela drives, and no rule names a maker none of the
//! drivers is for. No rule names a group, which udev (since systemd 258) would take
//! as a reason to drop the whole line, `uaccess` with it; each marks its device with
//! [`MARK`] instead, which the one line for PCs without a seat gives a group. The doc is written by hand; this keeps it from drifting away from
//! the descriptors.

use candela_drivers::{DRIVERS, Open, corsair_axi as axi};

/// What every rule sets for its device, so that [`GROUP_LINE`] reaches them all.
const MARK: &str = "ENV{CANDELA_DEVICE}=\"1\"";
/// The doc's one line that names a group: for PCs nobody sits at, where `uaccess`
/// gives nobody access.
const GROUP_LINE: &str = "ENV{CANDELA_DEVICE}==\"1\", GROUP=\"plugdev\"";

const DOC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/linux-permissions.md"
);

/// One udev rule's matches, as far as these rules use them.
#[derive(Debug)]
struct Rule {
    subsystem: String,
    vendor: String,
    /// The product pattern (an fnmatch glob, with `|` between alternatives).
    product: Option<String>,
    /// It gives the logged-in user access.
    uaccess: bool,
    line: String,
}

/// The rules in `text`: every line with a `SUBSYSTEM==` and an `ATTRS{idVendor}==`
/// match, wherever it is (the doc shows them in code blocks).
fn rules(text: &str) -> Vec<Rule> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|line| {
            let mut subsystem = None;
            let mut vendor = None;
            let mut product = None;
            let mut uaccess = false;
            for part in line.split(',').map(str::trim) {
                let value = |op: &str| {
                    part.split_once(op)
                        .map(|(_, v)| v.trim().trim_matches('"').to_string())
                };
                if part.starts_with("SUBSYSTEM==") {
                    subsystem = value("==");
                } else if part.starts_with("ATTRS{idVendor}==") {
                    vendor = value("==");
                } else if part.starts_with("ATTRS{idProduct}==") {
                    product = value("==");
                } else if part.replace(' ', "") == "TAG+=\"uaccess\"" {
                    uaccess = true;
                }
            }
            Some(Rule {
                subsystem: subsystem?,
                vendor: vendor?,
                product,
                uaccess,
                line: line.to_string(),
            })
        })
        .collect()
}

/// udev's matching of a value against a pattern: fnmatch globs (`*`, `?`,
/// `[a-f0-9]`, `[!…]`), with `|` between alternatives.
fn glob(pattern: &str, text: &str) -> bool {
    fn one(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| one(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && one(rest, &t[1..]),
            Some(('[', rest)) => {
                let Some(end) = rest.iter().skip(1).position(|&c| c == ']').map(|i| i + 1) else {
                    return t.first() == Some(&'[') && one(rest, &t[1..]);
                };
                let Some((&c, after)) = t.split_first() else {
                    return false;
                };
                let (negate, set) = match rest[..end].split_first() {
                    Some(('!' | '^', set)) => (true, set),
                    _ => (false, &rest[..end]),
                };
                let mut hit = false;
                let mut i = 0;
                while i < set.len() {
                    if i + 2 < set.len() && set[i + 1] == '-' {
                        hit |= (set[i]..=set[i + 2]).contains(&c);
                        i += 3;
                    } else {
                        hit |= set[i] == c;
                        i += 1;
                    }
                }
                hit != negate && one(&rest[end + 1..], after)
            }
            Some((&c, rest)) => t.first() == Some(&c) && one(rest, &t[1..]),
        }
    }
    let text: Vec<char> = text.chars().collect();
    pattern
        .split('|')
        .any(|alt| one(&alt.chars().collect::<Vec<_>>(), &text))
}

/// Access one driver needs: a subsystem and USB ids (`None`: any product of the vendor).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Need {
    subsystem: &'static str,
    vid: u16,
    pid: Option<u16>,
    driver: &'static str,
}

impl Need {
    /// The rule line that would give it.
    fn suggestion(&self) -> String {
        let product = self
            .pid
            .map(|p| format!(", ATTRS{{idProduct}}==\"{p:04x}\""))
            .unwrap_or_default();
        format!(
            "SUBSYSTEM==\"{}\", ATTRS{{idVendor}}==\"{:04x}\"{product}, TAG+=\"uaccess\", {MARK}, MODE=\"0660\"",
            self.subsystem, self.vid
        )
    }

    fn met_by(&self, r: &Rule) -> bool {
        r.uaccess
            && r.subsystem == self.subsystem
            && r.vendor == format!("{:04x}", self.vid)
            && match (&r.product, self.pid) {
                (None, _) => true,
                (Some(p), Some(pid)) => glob(p, &format!("{pid:04x}")),
                // Any product of the vendor needs a rule for the whole vendor.
                (Some(p), None) => p == "*",
            }
    }
}

/// The subsystem of the nodes that are raw access to a disk.
const DISK_NODES: &str = "scsi_generic";

/// The drivers of HID devices on I²C: a rule by USB ids can't reach them, so they
/// aren't among [`needs`]; [`i2c_hid_needs`] has theirs.
const I2C_HID: &[&str] = &[candela_drivers::acer_nitro::DRIVER];

/// Whether `e` is a model its driver only recognises and never opens whose id a list
/// of ids never to open has (the id the EVGA and old NZXT Asetek coolers share), as
/// `candela_drivers::rules` leaves such a model out of what drivers already support.
fn never_opened(e: &'static candela_drivers::SupportedDevice) -> bool {
    let Some(pid) = e.pid else {
        return false;
    };
    candela_drivers::rules::never_opened().any(|(_, id, _)| (id.vid, id.pid) == (e.vid, pid))
        && candela_drivers::listed(e).iter().all(|(_, d)| *d == candela_drivers::Driven::Not)
}

/// Every USB id the drivers open, with how it is reached.
fn needs() -> Vec<Need> {
    needs_of(&|_| true, true)
}

/// [`needs`] from the drivers `driver` takes; with `leave_out`, without the models no
/// driver opens ([`never_opened`]).
fn needs_of(driver: &dyn Fn(&str) -> bool, leave_out: bool) -> Vec<Need> {
    let mut out = Vec::new();
    for d in DRIVERS.iter().filter(|d| !I2C_HID.contains(&d.id) && driver(d.id)) {
        let usb_ids = d
            .devices
            .iter()
            // A driver for any maker's devices names no USB ids: each such device
            // needs a rule of its own, which the doc explains.
            .filter(|e| !e.any_vendor())
            // Nor does a model no driver opens.
            .filter(|e| !(leave_out && never_opened(e)))
            // The AXi power supplies known by name only are never opened.
            .filter(|e| !(e.driver == axi::DRIVER && e.pid.is_some_and(|p| axi::LEFT_OUT.contains(&p))))
            .map(|e| (e.vid, e.pid))
            .chain(d.parts.iter().map(|p| (p.vid, Some(p.pid))));
        for (vid, pid) in usb_ids {
            // The AXi's dongle family is read through the port Linux's serial driver
            // makes for it; over raw USB only the AX1500i (without that driver) and
            // the AX1600i, so the dongle gets no `usb` rule.
            let is_axi = d.id == axi::DRIVER;
            if is_axi && pid.is_some_and(|p| axi::ON_SERIAL_PORTS.contains(&p)) {
                out.push(Need {
                    subsystem: "tty",
                    vid,
                    pid,
                    driver: d.id,
                });
            }
            match d.open {
                Open::Hid(_) => out.push(Need {
                    subsystem: "hidraw",
                    vid,
                    pid,
                    driver: d.id,
                }),
                Open::Usb if is_axi && !pid.is_some_and(|p| axi::ON_RAW_USB.contains(&p)) => {}
                Open::Usb => out.push(Need {
                    subsystem: "usb",
                    vid,
                    pid,
                    driver: d.id,
                }),
                Open::SerialPort(_) => out.push(Need {
                    subsystem: "tty",
                    vid,
                    pid,
                    driver: d.id,
                }),
                // Serial screens: their tty rules are in docs/linux-permissions.md. The
                // firmware's keyboard has no USB ids: on Linux it is a kernel module's files.
                Open::Lcd { .. } | Open::Smbus | Open::SuperIo | Open::Serial | Open::Disk | Open::Firmware | Open::Sound => {}
            }
        }
    }
    // Screens and AIO lighting are listed by candela-lcd; their descriptors say how
    // each driver reaches them (the ROG panel: HID, and raw USB to upload pictures).
    let lcd = |driver: &str| candela_drivers::descriptor(driver).map(|d| (d.id, d.open));
    for e in candela_lcd::supported_lcds() {
        let Some((driver, open)) = lcd(e.driver) else {
            continue;
        };
        if open.hid() && !e.usb_bulk {
            out.push(Need {
                subsystem: "hidraw",
                vid: e.vid,
                pid: Some(e.pid),
                driver,
            });
        }
        if open.usb() {
            out.push(Need {
                subsystem: "usb",
                vid: e.vid,
                pid: Some(e.pid),
                driver,
            });
        }
    }
    for e in candela_lcd::supported_disk_lcds() {
        out.push(Need {
            subsystem: DISK_NODES,
            vid: e.vid,
            pid: Some(e.pid),
            driver: e.driver,
        });
    }
    // The X870E Extreme's panel in update mode, for its firmware update: commands
    // over HID and the image over raw USB, as in normal mode.
    {
        use candela_lcd::drivers::asus_rog_lcd::{DRIVER, firmware};
        for subsystem in ["hidraw", "usb"] {
            out.push(Need {
                subsystem,
                vid: firmware::VID,
                pid: Some(firmware::UPDATE_PID),
                driver: DRIVER,
            });
        }
    }
    for e in candela_lcd::supported_lighting() {
        let Some((driver, _)) = lcd(e.driver) else {
            continue;
        };
        out.push(Need {
            subsystem: if e.usb_bulk { "usb" } else { "hidraw" },
            vid: e.vid,
            pid: Some(e.pid),
            driver,
        });
    }
    out.sort();
    out.dedup();
    out
}

/// What the rules in `text` lack for the drivers, one problem per line.
fn check(text: &str) -> Vec<String> {
    let all = rules(text);
    let usb: Vec<&Rule> = all
        .iter()
        .filter(|r| ["hidraw", "usb", DISK_NODES].contains(&r.subsystem.as_str()))
        .collect();
    let tty: Vec<&Rule> = all.iter().filter(|r| r.subsystem == "tty").collect();
    let needs = needs();
    let mut problems: Vec<String> = needs
        .iter()
        .filter(|n| !usb.iter().chain(&tty).any(|r| n.met_by(r)))
        .map(|n| format!("{} needs: {}", n.driver, n.suggestion()))
        .collect();
    // No rule for a maker no driver is for (a rule may cover more of a maker's
    // products, such as a dongle's companion Candela doesn't use).
    for r in &usb {
        if !needs.iter().any(|n| r.vendor == format!("{:04x}", n.vid)) {
            problems.push(format!("the rule {:?} is for no driver's maker", r.line));
        }
    }
    problems.extend(disk_problems(text, &needs));
    problems.extend(i2c_hid_problems(text));
    problems.extend(group_problems(text));
    // RAM and graphics cards: the I²C devices.
    if DRIVERS.iter().any(|d| matches!(d.open, Open::Smbus))
        && !text.contains(&format!("KERNEL==\"i2c-[0-9]*\", TAG+=\"uaccess\", {MARK}"))
    {
        problems.push(format!("the I²C rule (KERNEL==\"i2c-[0-9]*\", TAG+=\"uaccess\", {MARK}) is missing"));
    }
    // The motherboard's fan headers: the hwmon devices whose files Candela writes.
    if DRIVERS.iter().any(|d| matches!(d.open, Open::SuperIo)) {
        problems.extend(hwmon_problems(text));
    }
    problems
}

/// Rules that would lose their access where a group is missing or isn't a system
/// group (udev drops the whole line since systemd 258), and rules that give access
/// without [`MARK`], which a PC without a seat then never gets.
fn group_problems(text: &str) -> Vec<String> {
    let lines = text
        .lines()
        .map(|l| l.trim().trim_start_matches("echo '").trim_end_matches(|c| c != '"'))
        .filter(|l| !l.starts_with('#') && l.contains("=="));
    let mut problems = Vec::new();
    for line in lines {
        if line.contains("GROUP=") && line != GROUP_LINE {
            problems.push(format!("the rule {line:?} names a group: without it udev drops the whole line"));
        }
        if line.replace(' ', "").contains("TAG+=\"uaccess\"") && !line.contains(MARK) {
            problems.push(format!("the rule {line:?} doesn't set {MARK}"));
        }
    }
    if !text.contains(GROUP_LINE) {
        problems.push(format!("the line for PCs without a seat ({GROUP_LINE}) is missing"));
    }
    problems
}

#[test]
fn no_rule_loses_its_access_where_a_group_is_missing() {
    let text = std::fs::read_to_string(DOC).unwrap_or_else(|e| panic!("reading {DOC}: {e}"));
    assert_eq!(group_problems(&text), Vec::<String>::new());
    let corsair = text.lines().find(|l| l.starts_with("SUBSYSTEM==\"hidraw\"") && l.contains("\"1b1c\"")).unwrap();
    let grouped = text.replace(corsair, &corsair.replace(MARK, "GROUP=\"plugdev\""));
    let problems = group_problems(&grouped);
    assert!(problems.len() == 2 && problems.iter().all(|p| p.contains("1b1c")), "{problems:?}");
    let old_i2c = "echo 'KERNEL==\"i2c-[0-9]*\", GROUP=\"i2c\", MODE=\"0660\"' | sudo tee x";
    assert_eq!(group_problems(&format!("{text}\n{old_i2c}\n")).len(), 1);
    assert_eq!(group_problems(&text.replace(GROUP_LINE, "")).len(), 1);
}

/// The HID devices Candela opens on I²C (a laptop's keyboard controller): no USB
/// parent carries `idVendor` there, so their rule matches the HID device's name,
/// bus 0018, as `KERNELS=="0018:VVVV:PPPP.*"` (hex in capitals, as the kernel
/// names it).
fn i2c_hid_needs() -> Vec<(&'static str, String)> {
    DRIVERS
        .iter()
        .filter(|d| I2C_HID.contains(&d.id))
        .flat_map(|d| {
            d.devices
                .iter()
                .filter_map(move |e| e.pid.map(|pid| (d.id, format!("0018:{:04X}:{pid:04X}.*", e.vid))))
        })
        .collect()
}

/// What the rules lack for the HID devices on I²C ([`i2c_hid_needs`]): a rule for
/// hidraw nodes that gives the user access and whose `KERNELS==` names the device.
fn i2c_hid_problems(text: &str) -> Vec<String> {
    let named: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains("KERNEL==\"hidraw*\"") && l.replace(' ', "").contains("TAG+=\"uaccess\""))
        .filter_map(|l| {
            l.split(',')
                .map(str::trim)
                .find_map(|part| part.strip_prefix("KERNELS=="))
                .map(|v| v.trim().trim_matches('"').to_string())
        })
        .flat_map(|v| v.split('|').map(str::to_string).collect::<Vec<_>>())
        .collect();
    i2c_hid_needs()
        .into_iter()
        .filter(|(_, name)| !named.contains(name))
        .map(|(driver, name)| {
            format!("{driver} needs: KERNEL==\"hidraw*\", KERNELS==\"{name}\", TAG+=\"uaccess\", {MARK}, MODE=\"0660\"")
        })
        .collect()
}

#[test]
fn a_keyboard_on_i2c_has_a_rule_by_its_hid_name() {
    // Lian Li's rule for its whole vendor id doesn't reach a device without a USB
    // parent: Acer's KB5130 needs its own.
    let text = std::fs::read_to_string(DOC).unwrap_or_else(|e| panic!("reading {DOC}: {e}"));
    assert_eq!(i2c_hid_needs(), [(candela_drivers::acer_nitro::DRIVER, "0018:0CF2:5130.*".to_string())]);
    // Not a USB-style need as well, which Lian Li's rule for its whole vendor id
    // would seem to meet (changed with the review of 2026-12-24).
    assert!(!needs().iter().any(|n| n.driver == candela_drivers::acer_nitro::DRIVER));
    assert_eq!(i2c_hid_problems(&text), Vec::<String>::new());
    let without: String = text.lines().filter(|l| !l.contains("0018:0CF2:5130")).collect::<Vec<_>>().join("\n");
    let problems = check(&without);
    assert!(problems.len() == 1 && problems[0].starts_with("acer_nitro needs: KERNEL==\"hidraw*\""), "{problems:?}");
    for wrong in [
        "# KERNEL==\"hidraw*\", KERNELS==\"0018:0CF2:5130.*\", TAG+=\"uaccess\"",
        "KERNEL==\"hidraw*\", KERNELS==\"0018:0CF2:5130.*\", MODE=\"0660\"",
        "KERNEL==\"hidraw*\", KERNELS==\"0003:0CF2:5130.*\", TAG+=\"uaccess\"",
        "KERNEL==\"hidraw*\", KERNELS==\"0018:0cf2:5130.*\", TAG+=\"uaccess\"",
    ] {
        assert_eq!(i2c_hid_problems(&format!("{without}\n{wrong}\n")).len(), 1, "{wrong}");
    }
    let alternatives = "KERNEL==\"hidraw*\", KERNELS==\"0018:1234:0001.*|0018:0CF2:5130.*\", TAG+=\"uaccess\"";
    assert!(i2c_hid_problems(&format!("{without}\n{alternatives}\n")).is_empty());
}

/// The rules that open a disk's node and aren't word for word one a screen needs: a
/// pattern, a whole vendor or no ids at all would open other disks too.
fn disk_problems(text: &str, needs: &[Need]) -> Vec<String> {
    let screens: Vec<String> = needs
        .iter()
        .filter(|n| n.subsystem == DISK_NODES)
        .map(Need::suggestion)
        .collect();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter(|l| l.contains(&format!("=\"{DISK_NODES}\"")) || l.contains("KERNEL==\"sg"))
        .filter(|l| !screens.iter().any(|s| s == l))
        .map(|l| format!("the rule {l:?} may open a disk that is no screen"))
        .collect()
}

/// What the hwmon rule lacks: a `SUBSYSTEM=="hwmon"` rule whose `ATTR{name}` names
/// every hwmon device whose headers Candela drives, one by one, and no other (the
/// rule makes their `pwm` files writable).
fn hwmon_problems(text: &str) -> Vec<String> {
    let names: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains("SUBSYSTEM==\"hwmon\""))
        .filter_map(|l| {
            l.split(',')
                .map(str::trim)
                .find_map(|part| part.strip_prefix("ATTR{name}=="))
                .map(|v| v.trim().trim_matches('"').to_string())
        })
        .flat_map(|v| v.split('|').map(str::to_string).collect::<Vec<_>>())
        .collect();
    if names.is_empty() {
        return vec!["the hwmon rule for the motherboard's fan headers (SUBSYSTEM==\"hwmon\", ATTR{name}==...) is missing".into()];
    }
    let driven: Vec<&str> = candela_sensors::superio::linux_hwmon_names().collect();
    let mut problems: Vec<String> = driven
        .iter()
        .filter(|n| !names.iter().any(|x| x == *n))
        .map(|n| format!("the hwmon rule doesn't name {n}"))
        .collect();
    problems.extend(
        names
            .iter()
            .filter(|x| !driven.contains(&x.as_str()))
            .map(|x| format!("the hwmon rule names {x:?}, whose headers Candela doesn't drive")),
    );
    problems
}

#[test]
fn the_hwmon_rule_names_exactly_the_driven_chips() {
    let line = |names: &str| {
        format!("ACTION==\"add\", SUBSYSTEM==\"hwmon\", ATTR{{name}}==\"{names}\", RUN+=\"/bin/true\"")
    };
    let all: Vec<&str> = candela_sensors::superio::linux_hwmon_names().collect();
    // The name Candela doesn't drive was nct6687 until wave 2 (open question 54
    // made the NCT6687D under the kernel's nct6683 driver driven); the NCT6686D
    // stays read only.
    assert!(all.contains(&"nct6799") && all.contains(&"it8689") && all.contains(&"nct6687"));
    assert!(!all.contains(&"nct6686"));
    assert_eq!(hwmon_problems(&line(&all.join("|"))), Vec::<String>::new());
    let fewer = hwmon_problems(&line(&all[1..].join("|")));
    assert_eq!(fewer, [format!("the hwmon rule doesn't name {}", all[0])]);
    let more = hwmon_problems(&line(&format!("{}|nct6686", all.join("|"))));
    assert!(more.len() == 1 && more[0].contains("\"nct6686\""), "{more:?}");
    assert_eq!(hwmon_problems("# SUBSYSTEM==\"hwmon\", ATTR{name}==\"nct6799\"").len(), 1, "a comment isn't a rule");
}

#[test]
fn a_disks_node_is_opened_for_exactly_the_screens_that_are_one() {
    let text = std::fs::read_to_string(DOC).unwrap_or_else(|e| panic!("reading {DOC}: {e}"));
    let (disk, others): (Vec<&str>, Vec<&str>) = text.lines().partition(|l| l.contains("\"scsi_generic\""));
    assert_eq!(disk.len(), 1, "{disk:?}");
    let missing = check(&others.join("\n"));
    assert!(missing.len() == 1 && missing[0].starts_with("thermalright_disk_lcd needs"), "{missing:?}");
    for more in [
        disk[0].replace("ATTRS{idVendor}==\"0402\", ATTRS{idProduct}==\"3922\", ", ""),
        disk[0].replace("ATTRS{idProduct}==\"3922\", ", ""),
        disk[0].replace("3922", "39*"),
        disk[0].replace("3922", "3922|5567"),
        disk[0].replace("SUBSYSTEM==\"scsi_generic\"", "KERNEL==\"sg[0-9]*\""),
    ] {
        assert_ne!(more, disk[0]);
        let problems = check(&format!("{text}\n{more}\n"));
        assert!(problems.len() == 1 && problems[0].contains("no screen"), "{more}: {problems:?}");
    }
}

#[test]
fn the_udev_rules_cover_every_driver() {
    let text = std::fs::read_to_string(DOC).unwrap_or_else(|e| panic!("reading {DOC}: {e}"));
    assert!(rules(&text).len() >= 5, "too few rules found in {DOC}");
    let problems = check(&text);
    assert!(
        problems.is_empty(),
        "docs/linux-permissions.md:\n{}",
        problems.join("\n")
    );
    // The check notices a rule that goes missing, and one too many.
    let without_corsair: String = text
        .lines()
        .filter(|l| !(l.contains("SUBSYSTEM==\"hidraw\"") && l.contains("\"1b1c\"")))
        .collect::<Vec<_>>()
        .join("\n");
    let problems = check(&without_corsair);
    assert!(
        !problems.is_empty()
            && problems
                .iter()
                .all(|p| p.contains("corsair_") && p.contains("\"1b1c\"")),
        "{problems:?}"
    );
    let extra =
        format!("{text}\nSUBSYSTEM==\"hidraw\", ATTRS{{idVendor}}==\"045e\", TAG+=\"uaccess\"\n");
    assert!(check(&extra).iter().any(|p| p.contains("045e")));
}

/// Next to the rules from before the `asetek` driver (its descriptor left out, every
/// model counted): its ten coolers' ids added and nothing else changed; `2433:b200`,
/// only recognised, gets no rule.
#[test]
fn the_asetek_coolers_add_their_ten_ids_and_nothing_else() {
    let before = needs_of(&|d| d != candela_drivers::asetek::DRIVER, false);
    let now = needs();
    let gone: Vec<&Need> = before.iter().filter(|n| !now.contains(n)).collect();
    assert!(gone.is_empty(), "{gone:?}");
    let added: Vec<&Need> = now.iter().filter(|n| !before.contains(n)).collect();
    assert!(added.iter().all(|n| n.subsystem == "usb" && n.driver == candela_drivers::asetek::DRIVER), "{added:?}");
    let ids: Vec<(u16, Option<u16>)> = added.iter().map(|n| (n.vid, n.pid)).collect();
    let ten = [0x0C02, 0x0C03, 0x0C07, 0x0C08, 0x0C09, 0x0C0A, 0x0C12, 0x0C13, 0x0C15, 0x0C16];
    assert_eq!(ids, ten.map(|pid| (0x1B1C, Some(pid))));
    assert!(!now.iter().any(|n| (n.vid, n.pid) == (0x2433, Some(0xB200))));
    // Only that id is left out: no other driver's model loses its rule.
    let all = needs_of(&|_| true, false);
    let left_out: Vec<(u16, Option<u16>)> = all.iter().filter(|n| !now.contains(n)).map(|n| (n.vid, n.pid)).collect();
    assert_eq!(left_out, [(0x2433, Some(0xB200))]);
}

#[test]
fn rules_and_globs_read_as_udev_does() {
    let r = &rules(
        r#"# a comment, SUBSYSTEM=="usb", ATTRS{idVendor}=="0416"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0416", ATTRS{idProduct}=="80[0-9a-f][0-9a-f]", TAG+="uaccess", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="3434", MODE="0660"
echo 'KERNEL=="i2c-[0-9]*", GROUP="i2c", MODE="0660"'"#,
    );
    assert_eq!(r.len(), 2, "{r:#?}");
    assert_eq!(
        (r[0].subsystem.as_str(), r[0].vendor.as_str(), r[0].uaccess),
        ("usb", "0416", true)
    );
    assert!(!r[1].uaccess && r[1].product.is_none());
    let need = |subsystem, vid, pid| Need {
        subsystem,
        vid,
        pid,
        driver: "x",
    };
    assert!(need("usb", 0x0416, Some(0x8041)).met_by(&r[0]));
    assert!(!need("usb", 0x0416, Some(0x7391)).met_by(&r[0]));
    assert!(!need("hidraw", 0x0416, Some(0x8041)).met_by(&r[0]));
    assert!(
        !need("usb", 0x0416, None).met_by(&r[0]),
        "a pattern doesn't cover every product"
    );
    assert!(
        !need("hidraw", 0x3434, None).met_by(&r[1]),
        "no access without uaccess"
    );
    for (p, t, want) in [
        ("e30[45]", "e304", true),
        ("e30[45]", "e306", false),
        ("73[0-9a-f][0-9a-f]", "739a", true),
        ("73[0-9a-f][0-9a-f]", "7a9a", false),
        ("1c83|1d93", "1d93", true),
        ("a0*", "a068", true),
        ("a0?", "a068", false),
        ("[!0]123", "1123", true),
        ("[!0]123", "0123", false),
    ] {
        assert_eq!(glob(p, t), want, "{p} {t}");
    }
    assert!(
        need("hidraw", 0x1b1c, Some(0x0c10))
            .suggestion()
            .contains(r#"ATTRS{idProduct}=="0c10""#)
    );
}

/// The AXi power supplies: the dongle family on its serial port, the AX1500i and the
/// AX1600i over raw USB (the dongle never), and no rule for the ids known by name
/// only.
#[test]
fn the_axi_power_supplies_need_their_port_and_usb_rules() {
    let axi: Vec<(&str, u16)> = needs()
        .into_iter()
        .filter(|n| n.driver == axi::DRIVER)
        .map(|n| (n.subsystem, n.pid.unwrap()))
        .collect();
    assert_eq!(axi, [("tty", 0x1c00), ("tty", 0x1c02), ("usb", 0x1c02), ("usb", 0x1c11)]);
    let text = std::fs::read_to_string(DOC).unwrap_or_else(|e| panic!("reading {DOC}: {e}"));
    let without: String = text
        .lines()
        .filter(|l| !(l.contains("SUBSYSTEM==\"usb\"") && l.contains("\"1b1c\"")))
        .collect::<Vec<_>>()
        .join("\n");
    // Other Corsair devices lose their `usb` rules with those lines too (the Asetek
    // coolers): only the power supplies' are counted here.
    let problems: Vec<String> = check(&without).into_iter().filter(|p| p.starts_with("corsair_axi ")).collect();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems.iter().all(|p| p.starts_with("corsair_axi needs: SUBSYSTEM==\"usb\"")), "{problems:?}");
}
