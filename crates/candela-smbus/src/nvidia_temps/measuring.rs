//! What the module answers on a real card, beside NVAPI, and what a read costs. Run on
//! purpose, as administrator, with `Nvidia.bin` next to the test program:
//! `cargo test -p candela-smbus -- --ignored nvidia_temps::measuring --nocapture`.
//! Reads only.

use super::*;
use crate::nvapi_monitor::win::Monitor;
use crate::pawnio;

/// Milliseconds one `f` takes: the middle and the longest of `n`.
fn time(n: usize, mut f: impl FnMut()) -> (f64, f64) {
    let mut took: Vec<f64> = (0..n)
        .map(|_| {
            let began = Instant::now();
            f();
            began.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    took.sort_by(f64::total_cmp);
    (took[n / 2], took[n - 1])
}

/// `CANDELA_NVIDIA_CARD`: bus, device and the card's name ("1,0,NVIDIA GeForce RTX 3090").
#[test]
#[ignore = "measuring on a real card"]
fn what_the_module_says() {
    let card = std::env::var("CANDELA_NVIDIA_CARD").expect("bus,device,name");
    let mut parts = card.splitn(3, ',');
    let mut number = || parts.next().and_then(|p| p.trim().parse::<u8>().ok()).expect("a number");
    let at = Location { bus: number(), device: number(), function: 0 };
    let name = parts.next().expect("a name").trim();
    println!("{name} at {at:?}: {:?}", Chips::of(name));
    let input = [u64::from(at.bus), u64::from(at.device), 0];

    let dir = pawnio::exe_dir().unwrap();
    let (open, _) = time(5, || drop(pawnio::open_module(&dir, MODULE_FILE)));
    let mut exec = pawnio::open_module(&dir, MODULE_FILE).unwrap();
    println!("opening and closing the module: {open:.3} ms");
    for (function, cells) in [(FN_THERMAL, THERMAL_OUT), (FN_MEMORY, MEMORY_OUT)] {
        let mut out = vec![0u64; cells];
        match exec.execute(function, &input, &mut out) {
            Ok(n) => println!("{function}: {n} cells, {:X?}", &out[..n]),
            Err(hr) => println!("{function}: 0x{:08X}", hr as u32),
        }
        let (middle, longest) = time(200, || {
            let _ = exec.execute(function, &input, &mut out);
        });
        println!("  one read {middle:.3} ms, the longest of 200 {longest:.3} ms");
    }
    // Other places on the bus (the card's sound device, the host bridge, none): the time
    // tells at which of the module's checks a refusal comes.
    for place in [[input[0], input[1], 1], [0, 0, 0], [250, 0, 0]] {
        for (function, cells) in [(FN_THERMAL, THERMAL_OUT), (FN_MEMORY, MEMORY_OUT)] {
            let mut out = vec![0u64; cells];
            let answer = exec.execute(function, &place, &mut out).map_err(|hr| format!("0x{:08X}", hr as u32));
            let (middle, _) = time(200, || {
                let _ = exec.execute(function, &place, &mut out);
            });
            println!("{function} at {place:?}: {answer:?}, {middle:.3} ms");
        }
    }
    drop(exec);

    let mut nvapi = Monitor::open().unwrap();
    let card = card_or_panic(at, name);
    let seconds = std::env::var("CANDELA_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    for second in 0..seconds {
        let a = card.read();
        let n = nvapi.read(at.bus, at.device, name, crate::nvapi_monitor::Ask::ALL).unwrap_or_default();
        println!(
            "{second:3} s: module {:?} hot spot {:?} note {:?}; NVAPI memory {:?} hot spot {:?}",
            a.temps.memory.iter().map(|s| (s.id, s.c)).collect::<Vec<_>>(),
            a.temps.hotspot_c,
            a.note,
            n.vram_c,
            n.hotspot_c
        );
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn card_or_panic(at: Location, name: &str) -> Arc<ThisCard> {
    super::card(at, name).expect("a card the module knows")
}
