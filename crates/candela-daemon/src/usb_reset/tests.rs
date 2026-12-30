//! The rules of the USB reset, with a fake USB tree: which device and port, the ways
//! and their order, the limits, the rights and the messages.

use super::*;
use crate::web::tests::TestApp;
use candela_core::{Capabilities, Device, DeviceError, DeviceKind, DeviceResult, Rgb, ZoneInfo, ZoneLayout};

const NODE: &str = r"USB\VID_1B1C&PID_0C0B\8&2F1&0&3";
const HUB: &str = r"USB\VID_05E3&PID_0608\7&1A&0&4";
const ID: &str = "corsair_lighting_node:1b1c:0c0b:N1";
const PATH: &str = r"\\?\hid#vid_1b1c&pid_0c0b#9&1";

/// What a [`FakeUsb`] has and was told.
struct Tree {
    present: bool,
    place: Result<Place, String>,
    on_port: Result<OnPort, String>,
    cycle: Result<(), String>,
    restart: Result<(), String>,
    done: Vec<String>,
}

#[derive(Clone)]
pub struct FakeUsb(Arc<Mutex<Tree>>);

impl Default for FakeUsb {
    /// A Lighting Node Pro on port 3 of a hub, everything as it should be.
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Tree {
            present: true,
            place: Ok(Place { hub: HUB.into(), port: 3, driver_key: r"{745A17A0}\0007".into() }),
            on_port: Ok(OnPort { ids: (0x1b1c, 0x0c0b), is_hub: false, connected: true, driver_key: r"{745a17a0}\0007".into() }),
            cycle: Ok(()),
            restart: Ok(()),
            done: Vec::new(),
        })))
    }
}

impl FakeUsb {
    fn with(change: impl FnOnce(&mut Tree)) -> Self {
        let f = Self::default();
        change(&mut lock(&f.0));
        f
    }
    fn done(&self) -> Vec<String> {
        lock(&self.0).done.clone()
    }
}

impl Usb for FakeUsb {
    fn instance_of(&self, path: &str) -> Option<String> {
        (path == PATH).then(|| NODE.to_string())
    }
    fn present(&self, _: &str) -> bool {
        lock(&self.0).present
    }
    fn place(&self, _: &str) -> Result<Place, String> {
        lock(&self.0).place.clone()
    }
    fn on_port(&self, _: &str, _: u32) -> Result<OnPort, String> {
        lock(&self.0).on_port.clone()
    }
    fn cycle(&self, hub: &str, port: u32) -> Result<(), String> {
        let mut t = lock(&self.0);
        t.done.push(format!("cycle {hub} {port}"));
        t.cycle.clone()
    }
    fn restart(&self, instance: &str) -> Result<(), String> {
        let mut t = lock(&self.0);
        t.done.push(format!("restart {instance}"));
        t.restart.clone()
    }
}

#[test]
fn only_the_lighting_node_pros_own_usb_device_counts() {
    assert_eq!(unit_ids(NODE), Some((0x1b1c, 0x0c0b)));
    assert_eq!(unit_ids(r"usb\vid_1b1c&pid_1d04\ABC123"), Some((0x1b1c, 0x1d04)));
    for no in [
        r"USB\VID_1B1C&PID_0C10\ABC",            // a Commander Pro: fans
        r"USB\VID_1B1C&PID_1D00\ABC",            // the same in a case
        r"USB\VID_1B1C&PID_0C1A\ABC",            // a Lighting Node Core
        HUB,
        r"USB\ROOT_HUB30\4&1&0&0",
        r"USB\VID_1B1C&PID_0C0B&MI_00\8&1",      // an interface
        r"HID\VID_1B1C&PID_0C0B\9&1",
        r"USB\VID_1B1C&PID_0C0B\",
        r"USB\VID_1B1C&PID_0C0B\a\b",
        "USB\\VID_1B1C&PID_0C0B\\a\" --other",
        "",
    ] {
        assert_eq!(unit_ids(no), None, "{no}");
    }
}

#[test]
fn the_port_is_reset_when_it_is_surely_the_units() {
    let usb = FakeUsb::default();
    assert_eq!(reset(&usb, NODE, Way::Port), Ok(Way::Port));
    assert_eq!(usb.done(), [format!("cycle {HUB} 3")]);
}

#[test]
fn any_doubt_about_the_port_and_nothing_is_done() {
    let seen = |change: fn(&mut OnPort)| FakeUsb::with(|t| change(t.on_port.as_mut().unwrap()));
    for usb in [
        seen(|p| p.ids = (0x1b1c, 0x0c10)),
        seen(|p| p.is_hub = true),
        seen(|p| p.connected = false),
        // Another Lighting Node Pro on the same hub.
        seen(|p| p.driver_key = r"{745a17a0}\0008".into()),
        FakeUsb::with(|t| {
            t.place.as_mut().unwrap().driver_key.clear();
            t.on_port.as_mut().unwrap().driver_key.clear();
        }),
        FakeUsb::with(|t| t.place = Err("no port".into())),
        FakeUsb::with(|t| t.present = false),
    ] {
        assert!(matches!(reset(&usb, NODE, Way::Port), Err(ResetError::Doubt(_))));
        assert!(usb.done().is_empty(), "{:?}", usb.done());
    }
    let usb = FakeUsb::default();
    assert!(matches!(reset(&usb, r"USB\VID_1B1C&PID_0C10\A", Way::Device), Err(ResetError::Doubt(_))));
    assert!(usb.done().is_empty());
}

#[test]
fn the_device_is_restarted_when_the_port_cant_be() {
    let usb = FakeUsb::with(|t| t.cycle = Err("Windows error 50".into()));
    assert_eq!(reset(&usb, NODE, Way::Port), Ok(Way::Device));
    assert_eq!(usb.done(), [format!("cycle {HUB} 3"), format!("restart {NODE}")]);
    let usb = FakeUsb::with(|t| t.on_port = Err("no hub interface".into()));
    assert_eq!(reset(&usb, NODE, Way::Port), Ok(Way::Device));
    let usb = FakeUsb::with(|t| t.restart = Err("vetoed".into()));
    assert_eq!(reset(&usb, NODE, Way::Device), Err(ResetError::Failed("vetoed".into())));
    assert_eq!(usb.done(), [format!("restart {NODE}")]);
}

#[test]
fn the_hubs_answers_are_read() {
    let mut info = vec![0u8; INFO_LEN];
    info[0] = 3;
    info[12..16].copy_from_slice(&[0x1c, 0x1b, 0x0b, 0x0c]);
    info[31] = 1;
    let mut key = vec![3, 0, 0, 0, 14, 0, 0, 0];
    key.extend("k7\0junk".encode_utf16().flat_map(u16::to_le_bytes));
    let want = OnPort { ids: (0x1b1c, 0x0c0b), is_hub: false, connected: true, driver_key: "k7".into() };
    assert_eq!(parse_port(3, &info, &key), Some(want));
    assert_eq!(parse_port(4, &info, &key), None, "another port");
    assert_eq!(parse_port(3, &info[..34], &key), None);
    assert_eq!(parse_port(3, &info, &key[..8]), None);
    info[24] = 1;
    assert!(parse_port(3, &info, &key).unwrap().is_hub);
}

#[test]
fn the_helper_checks_for_itself_and_says_how_it_went() {
    let run = |usb: &FakeUsb, args: &[&str]| {
        helper_result(helper(usb, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>()))
    };
    let usb = FakeUsb::default();
    assert_eq!(run(&usb, &[NODE]), Ok(Way::Port));
    assert_eq!(run(&usb, &[NODE, "device"]), Ok(Way::Device));
    let before = usb.done().len();
    assert!(matches!(run(&usb, &[]), Err(ResetError::Doubt(_))));
    assert!(matches!(run(&usb, &[HUB]), Err(ResetError::Doubt(_))));
    assert!(matches!(run(&usb, &[NODE, "all"]), Err(ResetError::Doubt(_))));
    assert_eq!(usb.done().len(), before);
    let usb = FakeUsb::with(|t| t.restart = Err("vetoed".into()));
    assert!(matches!(run(&usb, &[NODE, "device"]), Err(ResetError::Failed(_))));
    assert!(matches!(helper_result(0), Err(ResetError::Failed(_))), "no word from the helper");
}

fn hung(at: Instant) -> Unit {
    Unit { hung: Some((at, "18:44".into())), note: "It hangs.".into(), ..Default::default() }
}

#[test]
fn a_reset_waits_a_moment_and_the_other_way_follows_one_that_didnt_help() {
    let t0 = Instant::now();
    let s = Duration::from_secs;
    let mut u = hung(t0);
    assert_eq!(u.step(t0 + s(1), 0, true), Step::Wait);
    assert_eq!(u.step(t0 + s(3), 0, true), Step::Reset(Way::Port));
    u.done = Some(Done { at: t0 + s(5), way: Way::Port, reconnects: 0 });
    assert_eq!(u.step(t0 + s(8), 0, true), Step::Wait, "not opened since");
    assert!(u.text(Step::Wait).contains("18:44") && u.text(Step::Wait).contains("reset"));
    assert_eq!(u.step(t0 + s(9), 1, true), Step::Reset(Way::Device), "opened, and still hung");
    assert_eq!(u.step(t0 + s(60), 0, true), Step::Reset(Way::Device), "never opened again");
    u.busy = true;
    assert_eq!(u.step(t0 + s(60), 1, true), Step::Wait);
    assert!(u.text(Step::Wait).contains("resets"));
}

#[test]
fn three_resets_an_hour_then_it_is_left() {
    let t0 = Instant::now();
    let m = |n: u64| t0 + Duration::from_secs(60 * n);
    let mut u = hung(t0);
    u.auto = vec![m(1), m(20), m(40)];
    assert_eq!(u.step(m(50), 3, true), Step::Leave);
    let text = u.text(Step::Leave);
    assert!(text.starts_with("It hangs.") && text.contains("3 times"), "{text}");
    assert_eq!(u.step(m(62), 3, true), Step::Reset(Way::Port), "the first is an hour old");
    // One that failed isn't tried again by itself.
    u.failed = Some("vetoed".into());
    assert_eq!(u.step(m(62), 3, true), Step::Leave);
    assert!(u.text(Step::Leave).contains("vetoed"));
}

#[test]
fn without_rights_the_user_is_told_of_reset() {
    let t0 = Instant::now();
    let mut u = hung(t0);
    let step = u.step(t0 + Duration::from_secs(3), 0, false);
    assert_eq!(step, Step::Ask);
    assert!(u.text(step).contains("Reset"));
}

/// A hub that is hung while `hangs` is set.
struct Node {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    hangs: bool,
}

impl Device for Node {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(25.0)
    }
    fn start(&mut self) -> DeviceResult<()> {
        if self.hangs { Err(DeviceError::NotAnswering("It hangs.".into())) } else { Ok(()) }
    }
    fn write_frame(&mut self, _: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

fn node(id: &str, hangs: bool) -> Box<Node> {
    Box::new(Node {
        info: DeviceInfo {
            id: id.into(),
            name: "Lighting Node Pro".into(),
            vendor: "Corsair".into(),
            kind: DeviceKind::LedStrip,
            driver: crate::usb_power::DRIVER.into(),
            location: PATH.into(),
            serial: None,
            firmware: None,
            product: None,
        },
        zones: vec![ZoneInfo::new("Channel 1", 10, ZoneLayout::Linear)],
        hangs,
    })
}

type Asked = Arc<Mutex<Vec<(String, Way)>>>;

/// The service with one hub that hung.
fn app(name: &str, usb: &FakeUsb, elevated: bool, prompt: Result<Way, ResetError>) -> (TestApp, Asked) {
    let asked = Asked::default();
    let (fake, log) = (usb.clone(), asked.clone());
    let app = TestApp::made(name, move |state| {
        let elevate: Elevate = Box::new(move |i, w| {
            lock(&log).push((i.to_string(), w));
            prompt.clone()
        });
        state.usb_reset = UsbReset::with(Some(Box::new(fake)), elevated, elevate);
    });
    app.state.devices.adopt_hid(node(ID, true), PATH, (0x1b1c, 0x0c0b));
    until("hung", || status(&app).health == Health::NotAnswering && app.state.devices.begin_reset(ID).is_some());
    app.state.devices.reset_over(ID, false);
    (app, asked)
}

fn status(app: &TestApp) -> crate::devices::WorkerStatus {
    app.state.devices.snapshot().into_iter().find(|d| d.info.id == ID).unwrap().status
}

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A look at the devices as if the hang were `MOMENT` old.
fn look_later(app: &TestApp) {
    look(&app.state);
    for u in lock(&app.state.usb_reset.units).values_mut() {
        if let Some((since, _)) = &mut u.hung {
            *since -= MOMENT;
        }
    }
    look(&app.state);
}

#[tokio::test]
async fn with_rights_a_hung_hub_is_reset_by_itself_and_opened_again() {
    let usb = FakeUsb::default();
    let (app, asked) = app("usb-reset-auto", &usb, true, Err(ResetError::Declined));
    look(&app.state);
    assert!(usb.done().is_empty(), "a moment first");
    look_later(&app);
    until("reset", || lock(&app.state.usb_reset.units)[ID].done.is_some() && !lock(&app.state.usb_reset.units)[ID].busy);
    assert_eq!(usb.done(), [format!("cycle {HUB} 3")]);
    assert!(lock(&asked).is_empty(), "no prompt");
    let ids = std::collections::HashSet::from([(0x1b1c, 0x0c0b)]);
    assert!(app.state.devices.reconnect_due(Instant::now(), &ids, false), "opened at the next look");
    look(&app.state);
    assert_eq!(usb.done().len(), 1, "not again before it was opened");
    assert!(status(&app).error.unwrap().contains("was reset"));
    assert_eq!(app.state.usb_reset.count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_hub_that_works_again_says_so() {
    let usb = FakeUsb::default();
    let app = TestApp::made("usb-reset-works", |state| {
        state.usb_reset = UsbReset::with(Some(Box::new(usb.clone())), true, Box::new(|_, _| Err(ResetError::Declined)));
    });
    app.state.devices.adopt_hid(node(ID, false), PATH, (0x1b1c, 0x0c0b));
    until("running", || status(&app).state == WorkerState::Running);
    let mut u = hung(Instant::now());
    u.done = Some(Done { at: Instant::now(), way: Way::Port, reconnects: 0 });
    lock(&app.state.usb_reset.units).insert(ID.into(), u);
    look(&app.state);
    assert_eq!(status(&app).last_error.as_deref(), Some("stopped answering at 18:44, USB port reset, works again"));
    assert!(lock(&app.state.usb_reset.units)[ID].hung.is_none());
    // A running hub is never reset.
    assert_eq!(
        app.state.usb_reset.by_hand(&app.state, &node(ID, false).info),
        Err(ByHand::NotNow("it isn't hung now"))
    );
    assert!(usb.done().is_empty());
}

#[tokio::test]
async fn without_rights_only_the_user_resets_it_through_the_prompt() {
    let usb = FakeUsb::default();
    let (app, asked) = app("usb-reset-prompt", &usb, false, Ok(Way::Port));
    look_later(&app);
    assert!(lock(&asked).is_empty() && usb.done().is_empty(), "no prompt by itself");
    assert_eq!(app.device(ID).await["usb_reset"], json!({ "automatic": false, "running": false }));
    let uri = format!("/api/devices/{}/usb-reset", ID.replace(':', "%3A"));
    assert_eq!(app.lan_call("POST", &uri, None).await.0.as_u16(), 403);
    assert!(lock(&asked).is_empty());
    let (code, v) = app.call("POST", &uri, None, &[]).await;
    assert_eq!((code.as_u16(), v), (200, json!({ "reset": true })));
    assert_eq!(*lock(&asked), [(NODE.to_string(), Way::Port)]);
    assert!(usb.done().is_empty(), "the helper does it");
    assert!(lock(&app.state.usb_reset.units)[ID].auto.is_empty(), "not one of Candela's own three");
}

#[tokio::test]
async fn a_declined_prompt_and_other_devices() {
    let (app, asked) = app("usb-reset-declined", &FakeUsb::default(), false, Err(ResetError::Declined));
    look_later(&app);
    let uri = format!("/api/devices/{}/usb-reset", ID.replace(':', "%3A"));
    assert_eq!(app.call("POST", &uri, None, &[]).await.0.as_u16(), 403);
    look(&app.state);
    assert!(status(&app).error.unwrap().contains("Reset"), "still offered");
    assert_eq!(lock(&asked).len(), 1);
    // A Commander Pro: fans may hang on it.
    let cpro = "corsair_lighting_node:1b1c:0c10:C1";
    app.state.devices.adopt_hid(node(cpro, true), PATH, (0x1b1c, 0x0c10));
    assert_eq!(app.device(cpro).await["usb_reset"], Json::Null);
    assert_eq!(app.call("POST", &uri.replace("0c0b", "0c10").replace("N1", "C1"), None, &[]).await.0.as_u16(), 409);
    assert_eq!(app.call("POST", "/api/devices/none/usb-reset", None, &[]).await.0.as_u16(), 404);
    assert_eq!(lock(&asked).len(), 1);
}
