//! pcap files made by other tools (Wireshark, tcpdump, USBPcapCMD), as the capture
//! import reads them: whole and as a stream in pieces, which must agree, then
//! surveyed and a few of the devices found imported; never a panic. The input is
//! tried as it is and after a pcap header with a USB link type, so the fuzzer gets
//! past the magic number at once.
#![no_main]

use candela_capture::import;
use candela_capture::pcap;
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
    let read = pcap::read(bytes);
    // The stream, fed in pieces of 1 to 64 bytes.
    let piece = 1 + usize::from(bytes.last().copied().unwrap_or(0) % 64);
    let mut stream = pcap::Stream::new();
    let mut streamed = Ok(Vec::new());
    for chunk in bytes.chunks(piece) {
        match stream.feed(chunk) {
            Ok(records) => {
                if let Ok(all) = &mut streamed {
                    all.extend(records);
                }
            }
            Err(e) => {
                streamed = Err(e);
                break;
            }
        }
    }
    match (&read, &streamed) {
        (Ok((_, records)), Ok(all)) => assert_eq!(records, all, "the stream reads what read reads"),
        (Err(_), Ok(all)) => assert!(bytes.len() < 24 && all.is_empty()),
        (Ok(_), Err(e)) => panic!("the stream refused what read takes: {e}"),
        (Err(_), Err(_)) => {}
    }
    import_file(bytes);
}

fuzz_target!(|data: &[u8]| {
    check(data);
    let linktype = [249, 189, 220][usize::from(data.first().copied().unwrap_or(0) % 3)];
    let mut file = pcap::write_header(linktype, 65535);
    file.extend_from_slice(data);
    check(&file);
});
