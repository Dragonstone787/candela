//! pcapng files made by other tools (Wireshark, dumpcap), as the capture import
//! reads them: every packet belongs to an interface the file declares, and the file
//! is surveyed and a few of the devices found imported; never a panic. The input is
//! tried as it is and after a section header and a USB interface, so the fuzzer
//! gets past them at once.
#![no_main]

use candela_capture::import;
use candela_capture::pcapng;
use candela_capture::session::{Limits, Meta};
use libfuzzer_sys::fuzz_target;

/// The import as the service runs it: the devices in the file, then a capture of
/// the first few (a user picks some).
fn import_file(bytes: &[u8]) {
    let Ok(file) = import::events(bytes) else {
        return;
    };
    let found = import::survey(&file.events);
    assert!(found.len() <= import::MAX_DEVICES);
    let keys: Vec<String> = found.iter().take(8).map(|f| f.key.clone()).collect();
    if keys.is_empty() {
        return;
    }
    let meta = Meta {
        id: "20261211-000000-0001".into(),
        source: "import".into(),
        tool: "Candela fuzz".into(),
        note: String::new(),
        started_us: 0,
        align_clocks: false,
        limits: Limits::default(),
    };
    if let Err(e) = import::import(&file, &keys, meta, |_| {}) {
        panic!("the devices the survey found don't import: {e}");
    }
}

fn check(bytes: &[u8]) {
    if let Ok((ifaces, packets)) = pcapng::read(bytes) {
        for p in &packets {
            assert!(
                p.iface < ifaces.len(),
                "a packet of an undeclared interface"
            );
            assert!(p.data.len() <= bytes.len());
        }
    }
    import_file(bytes);
}

fuzz_target!(|data: &[u8]| {
    check(data);
    let linktype = [249, 189, 220][usize::from(data.first().copied().unwrap_or(0) % 3)];
    let mut w = pcapng::Writer::new("", "", "");
    w.interface(linktype, 0, "", "");
    let mut file = w.finish();
    file.extend_from_slice(data);
    check(&file);
});
