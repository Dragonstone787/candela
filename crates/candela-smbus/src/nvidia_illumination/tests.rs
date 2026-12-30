//! The driver against a fake function table: fake cards behind NVIDIA's function
//! signatures, which answer as NVAPI would and record every call. NVIDIA's real
//! library is never loaded.
//!
//! The cards are nvidia_FE_lighting's test rigs (`linux/tests/rigs/fe5090.rig` and
//! `mock3.rig`, commit fdb3e03692, MIT; see [`super`]), and the fake checks what
//! its mock library (`linux/tests/mock/nvapi.c`) checks: the structure versions,
//! and on a write the zone count and every zone's type.

use super::abi::*;
use super::*;
use candela_core::OutputMode;
use std::sync::{Mutex, MutexGuard};

/// One zone of a fake card.
#[derive(Clone, Copy)]
struct FakeZone {
    zone_type: u32,
    location: u32,
    device: u8,
    /// What it shows now.
    active: ZoneControl,
    /// The card's stored defaults.
    stored: ZoneControl,
}

#[derive(Clone, Debug, PartialEq)]
enum Call {
    ZonesInfo,
    DevicesInfo,
    /// `NvAPI_GPU_ClientIllumZonesGetControl` asked with these flags.
    GetControl {
        flags: u32,
    },
    /// `NvAPI_GPU_ClientIllumZonesSetControl` with this table.
    SetControl(Box<ZoneControlParams>),
}

#[derive(Default)]
struct FakeCard {
    /// What `ZonesGetInfo` answers instead of the zones: `NOT_SUPPORTED` on a card
    /// without lighting.
    info_status: i32,
    zones: Vec<FakeZone>,
    /// Each lighting device's control mode mask; `None`: `DevicesGetInfo` fails.
    devices: Option<Vec<u32>>,
    /// The flags `GetControl` answers with.
    control_flags: u32,
    /// What `SetControl` answers after its checks.
    set_status: i32,
    calls: Vec<(Instant, Call)>,
}

/// The fake card behind a handle: the handle is its `Mutex`'s address.
///
/// # Safety
///
/// `h` comes from [`Rig::card`], whose `Arc` the [`Card`] keeps alive.
unsafe fn fake<'a>(h: Handle) -> MutexGuard<'a, FakeCard> {
    unsafe { &*(h as *const Mutex<FakeCard>) }.lock().unwrap()
}

impl FakeCard {
    fn record(&mut self, call: Call) {
        self.calls.push((Instant::now(), call));
    }
}

unsafe extern "C" fn fake_zones_info(h: Handle, p: *mut ZoneInfoParams) -> i32 {
    let mut card = unsafe { fake(h) };
    let p = unsafe { &mut *p };
    card.record(Call::ZonesInfo);
    if card.info_status != OK {
        return card.info_status;
    }
    if p.version != ZONE_INFO_PARAMS_VER {
        return -9;
    }
    p.num_illum_zones = card.zones.len() as u32;
    for (slot, z) in p.zones.iter_mut().zip(&card.zones) {
        slot.zone_type = z.zone_type;
        slot.illum_device_idx = z.device;
        slot.zone_location = z.location;
    }
    OK
}

unsafe extern "C" fn fake_devices_info(h: Handle, p: *mut DeviceInfoParams) -> i32 {
    let mut card = unsafe { fake(h) };
    let p = unsafe { &mut *p };
    card.record(Call::DevicesInfo);
    let Some(masks) = card.devices.clone() else {
        return -1;
    };
    if p.version != DEVICE_INFO_PARAMS_VER {
        return -9;
    }
    p.num_illum_devices = masks.len() as u32;
    for (slot, mask) in p.devices.iter_mut().zip(masks) {
        slot.device_type = 1;
        slot.ctrl_mode_mask = mask;
    }
    OK
}

unsafe extern "C" fn fake_get_control(h: Handle, p: *mut ZoneControlParams) -> i32 {
    let mut card = unsafe { fake(h) };
    let p = unsafe { &mut *p };
    card.record(Call::GetControl { flags: p.flags });
    if p.version != ZONE_CONTROL_PARAMS_VER {
        return -9;
    }
    let stored = p.flags & FLAG_DEFAULT != 0;
    p.flags = card.control_flags;
    p.num_illum_zones_control = card.zones.len() as u32;
    for (slot, z) in p.zones.iter_mut().zip(&card.zones) {
        *slot = if stored { z.stored } else { z.active };
    }
    OK
}

unsafe extern "C" fn fake_set_control(h: Handle, p: *mut ZoneControlParams) -> i32 {
    let mut card = unsafe { fake(h) };
    let table = unsafe { &*p };
    card.record(Call::SetControl(Box::new(*table)));
    if table.version != ZONE_CONTROL_PARAMS_VER {
        return -9;
    }
    if table.num_illum_zones_control as usize != card.zones.len()
        || table
            .zones
            .iter()
            .zip(&card.zones)
            .any(|(t, z)| t.zone_type != z.zone_type)
    {
        return -5;
    }
    if card.set_status != OK {
        return card.set_status;
    }
    let stored = table.flags & FLAG_DEFAULT != 0;
    for (z, t) in card.zones.iter_mut().zip(&table.zones) {
        if stored {
            z.stored = *t;
        } else {
            z.active = *t;
        }
    }
    OK
}

const FAKE: Functions = Functions {
    zones_info: fake_zones_info,
    zones_control: fake_get_control,
    set_zones_control: fake_set_control,
    devices_info: Some(fake_devices_info),
};

/// A fake card and what Candela knows of it.
struct Rig {
    fake: Arc<Mutex<FakeCard>>,
    facts: CardFacts,
}

impl Rig {
    /// The card's functions, unpaced unless a test paces them.
    fn card(&self) -> Card {
        let handle: Handle = Arc::as_ptr(&self.fake).cast_mut().cast();
        let mut card = Card::new(FAKE, handle, self.fake.clone());
        card.pacer.gap = Duration::ZERO;
        card
    }

    fn open(&self) -> NvidiaIllumination {
        open(self.card(), &self.facts)
            .unwrap()
            .expect("the card has lighting zones")
    }

    fn set(&self, f: impl FnOnce(&mut FakeCard)) {
        f(&mut self.fake.lock().unwrap());
    }

    fn calls(&self) -> Vec<Call> {
        self.fake
            .lock()
            .unwrap()
            .calls
            .iter()
            .map(|(_, c)| c.clone())
            .collect()
    }

    fn writes(&self) -> Vec<Box<ZoneControlParams>> {
        self.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::SetControl(t) => Some(t),
                _ => None,
            })
            .collect()
    }

    fn active(&self) -> Vec<ZoneControl> {
        self.fake
            .lock()
            .unwrap()
            .zones
            .iter()
            .map(|z| z.active)
            .collect()
    }

    fn stored(&self) -> Vec<ZoneControl> {
        self.fake
            .lock()
            .unwrap()
            .zones
            .iter()
            .map(|z| z.stored)
            .collect()
    }
}

fn rig(card: FakeCard, facts: CardFacts) -> Rig {
    Rig {
        fake: Arc::new(Mutex::new(card)),
        facts,
    }
}

fn manual(zone_type: u32, m: Manual) -> ZoneControl {
    let mut zone = ZoneControl {
        zone_type,
        ..ZoneControl::ZERO
    };
    assert!(write_manual(&mut zone, m));
    zone
}

fn brightness(b: u8) -> Manual {
    Manual {
        brightness: b,
        ..Manual::default()
    }
}

fn rgbw(r: u8, g: u8, b: u8, w: u8, brightness: u8) -> Manual {
    Manual {
        r,
        g,
        b,
        w,
        brightness,
    }
}

fn single(location: u32, device: u8, br: u8) -> FakeZone {
    FakeZone {
        zone_type: ZONE_TYPE_SINGLE_COLOR,
        location,
        device,
        active: manual(ZONE_TYPE_SINGLE_COLOR, brightness(br)),
        stored: manual(ZONE_TYPE_SINGLE_COLOR, brightness(100)),
    }
}

fn ids(device: u16, subsystem_device: u16) -> PciIds {
    PciIds {
        vendor: 0x10DE,
        device,
        subsystem_vendor: 0x10DE,
        subsystem_device,
    }
}

fn at(bus: u8) -> Option<PciAddress> {
    Some(PciAddress {
        bus,
        device: 0,
        function: 0,
    })
}

/// fe5090.rig: an RTX 5090 Founders Edition, three single-colour zones, each on a
/// lighting device of its own that takes the manual mode only.
fn fe_5090() -> Rig {
    rig(
        FakeCard {
            zones: vec![
                single(LOCATION_GPU_FRONT_0, 0, 50),
                single(LOCATION_GPU_TOP_0, 1, 60),
                single(LOCATION_GPU_BACK_0, 2, 60),
            ],
            devices: Some(vec![1 << CTRL_MODE_MANUAL; 3]),
            ..FakeCard::default()
        },
        CardFacts {
            index: 0,
            name: Some("NVIDIA GeForce RTX 5090".into()),
            ids: Some(ids(0x2B85, 0x2057)),
            address: at(1),
        },
    )
}

/// mock3.rig's RTX 4090: an RGB zone and two RGBW zones, whose lighting devices
/// take the manual and the piecewise-linear modes.
fn rtx_4090() -> Rig {
    let zone = |zone_type, location, device, active, stored| FakeZone {
        zone_type,
        location,
        device,
        active: manual(zone_type, active),
        stored: manual(zone_type, stored),
    };
    rig(
        FakeCard {
            zones: vec![
                zone(
                    ZONE_TYPE_RGB,
                    LOCATION_GPU_TOP_0,
                    0,
                    rgbw(255, 72, 0, 0, 85),
                    rgbw(255, 255, 255, 0, 100),
                ),
                zone(
                    ZONE_TYPE_RGBW,
                    LOCATION_GPU_FRONT_0,
                    1,
                    rgbw(9, 8, 7, 6, 10),
                    rgbw(255, 255, 255, 255, 100),
                ),
                zone(
                    ZONE_TYPE_RGBW,
                    LOCATION_GPU_BACK_0,
                    1,
                    rgbw(40, 120, 255, 60, 60),
                    rgbw(255, 255, 255, 255, 100),
                ),
            ],
            devices: Some(vec![0x3, 0x3]),
            ..FakeCard::default()
        },
        CardFacts {
            index: 1,
            name: Some("NVIDIA GeForce RTX 4090".into()),
            ids: Some(ids(0x2684, 0x1670)),
            address: at(2),
        },
    )
}

/// mock3.rig's RTX A2000, which has no lighting: `ZonesGetInfo` answers
/// `NVAPI_NOT_SUPPORTED`.
fn rtx_a2000() -> Rig {
    rig(
        FakeCard {
            info_status: NOT_SUPPORTED,
            ..FakeCard::default()
        },
        CardFacts {
            index: 2,
            name: Some("NVIDIA RTX A2000 12GB".into()),
            ids: Some(ids(0x2571, 0x1611)),
            address: at(3),
        },
    )
}

fn names(dev: &NvidiaIllumination) -> Vec<&str> {
    dev.zones().iter().map(|z| z.name.as_str()).collect()
}

#[test]
fn a_card_without_lighting_is_left_alone() {
    let rig = rtx_a2000();
    assert!(open(rig.card(), &rig.facts).unwrap().is_none());
    assert_eq!(
        rig.calls(),
        [Call::ZonesInfo],
        "nothing read past the first answer"
    );
}

#[test]
fn the_founders_edition_card_is_a_device_with_its_three_lights() {
    let rig = fe_5090();
    let dev = rig.open();
    let info = dev.info();
    assert_eq!(info.id, "nvidia_illumination:pci-01:00.0");
    assert_eq!(info.name, "NVIDIA GeForce RTX 5090");
    assert_eq!(
        (info.vendor.as_str(), info.kind, info.driver.as_str()),
        ("NVIDIA", DeviceKind::Gpu, DRIVER)
    );
    assert_eq!(
        info.location,
        "NVAPI GPU 0 (PCI 01:00.0), 10DE:2B85 (subsystem 10DE:2057), lighting zones"
    );
    assert_eq!(names(&dev), ["Front", "Top", "Back"]);
    assert!(
        dev.zones()
            .iter()
            .all(|z| z.led_count == 1 && z.layout == ZoneLayout::Single)
    );
    // Opening reads the zones, the active values and the devices; it writes nothing.
    assert_eq!(
        rig.calls(),
        [
            Call::ZonesInfo,
            Call::GetControl { flags: 0 },
            Call::DevicesInfo
        ]
    );

    let caps = dev.capabilities();
    assert!(matches!(caps.output, OutputMode::Live { max_fps } if max_fps == MAX_FPS));
    assert_eq!(caps.keepalive_ms, None);
    assert_eq!(
        caps.notes[0],
        "Experimental: not yet tested on real hardware."
    );
    assert!(
        caps.notes.contains(
            &"Front, Top and Back have one colour only: Candela sets their brightness from each \
          colour's brightness."
                .to_string()
        )
    );
}

#[test]
fn a_card_without_an_address_is_named_by_its_index() {
    let mut rig = fe_5090();
    rig.facts.address = None;
    rig.facts.name = None;
    let dev = rig.open();
    assert_eq!(dev.info().id, "nvidia_illumination:nvapi-0");
    assert_eq!(dev.info().name, "NVIDIA graphics card");
    assert!(
        dev.info()
            .location
            .starts_with("NVAPI GPU 0 (PCI address unknown)")
    );
}

#[test]
fn colours_go_out_as_each_zone_types_manual_values() {
    let rig = rtx_4090();
    let mut dev = rig.open();
    assert_eq!(names(&dev), ["Top", "Front", "Back"]);
    dev.start().unwrap();
    dev.write_frame(&[
        Rgb::new(10, 20, 30),
        Rgb::new(40, 50, 60),
        Rgb::new(70, 80, 90),
    ])
    .unwrap();
    let writes = rig.writes();
    assert_eq!(writes.len(), 1, "one write for every zone");
    let shown: Vec<Option<Manual>> = writes[0].zones[..3].iter().map(read_manual).collect();
    assert_eq!(
        shown,
        [
            Some(rgbw(10, 20, 30, 0, 100)),
            Some(rgbw(40, 50, 60, 0, 100)),
            Some(rgbw(70, 80, 90, 0, 100)),
        ]
    );
    assert_eq!(rig.active(), writes[0].zones[..3], "the card shows them");
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.starts_with("White LEDs stay off"))
    );
}

#[test]
fn single_colour_zones_take_the_brightest_channel() {
    let rig = fe_5090();
    let mut dev = rig.open();
    dev.start().unwrap();
    dev.write_frame(&[Rgb::new(255, 0, 0), Rgb::new(0, 128, 64), Rgb::BLACK])
        .unwrap();
    let table = rig.writes().pop().unwrap();
    let levels: Vec<u8> = table.zones[..3]
        .iter()
        .map(|z| read_manual(z).unwrap().brightness)
        .collect();
    assert_eq!(levels, [100, 50, 0]);
    assert_eq!(
        [
            percent(0),
            percent(1),
            percent(3),
            percent(254),
            percent(255)
        ],
        [0, 0, 1, 100, 100]
    );
}

#[test]
fn a_frame_goes_out_only_when_it_changes() {
    let rig = rtx_4090();
    let mut dev = rig.open();
    dev.start().unwrap();
    let frame = [Rgb::new(1, 2, 3); 3];
    dev.write_frame(&frame).unwrap();
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.writes().len(), 1);
    // The service's resend: once a second after the last change, never after that.
    assert_eq!(
        dev.resend(),
        Resend {
            first: Some(Duration::from_secs(1)),
            every: None
        }
    );
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.writes().len(), 2);
    dev.write_frame(&[Rgb::new(1, 2, 4), frame[1], frame[2]])
        .unwrap();
    assert_eq!(rig.writes().len(), 3);
}

#[test]
fn stopping_hands_back_the_cards_own_table_byte_for_byte() {
    let rig = rtx_4090();
    // The back zone runs the card's own effect; reserved bytes are set too.
    rig.set(|card| {
        let mut data = [0u8; 128];
        data[..32].copy_from_slice(&std::array::from_fn::<u8, 32, _>(|i| i as u8 + 1));
        card.zones[2].active = ZoneControl {
            zone_type: ZONE_TYPE_RGBW,
            ctrl_mode: CTRL_MODE_PIECEWISE_LINEAR,
            data,
            rsvd: [5; 64],
        };
        card.zones[0].active.rsvd = [9; 64];
    });
    let before = rig.active();
    let mut dev = rig.open();
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 3]).unwrap();
    let sent = rig.writes().pop().unwrap();
    assert_eq!(
        sent.zones[2].ctrl_mode, CTRL_MODE_MANUAL,
        "manual mode while Candela drives it"
    );
    assert_eq!((sent.zones[0].rsvd, sent.zones[2].rsvd), ([9; 64], [5; 64]));
    assert_ne!(rig.active(), before);

    dev.stop().unwrap();
    let back = rig.writes().pop().unwrap();
    let mut expected = ZoneControlParams::request();
    expected.num_illum_zones_control = 3;
    expected.zones[..3].copy_from_slice(&before);
    assert_eq!(back, expected, "the table as read, unchanged");
    assert_eq!(rig.active(), before, "the effect runs again");
    // Stopped: nothing more goes out.
    dev.stop().unwrap();
    assert_eq!(rig.writes().len(), 2);
}

#[test]
fn stopping_without_a_write_sends_nothing() {
    let rig = fe_5090();
    let mut dev = rig.open();
    dev.stop().unwrap();
    dev.start().unwrap();
    dev.stop().unwrap();
    assert!(rig.writes().is_empty());
}

#[test]
fn start_reads_what_to_hand_back_and_refuses_changed_zones() {
    let rig = fe_5090();
    let mut dev = rig.open();
    // Another program dimmed the front light after the card was opened: that is
    // what Candela hands back.
    rig.set(|card| card.zones[0].active = manual(ZONE_TYPE_SINGLE_COLOR, brightness(20)));
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 3]).unwrap();
    dev.stop().unwrap();
    let back = rig.writes().pop().unwrap();
    assert_eq!(read_manual(&back.zones[0]), Some(brightness(20)));

    // A second start without a stop keeps what it read the first time.
    dev.start().unwrap();
    dev.write_frame(&[Rgb::BLACK; 3]).unwrap();
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(
        read_manual(&rig.writes().pop().unwrap().zones[0]),
        Some(brightness(20))
    );

    rig.set(|card| {
        card.zones.pop();
    });
    let writes = rig.writes().len();
    assert!(matches!(dev.start(), Err(DeviceError::Protocol(_))));
    assert!(matches!(
        dev.write_frame(&[Rgb::WHITE; 3]),
        Err(DeviceError::Protocol(_))
    ));
    assert_eq!(rig.writes().len(), writes, "nothing sent to a changed card");
}

#[test]
fn nothing_outside_the_allow_list_goes_out() {
    let rig = rtx_4090();
    let mut dev = rig.open();
    dev.start().unwrap();
    let own = dev.own.clone();
    let mask = dev.mask;
    let good = {
        let mut t = own.clone();
        assert!(write_manual(&mut t.zones[0], rgbw(1, 2, 3, 0, 100)));
        t
    };
    let bad = |what: &'static str, f: &dyn Fn(&mut ZoneControlParams)| {
        let mut t = good.clone();
        f(&mut t);
        (what, t)
    };
    let cases = [
        bad("the stored defaults", &|t| t.flags |= FLAG_DEFAULT),
        ("the card's own values as stored defaults", {
            let mut t = own.clone();
            t.flags |= FLAG_DEFAULT;
            t
        }),
        bad("reserved flag bits", &|t| t.flags |= 1 << 31),
        bad("another structure version", &|t| {
            t.version = ZONE_CONTROL_PARAMS_VER + 1
        }),
        bad("one zone more", &|t| t.num_illum_zones_control += 1),
        bad("one zone less", &|t| t.num_illum_zones_control -= 1),
        bad("the table's reserved bytes", &|t| t.rsvd[0] = 1),
        bad("a piecewise-linear effect", &|t| {
            t.zones[0].ctrl_mode = CTRL_MODE_PIECEWISE_LINEAR
        }),
        bad("an invalid control mode", &|t| t.zones[0].ctrl_mode = 0xFF),
        bad("another zone type", &|t| {
            t.zones[0].zone_type = ZONE_TYPE_RGBW
        }),
        bad("an unknown zone type", &|t| t.zones[0].zone_type = 7),
        bad("a zone's reserved bytes", &|t| t.zones[0].rsvd[3] = 1),
        bad("a byte past the manual values", &|t| t.zones[0].data[4] = 1),
        bad("piecewise-linear values", &|t| t.zones[0].data[20] = 1),
        bad("the type's reserved bytes", &|t| t.zones[0].data[127] = 1),
        bad("a brightness over 100", &|t| t.zones[0].data[3] = 101),
        bad("a zone past the card's", &|t| t.zones[3] = t.zones[0]),
        bad("the last zone slot", &|t| {
            t.zones[ZONES_MAX - 1].ctrl_mode = 1
        }),
    ];
    for (what, table) in &cases {
        assert!(allowed(table, &own, mask).is_err(), "{what}");
        assert!(
            matches!(
                dev.card.send(table, &own, mask),
                Err(DeviceError::Protocol(_))
            ),
            "{what}"
        );
    }
    // A zone Candela doesn't drive may only go out as the card had it.
    assert!(allowed(&good, &own, mask & !1).is_err());
    assert!(rig.writes().is_empty(), "nothing went out");

    // What may: the good table and the card's own.
    assert_eq!(allowed(&good, &own, mask), Ok(()));
    assert_eq!(allowed(&own, &own, 0), Ok(()));
    dev.card.send(&good, &own, mask).unwrap();
    assert_eq!(rig.writes().len(), 1);
}

#[test]
fn the_stored_defaults_are_never_read_or_written() {
    let rig = rtx_4090();
    let stored = rig.stored();
    let mut dev = rig.open();
    for _ in 0..2 {
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3); 3]).unwrap();
        dev.write_frame(&[Rgb::new(4, 5, 6); 3]).unwrap();
        dev.stop().unwrap();
    }
    let calls = rig.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| matches!(c, Call::SetControl(_)))
            .count(),
        6
    );
    for call in calls {
        match call {
            Call::GetControl { flags } => assert_eq!(flags & FLAG_DEFAULT, 0),
            Call::SetControl(t) => assert_eq!(t.flags & FLAG_DEFAULT, 0),
            _ => {}
        }
    }
    assert_eq!(rig.stored(), stored);
}

#[test]
fn a_table_read_as_the_stored_defaults_is_left_alone() {
    let rig = fe_5090();
    rig.set(|card| card.control_flags = FLAG_DEFAULT);
    let note = open(rig.card(), &rig.facts).err().unwrap();
    assert!(note.contains("can't be handed back"), "{note}");
    assert!(rig.writes().is_empty());
}

#[test]
fn zones_whose_device_takes_no_manual_values_are_left_to_the_card() {
    let rig = rtx_4090();
    // The front and back zones' device runs piecewise-linear effects only.
    rig.set(|card| card.devices = Some(vec![0x3, 1 << CTRL_MODE_PIECEWISE_LINEAR]));
    let before = rig.active();
    let mut dev = rig.open();
    assert_eq!(names(&dev), ["Top"]);
    let notes = dev.capabilities().notes;
    assert!(notes.contains(
        &"Zone 2 (RGBW, Front) is left to the card: its lighting device takes no manual values."
            .to_string()
    ));
    dev.start().unwrap();
    dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
    let sent = rig.writes().pop().unwrap();
    assert_eq!(read_manual(&sent.zones[0]), Some(rgbw(1, 2, 3, 0, 100)));
    assert_eq!(sent.zones[1..3], before[1..3], "as the card had them");

    // Without the device list every zone is offered, as felight does.
    let rig = rtx_4090();
    rig.set(|card| card.devices = None);
    assert_eq!(rig.open().zones().len(), 3);
}

#[test]
fn a_card_none_of_whose_zones_takes_colours_is_not_opened() {
    let rig = fe_5090();
    rig.set(|card| card.devices = Some(vec![1 << CTRL_MODE_PIECEWISE_LINEAR; 3]));
    let note = open(rig.card(), &rig.facts).err().unwrap();
    assert_eq!(
        note,
        "NVIDIA GeForce RTX 5090: none of its 3 lighting zones takes colours from Candela; left alone"
    );
    let rig = fe_5090();
    rig.set(|card| card.zones[1].zone_type = ZONE_TYPE_INVALID);
    let dev = rig.open();
    assert_eq!(names(&dev), ["Front", "Back"]);
}

#[test]
fn a_failed_read_is_a_note() {
    let rig = fe_5090();
    rig.set(|card| card.info_status = -137);
    let note = open(rig.card(), &rig.facts).err().unwrap();
    assert!(note.contains("NVAPI_INVALID_USER_PRIVILEGE"), "{note}");
}

#[test]
fn a_failed_write_goes_out_again_with_the_next_frame() {
    let rig = fe_5090();
    let mut dev = rig.open();
    dev.start().unwrap();
    rig.set(|card| card.set_status = -1);
    let frame = [Rgb::WHITE; 3];
    assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Io(_))));
    rig.set(|card| card.set_status = OK);
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.writes().len(), 2);
    // A card that went away is a disconnection.
    assert!(matches!(error(-10), DeviceError::Disconnected));
    assert!(matches!(error(-104), DeviceError::Io(e) if e.contains("NVAPI_NOT_SUPPORTED")));
}

#[test]
fn frames_need_a_start_and_a_colour_for_every_zone() {
    let rig = fe_5090();
    let mut dev = rig.open();
    assert!(matches!(
        dev.write_frame(&[Rgb::WHITE; 3]),
        Err(DeviceError::Protocol(_))
    ));
    dev.start().unwrap();
    assert!(matches!(
        dev.write_frame(&[Rgb::WHITE; 2]),
        Err(DeviceError::Protocol(_))
    ));
    assert!(rig.writes().is_empty());
}

#[test]
fn calls_to_a_card_are_30_ms_apart() {
    let rig = fe_5090();
    let mut card = rig.card();
    card.pacer.gap = GAP;
    let mut dev = open(card, &rig.facts).unwrap().unwrap();
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 3]).unwrap();
    dev.stop().unwrap();
    let times: Vec<Instant> = rig
        .fake
        .lock()
        .unwrap()
        .calls
        .iter()
        .map(|(t, _)| *t)
        .collect();
    // Zones, values, devices; values again; the frame; the hand-back.
    assert_eq!(times.len(), 6);
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= GAP, "{:?}", pair[1] - pair[0]);
    }
}

#[test]
fn cards_the_i2c_drivers_know_are_left_to_them() {
    // A ROG Astral RTX 5090, in the ENE driver's list.
    let astral = PciIds {
        vendor: 0x10DE,
        device: 0x2B85,
        subsystem_vendor: 0x1043,
        subsystem_device: 0x89E3,
    };
    assert!(crate::ene::find_gpu(&astral).is_some());
    let gigabyte = PciIds {
        vendor: 0x10DE,
        device: 0x2204,
        subsystem_vendor: 0x1458,
        subsystem_device: 0x4043,
    };
    let both = GpuDrivers::of(&[GpuDriver::Ene, GpuDriver::Gigabyte]);
    let ene = GpuDrivers::of(&[GpuDriver::Ene]);
    let giga = GpuDrivers::of(&[GpuDriver::Gigabyte]);
    let off = GpuDrivers::default();
    let mut facts = fe_5090().facts;
    let mut note = |ids: Option<PciIds>, on: GpuDrivers| {
        facts.ids = ids;
        facts.name = Some("NVIDIA GeForce RTX".into());
        lit_elsewhere(&facts, on, |_| false)
    };
    for on in [ene, both] {
        let said = note(Some(astral), on).unwrap();
        assert!(said.starts_with("NVIDIA GeForce RTX: lit through its ENE controller"), "{said}");
    }
    for on in [giga, both] {
        let said = note(Some(gigabyte), on).unwrap();
        assert!(said.contains("lit by the Gigabyte graphics cards driver"), "{said}");
    }
    // With its driver off, a card's zones are offered, whatever the other does.
    assert!(note(Some(astral), giga).is_none() && note(Some(gigabyte), ene).is_none());
    assert!(note(Some(astral), off).is_none() && note(Some(gigabyte), off).is_none());
    assert!(note(Some(ids(0x2B85, 0x2057)), both).is_none(), "a Founders Edition card");
    // So for every other maker's card with a driver.
    let zotac = PciIds {
        subsystem_vendor: 0x19DA,
        ..ids(0x2C02, 0x1762)
    };
    let theirs = GpuDrivers::of(&[GpuDriver::Zotac]);
    let said = note(Some(zotac), theirs).unwrap();
    assert!(said.contains("lit by the Zotac graphics cards driver"), "{said}");
    assert!(note(Some(zotac), both).is_none());
    // Without its ids a card may be one of theirs: left to them while one is on.
    for (on, maker) in [(ene, "the ASUS graphics"), (giga, "the Gigabyte graphics"), (both, "ASUS or Gigabyte")] {
        let said = note(None, on).unwrap();
        assert!(said.contains("NVAPI doesn't give its PCI ids") && said.contains(maker), "{said}");
    }
    assert!(note(None, off).is_none());
}

/// Ids that many makers' cards carry: the zones are only left to the driver that lists
/// them where the card's controller said it is that driver's.
#[test]
fn a_card_with_shared_ids_keeps_its_zones_unless_its_i2c_driver_has_it() {
    let on = GpuDrivers::of(&[GpuDriver::Palit]);
    let mut facts = fe_5090().facts;
    facts.ids = Some(ids(0x2503, 0x2503));
    assert!(on.find(&facts.ids.unwrap()).is_some());
    let id = format!("{}:{}", crate::palit_gpu::DRIVER, facts.key());
    assert!(lit_elsewhere(&facts, on, |_| false).is_none());
    let said = lit_elsewhere(&facts, on, |open| open == id).unwrap();
    assert!(said.contains("lit by the Palit/Gainward graphics cards"));
    // A card with Palit's own ids is that driver's either way.
    facts.ids = Some(PciIds {
        subsystem_vendor: 0x1569,
        ..ids(0x2503, 0x2503)
    });
    assert!(lit_elsewhere(&facts, on, |_| false).is_some());
}

#[test]
fn zones_are_named_by_where_they_sit() {
    let names = zone_names(&[
        (0, LOCATION_GPU_FRONT_0),
        (1, LOCATION_GPU_FRONT_0),
        (2, LOCATION_SLI_TOP_0),
        (3, 0x14),
        (4, LOCATION_INVALID),
    ]);
    assert_eq!(
        names,
        ["Front 1", "Front 2", "SLI bridge", "Zone 4", "Zone 5"]
    );
    assert_eq!(list(&["Front"]), "Front");
    assert_eq!(list(&["Front", "Back"]), "Front and Back");
}
