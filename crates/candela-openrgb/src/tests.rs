//! End-to-end tests against the fake OpenRGB server.

use crate::description::{ControllerDescription, Mode, controller_flag};
use crate::device::OpenRgbDevice;
use crate::fake_server::{FakeServer, State, hardware};
use crate::wire::{HEADER_LEN, packet_id};
use crate::{DEFAULT_MAX_FPS, SMBUS_MAX_FPS, open_devices};
use candela_core::{Device, DeviceError, DeviceKind, OutputMode, Rgb, ZoneLayout};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(2);

fn rig() -> Vec<ControllerDescription> {
    vec![
        hardware::gpu(),
        hardware::ram(0x19),
        hardware::keyboard(),
        hardware::argb_hub(),
        hardware::mousemat(),
    ]
}

fn start_server(protocol: u32, controllers: Vec<ControllerDescription>) -> FakeServer {
    FakeServer::start(State::new(protocol, controllers))
}

fn open(srv: &FakeServer) -> Vec<OpenRgbDevice> {
    open_devices(&srv.options(TIMEOUT)).expect("connect to the fake server")
}

fn take(devices: &mut Vec<OpenRgbDevice>, name: &str) -> OpenRgbDevice {
    let i = devices
        .iter()
        .position(|d| d.info().name == name)
        .unwrap_or_else(|| panic!("no device {name}"));
    devices.remove(i)
}

/// Polls the server state until `cond` holds (packets arrive asynchronously).
fn wait_until(srv: &FakeServer, what: &str, cond: impl Fn(&State) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cond(&srv.state()) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn frame(n: usize, seed: u8) -> Vec<Rgb> {
    (0..n)
        .map(|i| {
            let i = i as u8;
            Rgb::new(
                seed.wrapping_add(i),
                seed.wrapping_mul(3).wrapping_add(i),
                255 - i,
            )
        })
        .collect()
}

fn wire(c: Rgb) -> u32 {
    u32::from(c.r) | (u32::from(c.g) << 8) | (u32::from(c.b) << 16)
}

fn header(dev_id: u32, pkt_id: u32, size: u32) -> Vec<u8> {
    let mut h = b"ORGB".to_vec();
    h.extend_from_slice(&dev_id.to_le_bytes());
    h.extend_from_slice(&pkt_id.to_le_bytes());
    h.extend_from_slice(&size.to_le_bytes());
    h
}

/// Packets with `pkt_id` addressed to `dev_id`.
fn sent_to(srv: &FakeServer, pkt_id: u32, dev_id: u32) -> Vec<Vec<u8>> {
    srv.state()
        .packets(pkt_id)
        .into_iter()
        .filter(|p| p.header.dev_id == dev_id)
        .map(|p| p.raw)
        .collect()
}

/// The address a client uses for the fake controller `name`.
fn address(srv: &FakeServer, protocol: u32, name: &str) -> u32 {
    let st = srv.state();
    if protocol >= 6 {
        st.controller(name).id
    } else {
        st.controllers
            .iter()
            .position(|c| c.desc.name == name)
            .unwrap() as u32
    }
}

#[test]
fn enumerates_and_maps_controllers_in_several_protocol_versions() {
    let mut ids_by_version = Vec::new();
    for protocol in [6, 5, 4, 3, 1] {
        let srv = start_server(protocol, rig());
        let port = srv.port();
        let devices = open(&srv);
        assert_eq!(devices.len(), 5, "protocol {protocol}");
        assert!(devices.iter().all(|d| d.protocol() == protocol));
        let names: Vec<_> = devices.iter().map(|d| d.info().name.clone()).collect();
        assert_eq!(
            names,
            [
                "ASUS ROG Astral RTX 5090",
                "Corsair Dominator Titanium",
                "Razer Huntsman",
                "ARGB Hub",
                "Glow Mat"
            ]
        );
        let kinds: Vec<_> = devices.iter().map(|d| d.info().kind).collect();
        assert_eq!(
            kinds,
            [
                DeviceKind::Gpu,
                DeviceKind::Memory,
                DeviceKind::Keyboard,
                DeviceKind::LedStrip,
                DeviceKind::Mousepad
            ]
        );

        let gpu = &devices[0];
        let info = gpu.info();
        assert_eq!(info.driver, "openrgb");
        assert_eq!(info.vendor, "ASUS");
        assert_eq!(
            info.location,
            "I2C: NVIDIA i2c adapter 1 at 1:00.0, address 0x67"
        );
        assert_eq!(info.serial, None);
        assert_eq!(info.firmware.as_deref(), Some("AUMA0-E6K5-0106"));
        assert_eq!(
            info.id,
            format!("openrgb:127.0.0.1:{port}:I2C:_NVIDIA_i2c_adapter_1_at_1:00.0_address_0x67")
        );
        assert_eq!(gpu.zones().len(), 1);
        assert_eq!(gpu.zones()[0].layout, ZoneLayout::Linear);
        assert_eq!(gpu.zones()[0].led_names[0], "GPU LED 1");
        assert_eq!(
            gpu.capabilities().output,
            OutputMode::Live {
                max_fps: SMBUS_MAX_FPS
            }
        );
        assert_eq!(gpu.resend(), candela_core::Resend::SLOW, "the SMBus is slow and shared");

        let kb = &devices[2];
        assert_eq!(kb.info().serial.as_deref(), Some("PM2238H12345678"));
        assert_eq!(
            kb.info().id,
            format!("openrgb:127.0.0.1:{port}:serial-PM2238H12345678")
        );
        assert_eq!(
            kb.zones()[0].layout,
            ZoneLayout::Matrix {
                width: 3,
                height: 2,
                map: vec![Some(0), Some(1), Some(2), Some(3), None, Some(4)],
            }
        );
        assert_eq!(
            kb.zones()[0].led_names,
            ["Key: Esc", "Key: F1", "Key: F2", "Key: A", "Key: S"]
        );
        assert_eq!(kb.zones()[1].layout, ZoneLayout::Single);
        assert_eq!(kb.total_leds(), 6);
        assert_eq!(
            kb.capabilities().output,
            OutputMode::Live {
                max_fps: DEFAULT_MAX_FPS
            }
        );
        assert_eq!(kb.resend(), candela_core::Resend::DEFAULT);

        let hub = &devices[3];
        assert_eq!(hub.zones()[0].resizable, Some([0, 120]));
        assert_eq!(hub.zones()[0].led_count, 3);
        // Effects-only channel: one colour, not resizable from Candela.
        assert_eq!(hub.zones()[1].led_count, 1);
        assert_eq!(hub.zones()[1].resizable, None);

        let mat = &devices[4];
        assert_eq!(mat.capabilities().output, OutputMode::EffectsOnly);
        assert!(!mat.capabilities().notes.is_empty());

        // Each server has its own port: compare the ids without it.
        let port_part = format!(":{port}:");
        ids_by_version.push(
            devices
                .iter()
                .map(|d| d.info().id.replacen(&port_part, ":PORT:", 1))
                .collect::<Vec<_>>(),
        );
    }
    assert!(
        ids_by_version.windows(2).all(|w| w[0] == w[1]),
        "ids must not depend on the protocol version: {ids_by_version:?}"
    );
}

#[test]
fn update_leds_packet_bytes_are_exact() {
    for protocol in [6, 4, 0] {
        let mut state = State::new(protocol, rig());
        state.answers_version = protocol > 0;
        let srv = FakeServer::start(state);
        let mut devices = open_devices(&srv.options(Duration::from_millis(300))).unwrap();
        let mut kb = take(&mut devices, "Razer Huntsman");
        let dev_id = address(&srv, protocol, "Razer Huntsman");
        kb.start().unwrap();
        let colors = frame(6, 40);
        kb.write_frame(&colors).unwrap();
        wait_until(&srv, "the LED update", |st| {
            !st.packets(packet_id::RGBCONTROLLER_UPDATE_LEDS).is_empty()
        });

        let mut expected = header(dev_id, 1050, 30);
        expected.extend_from_slice(&30u32.to_le_bytes()); // payload size again
        expected.extend_from_slice(&6u16.to_le_bytes()); // colour count
        for c in &colors {
            expected.extend_from_slice(&[c.r, c.g, c.b, 0]);
        }
        let sent = sent_to(&srv, packet_id::RGBCONTROLLER_UPDATE_LEDS, dev_id);
        assert_eq!(sent, [expected], "protocol {protocol}");
        let shown: Vec<u32> = srv.state().controller("Razer Huntsman").desc.colors.clone();
        assert_eq!(shown, colors.iter().map(|&c| wire(c)).collect::<Vec<_>>());

        // A frame of the wrong size is refused without touching the socket.
        assert!(matches!(
            kb.write_frame(&colors[..5]),
            Err(DeviceError::Protocol(_))
        ));
        kb.stop().unwrap();
    }
}

#[test]
fn resize_changes_the_zone_and_refreshes_the_description() {
    for protocol in [6, 4] {
        let srv = start_server(protocol, rig());
        let mut devices = open(&srv);
        let mut hub = take(&mut devices, "ARGB Hub");
        let dev_id = address(&srv, protocol, "ARGB Hub");

        hub.set_zone_size(0, 10).unwrap();
        let mut expected = header(dev_id, 1000, 8);
        expected.extend_from_slice(&0i32.to_le_bytes());
        expected.extend_from_slice(&10i32.to_le_bytes());
        assert_eq!(
            sent_to(&srv, packet_id::RGBCONTROLLER_RESIZE_ZONE, dev_id),
            [expected]
        );
        assert_eq!(hub.zones()[0].led_count, 10);
        assert_eq!(hub.total_leds(), 11);
        assert_eq!(hub.zones()[0].led_names.len(), 10);

        // The new size is used for frames.
        hub.start().unwrap();
        let colors = frame(11, 7);
        hub.write_frame(&colors).unwrap();
        wait_until(&srv, "the resized update", |st| {
            st.controller("ARGB Hub").desc.colors.first() == Some(&wire(colors[0]))
        });
        assert_eq!(srv.state().controller("ARGB Hub").desc.colors.len(), 11);

        // No-ops and invalid requests send nothing.
        hub.set_zone_size(0, 10).unwrap();
        assert!(matches!(
            hub.set_zone_size(0, 121),
            Err(DeviceError::Unsupported(_))
        ));
        assert!(matches!(
            hub.set_zone_size(1, 20),
            Err(DeviceError::Unsupported(_))
        ));
        assert!(matches!(
            hub.set_zone_size(7, 1),
            Err(DeviceError::Unsupported(_))
        ));
        assert_eq!(
            sent_to(&srv, packet_id::RGBCONTROLLER_RESIZE_ZONE, dev_id).len(),
            1
        );

        let mut gpu = take(&mut devices, "ASUS ROG Astral RTX 5090");
        assert!(matches!(
            gpu.set_zone_size(0, 3),
            Err(DeviceError::Unsupported(_))
        ));
        hub.stop().unwrap();
    }
}

#[test]
fn a_resize_openrgb_ignores_is_reported() {
    let mut hub = hardware::argb_hub();
    // OpenRGB only resizes zones it marks as configurable; Candela can only go by
    // the LED range (all protocols before 5 offer).
    hub.zones[0].flags = 0;
    let srv = start_server(6, vec![hub]);
    let mut devices = open(&srv);
    let d = &mut devices[0];
    assert_eq!(d.zones()[0].resizable, Some([0, 120]));
    assert!(matches!(
        d.set_zone_size(0, 5),
        Err(DeviceError::Unsupported(_))
    ));
    assert_eq!(d.zones()[0].led_count, 3);
}

fn mode_bytes(mode: &Mode, protocol: u32) -> Vec<u8> {
    let mut v = Vec::new();
    mode.write(protocol, &mut v);
    v
}

/// Update-mode packets to `dev_id` that select mode `index`.
fn mode_updates_in(st: &State, dev_id: u32, index: i32) -> Vec<Vec<u8>> {
    st.packets(packet_id::RGBCONTROLLER_UPDATE_MODE)
        .into_iter()
        .filter(|p| p.header.dev_id == dev_id && p.payload()[4..8] == index.to_le_bytes())
        .map(|p| p.raw)
        .collect()
}

fn mode_updates(srv: &FakeServer, dev_id: u32, index: i32) -> Vec<Vec<u8>> {
    mode_updates_in(&srv.state(), dev_id, index)
}

/// The exact update-mode packet selecting `mode` as mode `index`.
fn update_mode_packet(dev_id: u32, index: i32, mode: &Mode, protocol: u32) -> Vec<u8> {
    let body = mode_bytes(mode, protocol);
    let size = 8 + body.len() as u32;
    let mut p = header(dev_id, 1101, size);
    p.extend_from_slice(&size.to_le_bytes());
    p.extend_from_slice(&index.to_le_bytes());
    p.extend_from_slice(&body);
    p
}

#[test]
fn start_switches_to_direct_and_stop_restores_the_original_mode() {
    for protocol in [6, 3] {
        let srv = start_server(protocol, rig());
        let gpu_name = "ASUS ROG Astral RTX 5090";
        let original_gpu = srv.state().controller(gpu_name).desc.clone();
        let original_hub = srv.state().controller("ARGB Hub").desc.clone();
        let mut devices = open(&srv);
        let mut gpu = take(&mut devices, gpu_name);
        let mut hub = take(&mut devices, "ARGB Hub");
        let gpu_id = address(&srv, protocol, gpu_name);
        let hub_id = address(&srv, protocol, "ARGB Hub");
        // Before protocol 6 the direct mode is also selected explicitly.
        let explicit = usize::from(protocol < 6);

        for round in 0..2 {
            // start: the custom-mode request, a bare header.
            gpu.start().unwrap();
            assert_eq!(
                sent_to(&srv, packet_id::RGBCONTROLLER_SET_CUSTOM_MODE, gpu_id),
                vec![header(gpu_id, 1100, 0); round + 1]
            );
            // That one is not waited for: frames queue up behind it on the server.
            wait_until(&srv, "the explicit mode selection", |st| {
                mode_updates_in(st, gpu_id, 0).len() == explicit * (round + 1)
            });
            let direct = mode_updates(&srv, gpu_id, 0);
            if let Some(last) = direct.last() {
                let mut mode = original_gpu.modes[0].clone();
                if protocol >= 6 {
                    mode.value = 0;
                }
                assert_eq!(*last, update_mode_packet(gpu_id, 0, &mode, protocol));
            }
            assert_eq!(srv.state().controller(gpu_name).desc.active_mode, 0);
            gpu.write_frame(&frame(6, 1)).unwrap();

            // stop: update-mode back to Rainbow (index 3), no colours (Rainbow has none).
            gpu.stop().unwrap();
            let restores = mode_updates(&srv, gpu_id, 3);
            assert_eq!(restores.len(), round + 1);
            assert_eq!(
                restores[round],
                update_mode_packet(gpu_id, 3, &original_gpu.modes[3], protocol),
                "protocol {protocol}"
            );
            assert_eq!(srv.state().controller(gpu_name).desc.active_mode, 3);
            // Stopping twice does nothing more.
            gpu.stop().unwrap();
            assert_eq!(mode_updates(&srv, gpu_id, 3).len(), round + 1);
        }
        let gpu_leds = sent_to(&srv, packet_id::RGBCONTROLLER_UPDATE_LEDS, gpu_id);
        assert_eq!(
            gpu_leds.len(),
            2,
            "our two frames, no colour restore for Rainbow"
        );

        // The hub showed a per-LED Static: its colours come back too.
        hub.start().unwrap();
        hub.write_frame(&frame(4, 200)).unwrap();
        hub.stop().unwrap();
        {
            let st = srv.state();
            let now = &st.controller("ARGB Hub").desc;
            assert_eq!(now.active_mode, 1);
            assert_eq!(now.colors, original_hub.colors);
        }
        assert_eq!(mode_updates(&srv, hub_id, 1).len(), 1);
        assert_eq!(mode_updates(&srv, hub_id, 0).len(), explicit);

        // Nothing is ever saved to a device.
        assert!(
            srv.state()
                .packets(packet_id::RGBCONTROLLER_SAVE_MODE)
                .is_empty()
        );
    }
}

#[test]
fn the_direct_mode_is_selected_explicitly_when_the_custom_mode_request_misses() {
    let srv = start_server(6, vec![hardware::gpu()]);
    let mut devices = open(&srv);
    let mut gpu = devices.remove(0);
    let id = gpu.dev_id();
    // The server's own search no longer finds "Direct" and settles on "Static".
    srv.state().controllers[0].desc.modes[0].name = "Direct (renamed)".into();
    gpu.start().unwrap();
    wait_until(&srv, "Direct selected explicitly", |st| {
        mode_updates_in(st, id, 0).len() == 1
    });
    assert_eq!(srv.state().controllers[0].desc.active_mode, 0);
    gpu.stop().unwrap();
    assert_eq!(srv.state().controllers[0].desc.active_mode, 3);
}

#[test]
fn a_controller_opened_again_still_gets_the_users_mode_back() {
    let srv = start_server(6, rig());
    let gpu_name = "ASUS ROG Astral RTX 5090";
    let active = || srv.state().controller(gpu_name).desc.active_mode;
    let set_active = |mode: i32| srv.state().controller_mut(gpu_name).desc.active_mode = mode;
    let gpu = || take(&mut open(&srv), gpu_name);
    // Candela drives it (it showed Rainbow, mode 3), then the connection breaks
    // (a timeout, OpenRGB restarted): nothing could be put back.
    let broken = |mut dev: OpenRgbDevice| {
        dev.start().unwrap();
        dev.write_frame(&frame(6, 1)).unwrap();
        srv.drop_connections();
        assert!(matches!(write_until_error(&mut dev, 6), DeviceError::Disconnected));
        dev.stop().unwrap();
    };
    broken(gpu());
    assert_eq!(active(), 0, "still in Direct");
    // Opened again it shows Direct, yet stopping puts Rainbow back.
    let mut dev = gpu();
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(active(), 3);
    // The same after OpenRGB came back with another mode of its own (Static).
    broken(gpu());
    set_active(2);
    let mut dev = gpu();
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(active(), 3);
    // Once put back it is forgotten: a mode picked in OpenRGB since is the one to
    // restore, also when Candela opened the device in between without driving it.
    set_active(1);
    drop(gpu());
    set_active(2);
    let mut dev = gpu();
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(active(), 2);
}

#[test]
fn effects_only_devices_are_left_alone() {
    let srv = start_server(6, rig());
    let mut devices = open(&srv);
    let mut mat = take(&mut devices, "Glow Mat");
    let before = srv.state().log.len();
    mat.start().unwrap();
    assert!(matches!(
        mat.write_frame(&frame(2, 0)),
        Err(DeviceError::Unsupported(_))
    ));
    mat.stop().unwrap();
    assert_eq!(
        srv.state().log.len(),
        before,
        "no traffic for an effects-only device"
    );
}

#[test]
fn version_negotiation_uses_the_lower_version_and_sends_names() {
    for (server, expected) in [(4, 4), (6, 6), (9, 6)] {
        let srv = start_server(server, vec![hardware::gpu(), hardware::keyboard()]);
        let devices = open(&srv);
        assert!(devices.iter().all(|d| d.protocol() == expected));
        let st = srv.state();
        let requests = st.packets(packet_id::REQUEST_PROTOCOL_VERSION);
        assert_eq!(requests.len(), 3, "discovery plus one per device");
        assert!(requests.iter().all(|p| p.payload() == 6u32.to_le_bytes()));
        let names: Vec<String> = st
            .packets(packet_id::SET_CLIENT_NAME)
            .iter()
            .map(|p| String::from_utf8_lossy(p.payload()).into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "Candela test\0",
                "Candela test: ASUS ROG Astral RTX 5090\0",
                "Candela test: Razer Huntsman\0"
            ]
        );
        // Data requests carry the negotiated version.
        let data = st.packets(packet_id::REQUEST_CONTROLLER_DATA);
        assert!(data.iter().all(|p| p.payload() == expected.to_le_bytes()));
    }
}

#[test]
fn old_server_that_ignores_the_version_request_gets_protocol_0() {
    let mut state = State::new(0, vec![hardware::gpu(), hardware::keyboard()]);
    state.answers_version = false;
    let srv = FakeServer::start(state);
    let timeout = Duration::from_millis(300);
    let t0 = Instant::now();
    let mut devices = open_devices(&srv.options(timeout)).unwrap();
    let elapsed = t0.elapsed();
    assert!(
        elapsed >= timeout,
        "waited for the version reply: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "asked only once: {elapsed:?}"
    );
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().all(|d| d.protocol() == 0));
    assert_eq!(devices[0].info().vendor, "", "protocol 0 has no vendor");
    assert_eq!(devices[1].info().name, "Razer Huntsman");
    {
        let st = srv.state();
        assert_eq!(st.packets(packet_id::REQUEST_PROTOCOL_VERSION).len(), 1);
        assert!(
            st.packets(packet_id::REQUEST_CONTROLLER_DATA)
                .iter()
                .all(|p| p.payload().is_empty()),
            "protocol 0 data requests carry no version"
        );
    }
    // Everything still works at protocol 0.
    let kb = &mut devices[1];
    kb.start().unwrap();
    kb.write_frame(&frame(6, 9)).unwrap();
    kb.stop().unwrap();
    assert_eq!(srv.state().controller("Razer Huntsman").desc.active_mode, 1);
}

#[test]
fn a_server_that_never_answers_times_out() {
    let mut state = State::new(6, rig());
    state.silent = true;
    let srv = FakeServer::start(state);
    let t0 = Instant::now();
    let err = match open_devices(&srv.options(Duration::from_millis(200))) {
        Ok(_) => panic!("a silent server must not succeed"),
        Err(e) => e,
    };
    assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    assert!(err.to_string().contains("did not answer"), "{err}");
    // Through the public API too.
    assert!(crate::connect(&srv.options(Duration::from_millis(100))).is_err());
}

#[test]
fn requests_to_a_server_that_stops_answering_time_out() {
    let srv = start_server(6, rig());
    let mut devices = open_devices(&srv.options(Duration::from_millis(250))).unwrap();
    let mut hub = take(&mut devices, "ARGB Hub");
    srv.state().silent = true;
    let t0 = Instant::now();
    assert!(matches!(hub.set_zone_size(0, 9), Err(DeviceError::Timeout)));
    assert!(matches!(hub.start(), Err(DeviceError::Timeout)));
    assert!(t0.elapsed() < Duration::from_secs(2));
}

/// Writes frames until one fails, as the worker would; returns that error.
fn write_until_error(dev: &mut OpenRgbDevice, n: usize) -> DeviceError {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Err(e) = dev.write_frame(&frame(n, 3)) {
            return e;
        }
        assert!(Instant::now() < deadline, "writes kept succeeding");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_server_that_goes_away_gives_disconnected() {
    for protocol in [6, 4] {
        let srv = start_server(protocol, rig());
        let mut devices = open(&srv);
        let mut kb = take(&mut devices, "Razer Huntsman");
        kb.start().unwrap();
        kb.write_frame(&frame(6, 1)).unwrap();
        srv.drop_connections();
        assert!(matches!(
            write_until_error(&mut kb, 6),
            DeviceError::Disconnected
        ));
        // Later calls fail fast, and stopping doesn't hang.
        let t0 = Instant::now();
        assert!(matches!(
            kb.write_frame(&frame(6, 1)),
            Err(DeviceError::Disconnected)
        ));
        kb.stop().unwrap();
        assert!(t0.elapsed() < Duration::from_millis(100));
    }
}

#[test]
fn a_server_that_disconnects_mid_stream_gives_disconnected() {
    let mut state = State::new(6, rig());
    state.close_after_updates = Some(3);
    let srv = FakeServer::start(state);
    let mut devices = open(&srv);
    let mut gpu = take(&mut devices, "ASUS ROG Astral RTX 5090");
    gpu.start().unwrap();
    assert!(matches!(
        write_until_error(&mut gpu, 6),
        DeviceError::Disconnected
    ));
    assert_eq!(
        srv.state()
            .packets(packet_id::RGBCONTROLLER_UPDATE_LEDS)
            .len(),
        3
    );
}

#[test]
fn unsolicited_packets_are_skipped() {
    for protocol in [6, 4] {
        let mut state = State::new(protocol, rig());
        state.chatter = true;
        let srv = FakeServer::start(state);
        let mut devices = open(&srv);
        assert_eq!(devices.len(), 5);
        let mut hub = take(&mut devices, "ARGB Hub");
        hub.set_zone_size(0, 5).unwrap();
        hub.start().unwrap();
        hub.write_frame(&frame(6, 1)).unwrap();
        hub.write_frame(&frame(6, 2)).unwrap();
        hub.stop().unwrap();
        assert_eq!(srv.state().controller("ARGB Hub").desc.active_mode, 1);
    }
}

#[test]
fn server_name_is_read_on_protocol_6() {
    let srv = start_server(6, vec![hardware::gpu()]);
    let mut conn = crate::connection::Connection::open("127.0.0.1", srv.port(), TIMEOUT).unwrap();
    conn.handshake("probe", 6, crate::connection::ServerVersion::Unknown)
        .unwrap();
    conn.controller_ids().unwrap();
    assert_eq!(conn.server_name(), Some("Fake OpenRGB"));
}

#[test]
fn index_shifts_after_a_device_list_change_are_followed() {
    let srv = start_server(
        4,
        vec![hardware::gpu(), hardware::keyboard(), hardware::argb_hub()],
    );
    let mut devices = open(&srv);
    let mut hub = take(&mut devices, "ARGB Hub");
    hub.start().unwrap();
    assert_eq!(hub.dev_id(), 2);

    // The GPU goes away: the hub moves from index 2 to 1.
    srv.state().controllers.remove(0);
    srv.device_list_updated();
    let colors = frame(4, 77);
    // The notice may need a moment to arrive; the next frames find the hub again.
    let deadline = Instant::now() + Duration::from_secs(30);
    while hub.dev_id() != 1 {
        hub.write_frame(&colors).unwrap();
        assert!(Instant::now() < deadline, "the hub was not found again");
        std::thread::sleep(Duration::from_millis(5));
    }
    hub.write_frame(&colors).unwrap();
    wait_until(&srv, "the update at the new index", |st| {
        st.controller("ARGB Hub").desc.colors == colors.iter().map(|&c| wire(c)).collect::<Vec<_>>()
    });
    let kb_colors = srv.state().controller("Razer Huntsman").desc.colors.clone();
    assert_eq!(
        kb_colors,
        hardware::keyboard().colors,
        "the keyboard was not touched"
    );

    // Now the hub itself goes away.
    srv.state()
        .controllers
        .retain(|c| c.desc.name != "ARGB Hub");
    srv.device_list_updated();
    assert!(matches!(
        write_until_error(&mut hub, 4),
        DeviceError::Disconnected
    ));
}

#[test]
fn a_controller_recreated_under_a_new_id_is_found_and_taken_back() {
    let srv = start_server(6, vec![hardware::gpu(), hardware::argb_hub()]);
    let mut devices = open(&srv);
    let mut hub = take(&mut devices, "ARGB Hub");
    hub.start().unwrap();
    let old_id = hub.dev_id();

    // An OpenRGB rescan: same hardware under a new id, back in its default mode.
    {
        let mut st = srv.state();
        let c = st.controller_mut("ARGB Hub");
        c.id = 999;
        c.desc.active_mode = 1;
    }
    srv.device_list_updated();
    let colors = frame(4, 120);
    let deadline = Instant::now() + Duration::from_secs(30);
    while hub.dev_id() != 999 {
        hub.write_frame(&colors).unwrap();
        assert!(Instant::now() < deadline, "the hub was not found again");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_ne!(old_id, 999);
    hub.write_frame(&colors).unwrap();
    let expected: Vec<u32> = colors.iter().map(|&c| wire(c)).collect();
    wait_until(&srv, "the update under the new id", |st| {
        st.controller("ARGB Hub").desc.colors == expected
    });
    assert_eq!(
        srv.state().controller("ARGB Hub").desc.active_mode,
        0,
        "Direct mode was requested again"
    );
}

#[test]
fn a_rejected_update_makes_the_device_check_its_controller() {
    // OpenRGB shrank a zone without telling clients (a resize in its own window
    // only notifies clients that subscribe to every update). The next update has
    // too many colours, is rejected, and the device notices the new layout.
    let srv = start_server(6, vec![hardware::argb_hub()]);
    let mut devices = open(&srv);
    let mut hub = devices.remove(0);
    hub.start().unwrap();
    {
        let mut st = srv.state();
        let c = st.controller_mut("ARGB Hub");
        c.desc.zones[0].leds_count = 1;
        c.desc.colors.truncate(2);
    }
    let err = write_until_error(&mut hub, 4);
    assert!(
        matches!(&err, DeviceError::Protocol(m) if m.contains("layout changed")),
        "{err}"
    );
}

#[test]
fn a_layout_change_behind_our_back_is_reported() {
    let srv = start_server(6, vec![hardware::argb_hub()]);
    let mut devices = open(&srv);
    let mut hub = devices.remove(0);
    hub.start().unwrap();
    {
        let mut st = srv.state();
        let c = st.controller_mut("ARGB Hub");
        c.desc.zones[0].leds_count = 8;
        c.desc.colors.resize(9, 0);
    }
    srv.device_list_updated();
    let err = write_until_error(&mut hub, 4);
    assert!(
        matches!(&err, DeviceError::Protocol(m) if m.contains("layout changed")),
        "{err}"
    );
    // It stays failed. Stopping still hands the device back to its original mode,
    // but leaves the colours alone: they no longer fit the LEDs.
    assert!(matches!(
        hub.write_frame(&frame(4, 0)),
        Err(DeviceError::Protocol(_))
    ));
    hub.stop().unwrap();
    let st = srv.state();
    assert_eq!(st.packets(packet_id::RGBCONTROLLER_UPDATE_MODE).len(), 1);
    assert_eq!(st.controller("ARGB Hub").desc.active_mode, 1);
    let original: Vec<u8> = hardware::argb_hub()
        .colors
        .iter()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    assert!(
        st.packets(packet_id::RGBCONTROLLER_UPDATE_LEDS)
            .iter()
            .all(|p| !p.payload().ends_with(&original)),
        "the old colours were not sent back"
    );
}

#[test]
fn unreadable_protocol_6_data_falls_back_to_protocol_5() {
    let mut state = State::new(6, rig());
    state.v6_extra_bytes = true;
    let srv = FakeServer::start(state);
    let mut devices = open(&srv);
    assert_eq!(devices.len(), 5);
    assert!(devices.iter().all(|d| d.protocol() == 5));
    let mut kb = take(&mut devices, "Razer Huntsman");
    kb.start().unwrap();
    kb.write_frame(&frame(6, 5)).unwrap();
    kb.stop().unwrap();
}

#[test]
fn hidden_controllers_are_skipped() {
    let mut gpu = hardware::gpu();
    gpu.flags |= controller_flag::HIDDEN;
    let srv = start_server(5, vec![gpu, hardware::keyboard()]);
    let devices = open(&srv);
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].info().name, "Razer Huntsman");
}

#[test]
fn renamed_controllers_use_their_display_name() {
    let mut kb = hardware::keyboard();
    kb.flags |= controller_flag::RENAMED;
    kb.display_name = "Desk keyboard".into();
    let srv = start_server(6, vec![kb]);
    let devices = open(&srv);
    assert_eq!(devices[0].info().name, "Desk keyboard");
    // The id doesn't follow the name.
    assert!(devices[0].info().id.ends_with("serial-PM2238H12345678"));
}

#[test]
fn an_empty_server_gives_no_devices_and_a_closed_port_an_error() {
    let srv = start_server(6, Vec::new());
    assert!(crate::connect(&srv.options(TIMEOUT)).unwrap().is_empty());
    let port = srv.port();
    drop(srv);
    let opts = crate::OpenRgbOptions {
        port,
        timeout: Duration::from_millis(200),
        ..Default::default()
    };
    assert!(crate::connect(&opts).is_err());
}

#[test]
fn identical_twins_keep_distinct_ids_and_addresses() {
    let srv = start_server(4, vec![hardware::ram(0x19), hardware::ram(0x19)]);
    let mut devices = open(&srv);
    assert_eq!(devices.len(), 2);
    assert_ne!(devices[0].info().id, devices[1].info().id);
    assert_eq!(devices[0].dev_id(), 0);
    assert_eq!(devices[1].dev_id(), 1);
    devices[1].start().unwrap();
    devices[1].write_frame(&frame(4, 9)).unwrap();
    wait_until(&srv, "the second stick's update", |st| {
        st.controllers[1].desc.colors[0] == wire(frame(4, 9)[0])
    });
    assert_eq!(
        srv.state().controllers[0].desc.colors,
        hardware::ram(0x19).colors
    );
}

#[test]
fn every_device_has_its_own_connection() {
    let srv = start_server(6, rig());
    let mut devices = open(&srv);
    for d in &mut devices {
        d.start().unwrap();
        let n = d.total_leds();
        if d.capabilities().output != OutputMode::EffectsOnly {
            d.write_frame(&frame(n, 1)).unwrap();
        }
    }
    for d in &mut devices {
        d.stop().unwrap(); // stop's round trip also flushes the frames above
    }
    let st = srv.state();
    let mut conn_of = std::collections::HashMap::new();
    for p in st.log.iter().filter(|p| p.header.pkt_id >= 1000) {
        let conn = *conn_of.entry(p.header.dev_id).or_insert(p.conn);
        assert_eq!(
            conn, p.conn,
            "controller {} used two connections",
            p.header.dev_id
        );
    }
    assert_eq!(conn_of.len(), 4, "four live devices");
    let mut conns: Vec<usize> = conn_of.values().copied().collect();
    conns.sort_unstable();
    conns.dedup();
    assert_eq!(conns.len(), 4, "no two devices share a connection");
    assert!(
        !conns.contains(&0),
        "the discovery connection is not used for output"
    );
}

#[test]
fn protocol_6_acknowledgements_are_matched_to_their_requests() {
    use crate::connection::{ConnError, Connection, ServerVersion};
    let srv = start_server(6, vec![hardware::gpu(), hardware::keyboard()]);
    let mut conn = Connection::open("127.0.0.1", srv.port(), TIMEOUT).unwrap();
    conn.handshake("probe", 6, ServerVersion::Unknown).unwrap();
    let ids = conn.controller_ids().unwrap();
    assert_eq!(ids, [100, 107]);
    // Back-to-back requests: each reply's acknowledgement arrives while the next
    // request waits, and must not be taken for "no such controller".
    for _ in 0..5 {
        assert_eq!(conn.controller_data(107).unwrap().name, "Razer Huntsman");
        assert_eq!(
            conn.controller_data(100).unwrap().name,
            "ASUS ROG Astral RTX 5090"
        );
    }
    assert!(matches!(
        conn.controller_data(4242),
        Err(ConnError::NoSuchController(4242))
    ));
    assert_eq!(conn.controller_data(107).unwrap().name, "Razer Huntsman");
    // A rejected resize is reported with its status.
    assert!(matches!(
        conn.resize_zone(4242, 0, 1),
        Err(ConnError::Rejected(n)) if n.status == 4
    ));
    conn.resize_zone(107, 0, 5).unwrap();
}

#[test]
fn an_unknown_index_before_protocol_6_times_out() {
    use crate::connection::{ConnError, Connection, ServerVersion};
    let srv = start_server(4, vec![hardware::gpu()]);
    let mut conn = Connection::open("127.0.0.1", srv.port(), Duration::from_millis(150)).unwrap();
    conn.handshake("probe", 6, ServerVersion::Unknown).unwrap();
    assert!(matches!(
        conn.controller_data(3),
        Err(ConnError::Timeout(_))
    ));
    // The connection is still usable afterwards.
    assert_eq!(
        conn.controller_data(0).unwrap().name,
        "ASUS ROG Astral RTX 5090"
    );
}

#[test]
fn replies_arriving_in_pieces_are_reassembled() {
    for protocol in [6, 3] {
        let mut state = State::new(protocol, vec![hardware::keyboard(), hardware::argb_hub()]);
        state.trickle = true;
        state.chatter = true;
        let srv = FakeServer::start(state);
        let mut devices = open(&srv);
        assert_eq!(devices.len(), 2);
        let mut hub = take(&mut devices, "ARGB Hub");
        hub.set_zone_size(0, 12).unwrap();
        hub.start().unwrap();
        hub.write_frame(&frame(13, 4)).unwrap();
        hub.stop().unwrap();
        assert_eq!(srv.state().controller("ARGB Hub").desc.active_mode, 1);
    }
}

/// A one-connection server for misbehaviour the fake server doesn't do: it reads
/// the version request, waits `delay`, then sends `reply`, and keeps the socket
/// open until the client goes away.
fn raw_server(delay: Duration, reply: Vec<u8>) -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let Ok((mut s, _)) = listener.accept() else {
            return;
        };
        let mut request = [0u8; HEADER_LEN + 4];
        if s.read_exact(&mut request).is_err() {
            return;
        }
        std::thread::sleep(delay);
        let _ = s.write_all(&reply);
        // Drain until the client closes.
        let mut sink = [0u8; 256];
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        while matches!(s.read(&mut sink), Ok(n) if n > 0) {}
    });
    (port, thread)
}

fn raw_options(port: u16, timeout: Duration) -> crate::OpenRgbOptions {
    crate::OpenRgbOptions {
        port,
        timeout,
        ..Default::default()
    }
}

#[test]
fn a_server_out_of_sync_is_a_protocol_error() {
    let mut reply = b"XRGB".to_vec();
    reply.extend_from_slice(&[0; 12]);
    let (port, thread) = raw_server(Duration::ZERO, reply);
    let err = match open_devices(&raw_options(port, Duration::from_millis(500))) {
        Ok(_) => panic!("garbage must not be accepted"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("ORGB"), "{err}");
    thread.join().unwrap();
}

#[test]
fn an_oversized_packet_is_refused_without_allocating_it() {
    let mut reply = header(0, packet_id::REQUEST_PROTOCOL_VERSION, u32::MAX);
    reply.extend_from_slice(&[0; 4]);
    let (port, thread) = raw_server(Duration::ZERO, reply);
    let err = match open_devices(&raw_options(port, Duration::from_millis(500))) {
        Ok(_) => panic!("an oversized packet must not be accepted"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("limit"), "{err}");
    thread.join().unwrap();
}

#[test]
fn a_version_reply_after_the_fallback_is_an_error_not_a_misread() {
    // The server answers protocol 6 only after the client gave up waiting and
    // settled on protocol 0: the two now disagree about every layout.
    let mut reply = header(0, packet_id::REQUEST_PROTOCOL_VERSION, 4);
    reply.extend_from_slice(&6u32.to_le_bytes());
    // With a 300 ms timeout the client stops waiting for the version at 300 ms
    // and waits for the controller count until 600 ms; the reply comes at 450 ms.
    let (port, thread) = raw_server(Duration::from_millis(450), reply);
    let err = match open_devices(&raw_options(port, Duration::from_millis(300))) {
        Ok(_) => panic!("a late version reply must not be ignored"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("after"), "{err}");
    thread.join().unwrap();
}

#[test]
fn parts_on_a_resizable_zone_resize_it_as_before_and_only_name_the_zones() {
    use candela_core::with_parts::{Ports, WithParts};
    let srv = start_server(6, rig());
    let mut devices = open(&srv);
    let hub = take(&mut devices, "ARGB Hub");
    let dev_id = address(&srv, 6, "ARGB Hub");
    let mut hub = WithParts::new(Box::new(hub), Ports::resizable());
    let setup = hub.setup().unwrap();
    assert_eq!(setup.limits["limits"][0]["max_leds"], 120);
    hub.set_setup(&serde_json::json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_8" }, { "leds": 2 }] }] }))
        .unwrap();
    // The one resize a size of 10 sent before, nothing else.
    let mut expected = header(dev_id, 1000, 8);
    expected.extend_from_slice(&0i32.to_le_bytes());
    expected.extend_from_slice(&10i32.to_le_bytes());
    assert_eq!(sent_to(&srv, packet_id::RGBCONTROLLER_RESIZE_ZONE, dev_id), [expected]);
    assert_eq!(hub.total_leds(), 11);
    assert_eq!(hub.zones()[0].name.split(" · ").nth(2), Some("ARGB fan 120 mm, 8 LEDs"));
    hub.start().unwrap();
    let colors = frame(11, 3);
    hub.write_frame(&colors).unwrap();
    wait_until(&srv, "the update", |st| st.controller("ARGB Hub").desc.colors.first() == Some(&wire(colors[0])));
    assert_eq!(srv.state().controller("ARGB Hub").desc.colors.len(), 11);
    // Choosing other parts of the same total sends nothing more.
    hub.set_setup(&serde_json::json!({ "channels": [{ "devices": [{ "leds": 2 }, { "component": "generic.argb.fan120_8" }] }] }))
        .unwrap();
    assert_eq!(sent_to(&srv, packet_id::RGBCONTROLLER_RESIZE_ZONE, dev_id).len(), 1);
    hub.stop().unwrap();
}
