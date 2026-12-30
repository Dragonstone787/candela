//! What goes together when a device is handed back, and how a hand-back reads.

use super::*;

fn seat(kind: Kind, id: &str, keys: &[&str]) -> Seat {
    Seat {
        member: Member {
            id: id.into(),
            name: id.into(),
            kind,
        },
        place: None,
        usb: None,
        keys: keys.iter().map(|k| k.to_string()).collect(),
        off: false,
    }
}

/// The ids of what goes with `id`, in order.
fn with(seats: &[Seat], links: &[(String, String)], id: &str) -> Vec<String> {
    let start = seats.iter().position(|s| s.member.id == id).unwrap();
    group(seats, links, start)
        .into_iter()
        .map(|i| seats[i].member.id.clone())
        .collect()
}

#[test]
fn everything_on_the_same_hardware_goes_together() {
    use Kind::{Device, Screen};
    let seats = [
        // Two drivers on two interfaces of one USB device (one physical key).
        seat(
            Device,
            "hub:lights",
            &["path:/dev/hidraw1", "usb:0cf2:a102:usb-1-4"],
        ),
        seat(
            Device,
            "hub:fans",
            &["path:/dev/hidraw2", "usb:0cf2:a102:usb-1-4"],
        ),
        // A twin of the hub on another port.
        seat(
            Device,
            "hub2:lights",
            &["path:/dev/hidraw3", "usb:0cf2:a102:usb-1-5"],
        ),
        // An AIO's lighting and its screen share its interface.
        seat(Device, "lianli_aio:0416:7391:p", &["path:/dev/hidraw4"]),
        seat(Screen, "lianli_hid_lcd:0416:7391:p", &["path:/dev/hidraw4"]),
        // The wireless controller's clusters share its dongles.
        seat(Device, "wireless:a", &["wireless"]),
        seat(Device, "wireless:b", &["wireless"]),
        // SMBus and network devices each stand alone.
        seat(Device, "smbus:gpu", &["id:smbus:gpu"]),
        seat(Device, "smbus:ram", &["id:smbus:ram"]),
        // A demo device and the screen its drawing names.
        seat(Device, "virtual:aio", &["id:virtual:aio"]),
        seat(Screen, "virtual_lcd:aio", &["id:virtual_lcd:aio"]),
    ];
    let links = vec![("virtual:aio".to_string(), "virtual_lcd:aio".to_string())];
    assert_eq!(with(&seats, &links, "hub:fans"), ["hub:fans", "hub:lights"]);
    assert_eq!(
        with(&seats, &links, "hub2:lights"),
        ["hub2:lights"],
        "the twin stays"
    );
    assert_eq!(
        with(&seats, &links, "lianli_hid_lcd:0416:7391:p"),
        ["lianli_hid_lcd:0416:7391:p", "lianli_aio:0416:7391:p"]
    );
    assert_eq!(
        with(&seats, &links, "wireless:b"),
        ["wireless:b", "wireless:a"]
    );
    assert_eq!(with(&seats, &links, "smbus:ram"), ["smbus:ram"]);
    assert_eq!(
        with(&seats, &links, "virtual:aio"),
        ["virtual:aio", "virtual_lcd:aio"]
    );
    assert_eq!(
        with(&seats, &links, "virtual_lcd:aio"),
        ["virtual_lcd:aio", "virtual:aio"]
    );
    // A link names a device and a screen: a device of the same id as a screen
    // isn't the screen.
    let odd = [seat(Device, "x", &["id:x"]), seat(Device, "y", &["id:y"])];
    let links = vec![("x".to_string(), "y".to_string())];
    assert_eq!(with(&odd, &links, "x"), ["x"]);
}

#[test]
fn a_hand_back_reads_since_when_by_whom_and_with_what() {
    let member = |kind, id: &str| Member {
        id: id.into(),
        name: format!("{id}!"),
        kind,
    };
    let unit = Unit {
        members: vec![
            member(Kind::Device, "virtual:aio"),
            member(Kind::Screen, "virtual_lcd:aio"),
        ],
        since_ms: 1_796_916_612_000,
        by: By::Capture,
        app: None,
        paths: BTreeSet::new(),
        keys: BTreeSet::new(),
        tickets: BTreeSet::from([1]),
        models: Vec::new(),
    };
    let units = [unit];
    assert_eq!(
        view(&units, Kind::Device, "virtual:aio"),
        json!({
            "since": "2026-12-10T15:30:12Z",
            "by": "capture",
            "app": null,
            "with": [{ "id": "virtual_lcd:aio", "name": "virtual_lcd:aio!", "kind": "screen" }],
        })
    );
    assert_eq!(
        view(&units, Kind::Screen, "virtual:aio"),
        Value::Null,
        "a screen of that id isn't"
    );
    assert_eq!(view(&units, Kind::Device, "virtual:hub"), Value::Null);
    let (devices, screens) = handed(&units);
    assert_eq!(devices.ids, BTreeSet::from(["virtual:aio".to_string()]));
    assert_eq!(screens.ids, BTreeSet::from(["virtual_lcd:aio".to_string()]));
}

#[test]
fn the_user_wins_over_a_program_and_a_program_over_a_capture() {
    assert!(By::User.rank() > By::App.rank());
    assert!(By::App.rank() > By::Capture.rank());
}

#[test]
fn taking_back_names_the_programs_still_running_that_fight_over_it() {
    let running: Vec<String> = ["explorer", "l-connect 3", "openrgb"]
        .map(String::from)
        .to_vec();
    let lian_li = [("Lian Li".to_string(), "lianli_uni_hub".to_string())];
    let note =
        |app: &str| format!("{app} is still running: close it first, or both drive the device");
    assert_eq!(
        fight_notes(&running, &lian_li, |_| true),
        [note("L-Connect"), note(crate::vendors::OPENRGB_APP)]
    );
    // One that doesn't matter now (OpenRGB serving Candela) isn't named, nor one
    // for another maker's devices.
    let serving = |app: &str| app != crate::vendors::OPENRGB_APP;
    assert_eq!(
        fight_notes(&running, &lian_li, serving),
        [note("L-Connect")]
    );
    assert!(fight_notes(&running, &[("Corsair".to_string(), "corsair".to_string())], serving).is_empty());
    // The Vial app counts for a VIA keyboard by its driver, whatever its maker.
    let running = ["vial".to_string()];
    let keyboard = [("Another maker".to_string(), candela_drivers::via::DRIVER.to_string())];
    assert_eq!(fight_notes(&running, &keyboard, |_| true), [note(crate::vendors::VIAL_APP)]);
}
