//! Measuring what NVAPI's calls leave behind in a process, and what the way through
//! another one costs. On a real Windows PC with an NVIDIA card, one test at a time:
//! `--ignored --nocapture --test-threads=1 card_bus::measuring`. They only read: one byte
//! without a register at 0x62, as the search for a Gigabyte card does, and the lighting
//! zones' state.

use super::client::{Client, Launch, Limits, Started};
use super::helper::{self, Cards};
use super::protocol::{Card, Failure};
use super::{ARG, LIMITS, start};
use crate::bus::{Bus, Op, Reply};
use crate::nvapi::{NvI2cInfoV3, NvapiBus, win};
use std::ffi::c_void;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdapterInfo {
    handle: u32,
    luid: [u32; 2],
    sources: u32,
    move_regions: i32,
}

#[repr(C)]
struct EnumAdapters {
    count: u32,
    list: *mut AdapterInfo,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn D3DKMTEnumAdapters2(e: *mut EnumAdapters) -> i32;
    fn D3DKMTCloseAdapter(handle: *const u32) -> i32;
}

/// Opens every adapter once; the handles are the caller's to close.
fn open_adapters() -> Vec<u32> {
    let mut list = [AdapterInfo::default(); 32];
    let mut e = EnumAdapters { count: list.len() as u32, list: list.as_mut_ptr() };
    // SAFETY: room for as many adapters as stated.
    if unsafe { D3DKMTEnumAdapters2(&mut e) } < 0 {
        return Vec::new();
    }
    list[..e.count as usize].iter().map(|i| i.handle).collect()
}

/// How full this process's table of graphics handles is.
fn table() -> u32 {
    let opened = open_adapters();
    let last = opened.iter().map(|h| (h >> 6) & 0xFF_FFFF).max();
    for handle in &opened {
        // SAFETY: opened just now, closed once.
        unsafe { D3DKMTCloseAdapter(handle) };
    }
    last.unwrap_or(0)
}

/// Leaves about `n` handles open, as such a call does.
fn fill(n: usize) {
    let mut left = n;
    while left > 0 {
        let opened = open_adapters().len();
        assert_ne!(opened, 0);
        left = left.saturating_sub(opened);
    }
}

/// Runs `f` a few times first (what is opened once and kept), then `n` times.
fn measure(what: &str, n: u32, mut f: impl FnMut()) {
    for _ in 0..3 {
        f();
    }
    let (before, began) = (table(), Instant::now());
    for _ in 0..n {
        f();
    }
    let took = began.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    let after = table();
    let left = (f64::from(after) - f64::from(before)) / f64::from(n);
    println!("{what}: {n} times, {took:.3} ms and {left:.2} handles each; {after} in the table now");
}

const ONE: Op = Op::ReadByte { addr: 0x62 };

#[test]
#[ignore = "measuring on a real card"]
fn what_the_calls_leave_behind() {
    measure("load + unload", 50, || drop(win::Api::load()));
    let api = win::Api::load().unwrap();
    measure("load + unload while another holds it", 50, || drop(win::Api::load()));
    measure("enumerate", 200, || drop(api.gpus()));
    for gpu in api.gpus().unwrap() {
        println!("{:?} {:?}", gpu.ids, gpu.address);
        let mut bus = NvapiBus::new(win::Port::new(api.clone(), gpu.handle), "");
        println!("answer: {:?}", bus.execute(&ONE));
        measure("NvAPI_I2CReadEx", 500, || drop(bus.execute(&ONE)));
        // The documented call (`NvAPI_I2CRead`, nvapi_interface.h) for the same byte.
        type I2cRead = unsafe extern "C" fn(*mut c_void, *mut NvI2cInfoV3) -> i32;
        if let Some(p) = api.function(0x2FDE_12C5) {
            // SAFETY: the function with that id has this signature.
            let read = unsafe { std::mem::transmute::<*mut c_void, I2cRead>(p) };
            let mut status = 0;
            measure("NvAPI_I2CRead", 500, || {
                let mut data = [0u8; 1];
                let mut info = NvI2cInfoV3::for_transfer(0x62, None, &mut data);
                // SAFETY: a valid handle, and buffers that outlive the call.
                status = unsafe { read(gpu.handle.raw(), &mut info) };
            });
            println!("answer: status {status}");
        }
        for more in [100_000, 700_000] {
            fill(more);
            measure("NvAPI_I2CReadEx with a full table", 300, || drop(bus.execute(&ONE)));
        }
    }
}

/// Why [`crate::nvidia_illumination`] stays in the service. (What a write leaves isn't
/// known: the card this was measured on has no zones.)
#[test]
#[ignore = "measuring on a real card"]
fn what_the_lighting_zones_leave_behind() {
    use crate::nvidia_illumination::abi::*;
    let api = win::Api::load().unwrap();
    for gpu in api.gpus().unwrap() {
        let h = gpu.handle.raw();
        let mut status = 0;
        // SAFETY (each block): the function with that id has this signature, and takes a
        // structure of the size its version states.
        if let Some(p) = api.function(ID_ILLUM_ZONES_GET_INFO) {
            let f = unsafe { std::mem::transmute::<*mut c_void, ZonesInfoFn>(p) };
            measure("zones: info", 300, || status = unsafe { f(h, &mut *ZoneInfoParams::request()) });
            println!("answer: status {status}");
        }
        if let Some(p) = api.function(ID_ILLUM_ZONES_GET_CONTROL) {
            let f = unsafe { std::mem::transmute::<*mut c_void, ZonesControlFn>(p) };
            let mut zones = 0;
            measure("zones: control", 300, || {
                let mut b = ZoneControlParams::request();
                status = unsafe { f(h, &mut *b) };
                zones = b.num_illum_zones_control;
            });
            println!("answer: status {status}, {zones} zones");
        }
        measure("the card's name", 300, || drop(api.full_name(gpu.handle)));
    }
}

/// Answers at once, like a card nobody has to wait for.
struct Instantly;

impl Cards for Instantly {
    fn run(&mut self, _: &Card, _: u32, ops: &[Op]) -> Result<Vec<Reply>, Failure> {
        Ok(vec![Reply::Byte(7); ops.len()])
    }
}

const FAKE_CARD: &str = "CANDELA_FAKE_CARD";

/// Not a test: the process [`what_the_pipe_costs`] starts.
#[test]
#[ignore = "a process of another test"]
fn a_process_with_a_fake_card() {
    if std::env::var_os(FAKE_CARD).is_some() {
        let input = std::io::BufReader::new(std::io::stdin());
        helper::serve(input, std::io::stdout(), || Ok(Instantly), || std::process::exit(0));
    }
}

#[test]
#[ignore = "measuring on a real PC"]
fn what_the_pipe_costs() {
    // SAFETY: one test at a time, and no other thread reads the environment.
    unsafe { std::env::set_var(FAKE_CARD, "1") };
    let launch: Launch = Arc::new(|| {
        let own = std::env::current_exe().unwrap();
        let args = ["--ignored", "--exact", "card_bus::measuring::a_process_with_a_fake_card", "--nocapture"];
        let Started { process, to, mut from } = start::start(&own, &args)?;
        // What a test program says first.
        let mut b = [0u8];
        while from.read(&mut b).is_ok_and(|n| n == 1) && b[0] != b'{' {}
        Ok(Started { process, to, from: Box::new((&b"{"[..]).chain(from)) })
    });
    let card = Card { index: 0, ids: None, address: None };
    let forty = vec![Op::WriteBlockData { addr: 0x67, cmd: 3, data: vec![200, 201, 202] }; 40];
    let client = Client::new(Arc::clone(&launch), LIMITS);
    let began = Instant::now();
    client.warm_up();
    println!("ready after {:?}", began.elapsed());
    measure("one call through the pipe", 2000, || drop(client.run(card, 0, &[ONE]).unwrap()));
    measure("a sequence of 40 through the pipe", 2000, || drop(client.run(card, 0, &forty).unwrap()));
    let client = Client::new(launch, Limits { calls: 400, ..LIMITS });
    let mut longest = Duration::ZERO;
    for _ in 0..4000 {
        let began = Instant::now();
        assert_eq!(client.run(card, 0, &[ONE]).unwrap(), [Reply::Byte(7)]);
        longest = longest.max(began.elapsed());
    }
    println!("4000 calls, a fresh process every 400: the longest took {longest:?}; {:?}", client.status());
    assert_eq!(client.status().failed, 0);
    client.end(Duration::from_secs(2));
}

/// The whole way to the card. `CANDELA_EXE`: the service's program file.
#[test]
#[ignore = "measuring on a real card"]
fn the_card_through_a_process() {
    let exe = PathBuf::from(std::env::var_os("CANDELA_EXE").expect("CANDELA_EXE"));
    let api = win::Api::shared().unwrap();
    let gpu = api.gpus().unwrap().into_iter().next().unwrap();
    let card = Card { index: gpu.index, ids: gpu.ids, address: gpu.address };
    let mut here = NvapiBus::new(win::Port::new(api.clone(), gpu.handle), "");
    let answer = here.execute(&ONE).map_err(|e| e.to_string());
    measure("in this process", 300, || drop(here.execute(&ONE)));

    let launch: Launch = Arc::new(move || start::start(&exe, &[ARG]));
    let client = Client::new(launch, Limits { calls: 400, ..LIMITS });
    let began = Instant::now();
    client.warm_up();
    println!("ready after {:?}", began.elapsed());
    let mut longest = Duration::ZERO;
    let (mut asked, mut same) = (0, 0);
    measure("through the process", 1500, || {
        let began = Instant::now();
        let through = client.run(card, 0, &[ONE]).map(|mut r| r.remove(0)).map_err(|f| f.error().to_string());
        longest = longest.max(began.elapsed());
        asked += 1;
        same += u32::from(through == answer);
    });
    println!("the longest took {longest:?}; {:?}", client.status());
    assert_eq!((same, client.status().failed), (asked, 0), "the card's own answer ({answer:?}) every time");
    client.end(Duration::from_secs(2));
}
