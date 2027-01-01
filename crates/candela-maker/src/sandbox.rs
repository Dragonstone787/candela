//! The closed box a package's module runs in.
//!
//! A module is WebAssembly, run by an interpreter: it never becomes machine code. All it
//! can reach is its own memory and the few functions of [`IMPORTS`], which talk to the
//! one device it was opened for. There are no files, no network, no other device, no time
//! of day, no random numbers and no other module.
//!
//! Every call has a limit of work ("fuel", counted by the interpreter; what Candela's
//! functions do for a module counts as its own) and of time (checked whenever it calls
//! one of them). A module that goes beyond
//! either, or beyond its memory, or does what WebAssembly forbids, is stopped where it is
//! ([`Fault::Crashed`]) and never called again; [`crate::device`] starts it afresh. If its
//! time ran out because the device didn't answer, that is no fault of the module's
//! ([`Fault::Silent`]).
//!
//! ## The interface, version 1
//!
//! What a module offers (`i32` everywhere; 0 is success, anything else failed, and
//! `fail` may say why):
//!
//! | Function | When |
//! |---|---|
//! | `memory` | its memory |
//! | `candela_buffer(len) -> pointer` | where the next `len` bytes for the module go |
//! | `candela_open(len)` | the device is open; the buffer holds lines `product=…`, `vid=…`, `pid=…`, `serial=…`. It calls `describe` |
//! | `candela_start()` | Candela takes over the lighting (optional) |
//! | `candela_frame(len)` | the buffer holds one frame: red, green, blue for each LED |
//! | `candela_stop()` | the device goes back to its own lighting (optional) |
//! | `candela_keepalive()` | nothing was sent for `keepalive_ms` (optional) |
//! | `candela_option(len)` | the user changed a setting; the buffer holds `key=value` (optional) |
//! | `candela_resize(zone, leds)` | the user set how many LEDs a zone has (optional) |
//! | `candela_poll()` | about once a second: speeds, battery, sensors, with `report` (optional) |
//! | `candela_fan(fan, percent)` | a fan's speed, by its place in the package; -1 gives it back (optional) |
//! | `candela_press(len)` | a button of its page was pressed; the buffer holds its key (optional) |
//! | `candela_draw(len)` | the buffer holds the id of a drawing area; it calls `draw` (optional) |
//! | `candela_picture(len, screen)` | the buffer holds a picture for one of its screens, by its place in the package, in the screen's format (needed with screens) |
//! | `candela_screen(screen, brightness)` | 0 to 100: Candela shows pictures on it now, this bright; -1: it goes back to its own (optional) |
//! | `candela_touch(len)` | the buffer holds lines `area=…`, `what=down`, `x=…`, `y=…` (optional) |
//! | `candela_update(len)` | install new firmware ([`crate::update`]), in a copy of the module of its own; the buffer holds lines `product=…`, `vid=…`, `pid=…`, `mode=usual` or `update`, `to=…`, `size=…` (optional) |

use crate::connection::Connection;
use crate::messages::{Allowed, Report};
use crate::update::Progress;
use candela_core::DeviceError;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wasmi::{
    Caller, Config, Engine, Error, Extern, ExternType, FuncType, Instance, Linker, Memory, Store, StoreLimits,
    StoreLimitsBuilder, TrapCode, TypedFunc, ValType,
};

/// The name the functions for modules are found under; a later version that isn't
/// compatible gets another.
pub const INTERFACE: &str = "candela_1";
/// A module's memory, at most.
const MEMORY: usize = 8 << 20;
/// The most a module may hand over at once (a description).
const MAX_TEXT: usize = 256 << 10;
/// The longest a module may wait at once.
const MAX_WAIT_MS: i32 = 2000;

/// What `send`, `receive` and the others give back when it isn't a number of bytes.
mod code {
    pub const TIMED_OUT: i32 = -1;
    /// Not on the package's list of messages, or too many stored ones.
    pub const REFUSED: i32 = -2;
    pub const FAILED: i32 = -3;
    pub const GONE: i32 = -4;
    /// The module asked for something that doesn't exist.
    pub const WRONG: i32 = -5;
}

/// The functions a module may use: name, and how many `i32` it takes.
const IMPORTS: &[(&str, usize)] = &[
    // (how, pointer, length): 0 output report, 1 feature report, 2 output report on the
    // control pipe, 3 data on the bulk endpoint or serial port.
    ("send", 3),
    // (how, pointer, length, milliseconds): 0 waits for an input report, 1 reads the
    // feature report whose id is the first byte, 2 asks for that input report, 3 waits for
    // data.
    ("receive", 4),
    ("wait", 1),
    ("describe", 2),
    ("report", 2),
    // The shapes of a drawing area (candela_core::page::Shape), as JSON.
    ("draw", 2),
    ("fail", 2),
    ("log", 2),
    ("now", 0),
    // (offset, pointer, length): bytes of the firmware to install. Only in candela_update.
    ("firmware", 3),
    // How much of it is on the device, in percent.
    ("progress", 1),
];

/// A module's own functions: name, how many `i32` it takes, whether it has to be there.
const EXPORTS: &[(&str, usize, bool)] = &[
    ("candela_buffer", 1, true),
    ("candela_open", 1, true),
    ("candela_start", 0, false),
    ("candela_frame", 1, false),
    ("candela_stop", 0, false),
    ("candela_keepalive", 0, false),
    ("candela_option", 1, false),
    ("candela_resize", 2, false),
    ("candela_poll", 0, false),
    ("candela_fan", 2, false),
    ("candela_press", 1, false),
    ("candela_draw", 1, false),
    ("candela_touch", 1, false),
    ("candela_picture", 2, false),
    ("candela_screen", 2, false),
    ("candela_update", 1, false),
];

/// How much a call may do, and how long it may take.
#[derive(Clone, Copy, Debug)]
pub struct Limit {
    fuel: u64,
    time: Duration,
}

impl Limit {
    const fn new(millions: u64, ms: u64) -> Self {
        Self { fuel: millions * 1_000_000, time: Duration::from_millis(ms) }
    }

    pub const OPEN: Self = Self::new(1000, 10_000);
    pub const FRAME: Self = Self::new(50, 1000);
    pub const USUAL: Self = Self::new(200, 4000);
    pub const PICTURE: Self = Self::new(400, 3000);

    /// For installing firmware: mostly waiting for the device.
    pub fn update(minutes: u32) -> Self {
        Self::new(20_000, u64::from(minutes) * 60_000)
    }
}

/// Why a call failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// The device or the module said no; the module goes on.
    Failed(String),
    /// The device is gone, or doesn't take anything any more.
    Lost(String),
    /// The module was stopped and is over.
    Crashed(String),
    /// Its time ran out while the device didn't answer: it is over, too.
    Silent,
}

impl Fault {
    /// As the service's device worker knows errors.
    pub fn into_error(self) -> DeviceError {
        match self {
            Fault::Failed(e) => DeviceError::Io(e),
            Fault::Lost(_) => DeviceError::Disconnected,
            Fault::Crashed(e) => DeviceError::Protocol(e),
            Fault::Silent => DeviceError::Timeout,
        }
    }
}

/// A module that was read, checked and made ready to run.
#[derive(Clone)]
pub struct Module {
    module: wasmi::Module,
}

impl std::fmt::Debug for Module {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Module")
    }
}

/// `count` numbers in, and one out if `result`.
fn numbers(count: usize, result: Option<ValType>) -> FuncType {
    FuncType::new(vec![ValType::I32; count], result)
}

fn import_type(name: &str) -> Option<FuncType> {
    let &(_, count) = IMPORTS.iter().find(|(n, _)| *n == name)?;
    Some(match name {
        "wait" | "fail" | "log" | "progress" => numbers(count, None),
        "now" => numbers(count, Some(ValType::I64)),
        _ => numbers(count, Some(ValType::I32)),
    })
}

impl Module {
    /// Reads a module and checks that it fits the interface.
    pub fn new(code: &[u8]) -> Result<Self, String> {
        if code.len() > crate::package::MAX_MODULE {
            return Err(format!("a module may have at most {} MB", crate::package::MAX_MODULE >> 20));
        }
        let mut config = Config::default();
        config
            .consume_fuel(true)
            .allow_start_fn(false)
            .set_max_cached_stacks(1)
            .wasm_multi_memory(false)
            .wasm_tail_call(false)
            .wasm_custom_page_sizes(false)
            .wasm_wide_arithmetic(false);
        let engine = Engine::new(&config);
        let module = wasmi::Module::new(&engine, code).map_err(|e| format!("not a module Candela can run ({e})"))?;
        for i in module.imports() {
            let known = (i.module() == INTERFACE).then(|| import_type(i.name())).flatten();
            match (known, i.ty()) {
                (Some(want), ExternType::Func(is)) if want == *is => {}
                (None, _) if i.module().starts_with("candela_") => {
                    return Err(format!("it needs a newer version of Candela ({} {})", i.module(), i.name()));
                }
                (None, _) => {
                    return Err(format!(
                        "it uses {} {}; a module has only the functions of {INTERFACE} (no files, no system)",
                        i.module(),
                        i.name()
                    ));
                }
                _ => return Err(format!("it uses {} with other numbers than Candela has it", i.name())),
            }
        }
        if !matches!(module.get_export("memory"), Some(ExternType::Memory(_))) {
            return Err("it doesn't export its memory".into());
        }
        for &(name, count, needed) in EXPORTS {
            match module.get_export(name) {
                None if !needed => {}
                None => return Err(format!("it has no function {name}")),
                Some(ExternType::Func(f)) if f == numbers(count, Some(ValType::I32)) => {}
                Some(_) => return Err(format!("{name} takes {count} numbers (i32) and gives one back")),
            }
        }
        Ok(Self { module })
    }

    pub fn has(&self, name: &str) -> bool {
        self.module.get_export(name).is_some()
    }

    /// Starts it for the device behind `io`. Nothing of it has run yet but the setting up
    /// of its memory.
    pub fn start(&self, io: impl Into<Connection>, allowed: Allowed, maker: &str) -> Result<Running, String> {
        let host = Host {
            io: io.into(),
            allowed,
            limits: StoreLimitsBuilder::new()
                .memory_size(MEMORY)
                .memories(1)
                .tables(4)
                .table_elements(10_000)
                .instances(1)
                .build(),
            until: Instant::now(),
            since: Instant::now(),
            said: None,
            trouble: None,
            lost: None,
            owed: false,
            silent: Duration::ZERO,
            described: None,
            reported: None,
            drawn: None,
            maker: maker.to_string(),
            firmware: None,
        };
        let mut store = Store::new(self.module.engine(), host);
        store.limiter(|h| &mut h.limits);
        store.set_fuel(Limit::OPEN.fuel).map_err(|e| e.to_string())?;
        let mut linker = Linker::new(self.module.engine());
        link(&mut linker).map_err(|e| e.to_string())?;
        let instance =
            linker.instantiate_and_start(&mut store, &self.module).map_err(|e| format!("it can't start: {e}"))?;
        let memory = instance.get_memory(&store, "memory").ok_or("it doesn't export its memory")?;
        Ok(Running { store, instance, memory, buffer: (0, 0), over: None })
    }
}

/// What the functions for modules work on.
struct Host {
    io: Connection,
    allowed: Allowed,
    limits: StoreLimits,
    /// When the running call has to be over.
    until: Instant,
    since: Instant,
    /// What the module said about its failure.
    said: Option<String>,
    /// The last thing that went wrong with the device in this call.
    trouble: Option<String>,
    /// The device is gone.
    lost: Option<String>,
    /// This call asked the device something, and nothing came yet.
    owed: bool,
    /// How long this call waited for a device that took nothing, or owed an answer.
    silent: Duration,
    described: Option<Vec<u8>>,
    reported: Option<Vec<u8>>,
    drawn: Option<Vec<u8>>,
    maker: String,
    /// The firmware it installs, while it does.
    firmware: Option<(Arc<[u8]>, Arc<Progress>)>,
}

impl Host {
    /// What is left of the call's time, as long as something is.
    fn left(&self) -> Result<Duration, Error> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(Error::new("it took too long")) } else { Ok(left) }
    }

    /// The number a module gets for a device's error.
    fn answer(&mut self, e: DeviceError) -> i32 {
        match e {
            DeviceError::Timeout => code::TIMED_OUT,
            DeviceError::Disconnected | DeviceError::NotAnswering(_) => {
                self.lost = Some(e.to_string());
                code::GONE
            }
            e => {
                self.trouble = Some(e.to_string());
                code::FAILED
            }
        }
    }

    /// `ms` as a module gave it, within its call's time.
    fn within(&self, ms: i32) -> Result<Duration, Error> {
        Ok(self.left()?.min(Duration::from_millis(ms.clamp(0, MAX_WAIT_MS) as u64)))
    }
}

type Call<'a> = Caller<'a, Host>;

/// The module's memory with what the functions work on, and the place `pointer`, `len` in
/// it, if there is one.
fn place<'a>(caller: &'a mut Call<'_>, pointer: i32, len: i32, max: usize) -> Option<(&'a mut [u8], &'a mut Host)> {
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else { return None };
    let (data, host) = memory.data_and_store_mut(caller);
    // Addresses are numbers without a sign.
    let (start, len) = (pointer as u32 as usize, len as u32 as usize);
    let end = start.checked_add(len).filter(|_| len <= max)?;
    Some((data.get_mut(start..end)?, host))
}

fn text(caller: &mut Call<'_>, pointer: i32, len: i32, max: usize) -> Option<String> {
    place(caller, pointer, len, max).map(|(data, _)| crate::plain(&String::from_utf8_lossy(data), max))
}

/// What every function for modules does first: the call's time must not be over, and the
/// work on `len` bytes is taken off its fuel. A module that only calls such functions
/// would else go on for as long as it likes.
fn charge(c: &mut Call<'_>, len: i32) -> Result<(), Error> {
    c.data().left()?;
    let cost = 200 + u64::from(len as u32);
    let left = c.get_fuel()?.checked_sub(cost).ok_or(TrapCode::OutOfFuel)?;
    c.set_fuel(left)
}

fn link(linker: &mut Linker<Host>) -> Result<(), Error> {
    linker.func_wrap(INTERFACE, "send", |mut c: Call<'_>, how: i32, pointer: i32, len: i32| -> Result<i32, Error> {
        charge(&mut c, len)?;
        let Some(report) = Report::from_number(how) else { return Ok(code::WRONG) };
        let Some((data, host)) = place(&mut c, pointer, len, report.longest()) else { return Ok(code::WRONG) };
        if let Err(why) = host.allowed.admit(report, data, Instant::now()) {
            let start: Vec<String> = data.iter().take(8).map(|b| format!("{b:02x}")).collect();
            host.trouble = Some(format!("the message {} … doesn't go out: {why}", start.join(" ")));
            return Ok(code::REFUSED);
        }
        if let Some((_, progress)) = &host.firmware {
            progress.sent();
        }
        let left = host.left()?;
        let begun = Instant::now();
        Ok(match host.io.send(report, data, left) {
            Ok(()) => {
                host.owed = true;
                len
            }
            Err(e) => {
                if matches!(e, DeviceError::Timeout) {
                    host.silent += begun.elapsed();
                }
                host.answer(e)
            }
        })
    })?;
    linker.func_wrap(
        INTERFACE,
        "receive",
        |mut c: Call<'_>, how: i32, pointer: i32, len: i32, ms: i32| -> Result<i32, Error> {
            charge(&mut c, len)?;
            let wait = c.data().within(ms)?;
            let Some((data, host)) = place(&mut c, pointer, len, MAX_TEXT) else { return Ok(code::WRONG) };
            if data.is_empty() {
                return Ok(code::WRONG);
            }
            let begun = Instant::now();
            let got = host.io.receive(how, data, wait);
            match got {
                // Waiting for what nobody asked for is the module's own idea. (1 and 2 ask.)
                Some(Ok(0) | Err(DeviceError::Timeout)) if host.owed || matches!(how, 1 | 2) => host.silent += begun.elapsed(),
                Some(Ok(1..)) => host.owed = false,
                _ => {}
            }
            Ok(match got {
                Some(Ok(n)) => n as i32,
                Some(Err(e)) => host.answer(e),
                None => code::WRONG,
            })
        },
    )?;
    linker.func_wrap(INTERFACE, "wait", |mut c: Call<'_>, ms: i32| -> Result<(), Error> {
        charge(&mut c, 0)?;
        std::thread::sleep(c.data().within(ms)?);
        c.data().left().map(|_| ())
    })?;
    linker.func_wrap(INTERFACE, "describe", |mut c: Call<'_>, pointer: i32, len: i32| -> Result<i32, Error> {
        charge(&mut c, len)?;
        let Some((data, host)) = place(&mut c, pointer, len, MAX_TEXT) else { return Ok(code::WRONG) };
        host.described = Some(data.to_vec());
        Ok(0)
    })?;
    linker.func_wrap(INTERFACE, "report", |mut c: Call<'_>, pointer: i32, len: i32| -> Result<i32, Error> {
        charge(&mut c, len)?;
        let Some((data, host)) = place(&mut c, pointer, len, MAX_TEXT) else { return Ok(code::WRONG) };
        host.reported = Some(data.to_vec());
        Ok(0)
    })?;
    linker.func_wrap(INTERFACE, "draw", |mut c: Call<'_>, pointer: i32, len: i32| -> Result<i32, Error> {
        charge(&mut c, len)?;
        let Some((data, host)) = place(&mut c, pointer, len, MAX_TEXT) else { return Ok(code::WRONG) };
        host.drawn = Some(data.to_vec());
        Ok(0)
    })?;
    linker.func_wrap(INTERFACE, "fail", |mut c: Call<'_>, pointer: i32, len: i32| -> Result<(), Error> {
        charge(&mut c, len)?;
        let said = text(&mut c, pointer, len, 300);
        c.data_mut().said = said;
        Ok(())
    })?;
    linker.func_wrap(INTERFACE, "log", |mut c: Call<'_>, pointer: i32, len: i32| -> Result<(), Error> {
        charge(&mut c, len)?;
        let Some(line) = text(&mut c, pointer, len, 300) else { return Ok(()) };
        let host = c.data_mut();
        if host.allowed.lines > 0 {
            host.allowed.lines -= 1;
            tracing::info!("the module of {:?} says {line:?}", host.maker);
        }
        Ok(())
    })?;
    linker.func_wrap(INTERFACE, "now", |mut c: Call<'_>| -> Result<i64, Error> {
        charge(&mut c, 0)?;
        Ok(c.data().since.elapsed().as_millis() as i64)
    })?;
    linker.func_wrap(
        INTERFACE,
        "firmware",
        |mut c: Call<'_>, offset: i32, pointer: i32, len: i32| -> Result<i32, Error> {
            charge(&mut c, len)?;
            let Some((data, host)) = place(&mut c, pointer, len, MAX_TEXT) else { return Ok(code::WRONG) };
            let Some((firmware, _)) = &host.firmware else { return Ok(code::WRONG) };
            let rest = firmware.get(offset as u32 as usize..).unwrap_or_default();
            let n = rest.len().min(data.len());
            data[..n].copy_from_slice(&rest[..n]);
            Ok(n as i32)
        },
    )?;
    linker.func_wrap(INTERFACE, "progress", |mut c: Call<'_>, percent: i32| -> Result<(), Error> {
        charge(&mut c, 0)?;
        if let Some((_, progress)) = &c.data().firmware {
            progress.set(percent);
        }
        Ok(())
    })?;
    Ok(())
}

/// A module at work on one device.
pub struct Running {
    store: Store<Host>,
    instance: Instance,
    memory: Memory,
    /// Where it takes bytes, and how many it said fit there.
    buffer: (u32, usize),
    /// Why it was stopped: it is never called again.
    over: Option<Fault>,
}

impl Running {
    /// Calls function `name` with `numbers`, after `bytes` went into its buffer (their
    /// length is the first number then). A function it doesn't have counts as done.
    pub fn call(&mut self, name: &str, bytes: Option<&[u8]>, numbers: [i32; 2], limit: Limit) -> Result<(), Fault> {
        if let Some(why) = &self.over {
            return Err(why.clone());
        }
        if self.instance.get_func(&self.store, name).is_none() {
            return Ok(());
        }
        let host = self.store.data_mut();
        (host.said, host.trouble, host.owed, host.silent) = (None, None, false, Duration::ZERO);
        host.until = Instant::now() + limit.time;
        let done = self.store.set_fuel(limit.fuel).and_then(|()| self.enter(name, bytes, numbers));
        let host = self.store.data_mut();
        // A device that is gone is gone, whatever the module made of it.
        if let Some(why) = host.lost.clone() {
            return Err(Fault::Lost(why));
        }
        let (said, trouble) = (host.said.take(), host.trouble.take());
        let silent = host.left().is_err() && host.silent >= limit.time / 2;
        match done {
            Ok(0) => Ok(()),
            Ok(n) => Err(Fault::Failed(match (said, trouble) {
                (Some(said), Some(trouble)) if !said.is_empty() => format!("{said} ({trouble})"),
                (Some(said), _) if !said.is_empty() => said,
                (_, Some(trouble)) => trouble,
                _ => format!("the module gave the error {n}"),
            })),
            Err(e) => {
                let crashed = |why: &str| Fault::Crashed(format!("the manufacturer's module crashed: {why}"));
                let why = match e.as_trap_code() {
                    None if silent => Fault::Silent,
                    Some(TrapCode::OutOfFuel) => crashed("it took too long"),
                    _ => crashed(&crate::plain(&e.to_string(), 200)),
                };
                self.over = Some(why.clone());
                Err(why)
            }
        }
    }

    fn enter(&mut self, name: &str, bytes: Option<&[u8]>, numbers: [i32; 2]) -> Result<i32, Error> {
        let mut numbers = numbers;
        if let Some(bytes) = bytes {
            numbers[0] = bytes.len() as i32;
            if bytes.len() > self.buffer.1 || self.buffer.1 == 0 {
                let f: TypedFunc<i32, i32> = self.instance.get_typed_func(&self.store, "candela_buffer")?;
                let at = f.call(&mut self.store, bytes.len() as i32)?;
                self.buffer = (at as u32, bytes.len());
            }
            self.memory
                .write(&mut self.store, self.buffer.0 as usize, bytes)
                .map_err(|_| Error::new("its buffer isn't in its memory"))?;
        }
        let count = EXPORTS.iter().find(|(n, ..)| *n == name).map_or(0, |(_, count, _)| *count);
        let [a, b] = numbers;
        match count {
            0 => self.instance.get_typed_func::<(), i32>(&self.store, name)?.call(&mut self.store, ()),
            1 => self.instance.get_typed_func::<i32, i32>(&self.store, name)?.call(&mut self.store, a),
            _ => self.instance.get_typed_func::<(i32, i32), i32>(&self.store, name)?.call(&mut self.store, (a, b)),
        }
    }

    /// What `candela_update` installs, and where it says how far it is.
    pub fn give_firmware(&mut self, firmware: Arc<[u8]>, progress: Arc<Progress>) {
        self.store.data_mut().firmware = Some((firmware, progress));
    }

    /// Whether it was stopped.
    pub fn crashed(&self) -> bool {
        self.over.is_some()
    }

    /// The description the module gave since this was last asked.
    pub fn described(&mut self) -> Option<Vec<u8>> {
        self.store.data_mut().described.take()
    }

    /// The readings the module gave since this was last asked.
    pub fn reported(&mut self) -> Option<Vec<u8>> {
        self.store.data_mut().reported.take()
    }

    /// What the module drew since this was last asked.
    pub fn drawn(&mut self) -> Option<Vec<u8>> {
        self.store.data_mut().drawn.take()
    }

    /// The device, for the messages that need no module.
    pub fn io(&mut self) -> &mut Connection {
        &mut self.store.data_mut().io
    }

    /// Ends the module and gives its device back, with the list of messages and what was
    /// counted by it.
    pub fn into_parts(self) -> (Connection, Allowed) {
        let host = self.store.into_data();
        (host.io, host.allowed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::DeviceResult;
    use candela_drivers::hid_util::{HidIo, MockIo};

    /// The makers' guide gives each call the limits it gets here.
    #[test]
    fn the_guide_says_the_limits_calls_get() {
        let guide = include_str!("../../../docs/makers/module.md");
        let row = |head: &str| guide.lines().find(|l| l.starts_with(&format!("| {head} |"))).unwrap_or_default().to_string();
        let (time, work) = (row("One call"), row("Work in one call"));
        let secs = |l: Limit| match l.time.as_millis() {
            1000 => "1 second".to_string(),
            ms => format!("{} seconds", ms / 1000),
        };
        let steps = |l: Limit| format!("{} million", l.fuel / 1_000_000);
        for (calls, limit) in [
            ("`candela_frame` and `candela_draw`", Limit::FRAME),
            ("`candela_picture`", Limit::PICTURE),
            ("`candela_open`", Limit::OPEN),
            ("the others", Limit::USUAL),
        ] {
            assert!(time.contains(&format!("{} for {calls}", secs(limit))), "{calls}: {time}");
            assert!(work.contains(&format!("{} steps for {calls}", steps(limit))) || work.contains(&format!("{} for {calls}", steps(limit))), "{calls}: {work}");
        }
    }

    fn boxed(io: &MockIo) -> Box<dyn HidIo> {
        Box::new(io.clone())
    }

    /// A module with one page of memory, a buffer at 1024 and `rest`.
    fn module(imports: &str, rest: &str) -> Result<Module, String> {
        let open = if rest.contains("candela_open") { "" } else { "(func (export \"candela_open\") (param i32) (result i32) i32.const 0)" };
        let text = format!(
            r#"(module {imports} (memory (export "memory") 1)
               (func (export "candela_buffer") (param i32) (result i32) i32.const 1024) {open} {rest})"#
        );
        Module::new(&wat::parse_str(text).unwrap())
    }

    const SEND: &str = r#"(import "candela_1" "send" (func $send (param i32 i32 i32) (result i32)))"#;

    fn listed(starts: &str) -> Allowed {
        let m = serde_json::json!({ "report": "output", "starts": starts, "length": 65 });
        Allowed::new(&[serde_json::from_value(m).unwrap()], &[], true).unwrap()
    }

    fn frame(m: &Module, io: &MockIo, messages: &Allowed, bytes: &[u8]) -> Result<(), Fault> {
        m.start(boxed(io), messages.clone(), "example").unwrap().call("candela_frame", Some(bytes), [0, 0], Limit::FRAME)
    }

    /// Sends what is in its buffer.
    const ECHO: &str = r#"(func (export "candela_frame") (param i32) (result i32)
        (i32.ne (call $send (i32.const 0) (i32.const 1024) (local.get 0)) (local.get 0)))"#;

    #[test]
    fn a_module_sends_what_is_listed_and_nothing_else() {
        let (m, io) = (module(SEND, ECHO).unwrap(), MockIo::new());
        frame(&m, &io, &listed("00 a0"), &[0, 0xA0, 1, 2, 3]).unwrap();
        assert_eq!(io.writes(), [vec![0, 0xA0, 1, 2, 3]]);
        let err = frame(&m, &io, &listed("00 a0"), &[0, 0xB0, 1]).unwrap_err();
        assert!(matches!(&err, Fault::Failed(e) if e.contains("00 b0 01") && e.contains("isn't on the package's list")), "{err:?}");
        assert_eq!(io.writes().len(), 1);
    }

    #[test]
    fn a_module_that_never_ends_is_stopped() {
        let m = module("", r#"(func (export "candela_frame") (param i32) (result i32) (loop $l (br $l)) i32.const 0)"#).unwrap();
        let mut r = m.start(boxed(&MockIo::new()), listed("00"), "example").unwrap();
        let start = Instant::now();
        let err = r.call("candela_frame", Some(&[1]), [0, 0], Limit::FRAME).unwrap_err();
        assert_eq!(err, Fault::Crashed("the manufacturer's module crashed: it took too long".into()));
        // (It ends by the work done, not by the clock: about 5 s in a test build, four times that on a busy PC.)
        assert!(start.elapsed() < Duration::from_secs(90), "{:?}", start.elapsed());
        assert!(r.crashed());
        // It isn't called again.
        assert!(matches!(r.call("candela_open", Some(b"{}"), [0, 0], Limit::OPEN), Err(Fault::Crashed(_))));
    }

    #[test]
    fn a_module_that_waits_too_long_is_stopped() {
        let wait = r#"(import "candela_1" "wait" (func $wait (param i32)))"#;
        let m = module(wait, r#"(func (export "candela_frame") (param i32) (result i32) (loop $l (call $wait (i32.const 100)) (br $l)) i32.const 0)"#).unwrap();
        let start = Instant::now();
        assert!(matches!(frame(&m, &MockIo::new(), &listed("00"), &[1]), Err(Fault::Crashed(_))));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn only_an_answer_that_is_owed_is_the_devices_fault() {
        /// Takes everything and says nothing.
        struct Mute;
        impl HidIo for Mute {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                Ok(data.len())
            }
            fn read_timeout(&mut self, _: &mut [u8], ms: i32) -> DeviceResult<usize> {
                std::thread::sleep(Duration::from_millis(ms as u64));
                Ok(0)
            }
            fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
                Ok(())
            }
            fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
                Ok(0)
            }
        }
        let two = format!(r#"{SEND} (import "candela_1" "receive" (func $receive (param i32 i32 i32 i32) (result i32)))"#);
        let ask = "(drop (call $send (i32.const 0) (i32.const 1024) (local.get 0)))";
        for (ask, silent) in [(ask, true), ("", false)] {
            let m = module(&two, &format!(
                r#"(func (export "candela_frame") (param i32) (result i32) {ask}
                   (loop $l (drop (call $receive (i32.const 0) (i32.const 2048) (i32.const 64) (i32.const 100))) (br $l)) i32.const 0)"#
            ))
            .unwrap();
            let mut r = m.start(Box::new(Mute) as Box<dyn HidIo>, listed("00 a0"), "example").unwrap();
            let got = r.call("candela_frame", Some(&[0, 0xA0, 1]), [0, 0], Limit::FRAME).unwrap_err();
            assert_eq!(got == Fault::Silent, silent, "{got:?}");
            assert_eq!(matches!(got, Fault::Crashed(_)), !silent, "{got:?}");
        }
    }

    #[test]
    fn a_module_that_only_calls_candela_is_stopped_too() {
        let describe = r#"(import "candela_1" "describe" (func $f (param i32 i32) (result i32)))"#;
        let now = r#"(import "candela_1" "now" (func $f (result i64)))"#;
        for (import, call) in [(describe, "(call $f (i32.const 0) (i32.const 65536))"), (now, "(call $f)")] {
            let m = module(import, &format!(r#"(func (export "candela_frame") (param i32) (result i32) (loop $l (drop {call}) (br $l)) i32.const 0)"#)).unwrap();
            let start = Instant::now();
            assert!(matches!(frame(&m, &MockIo::new(), &listed("00"), &[1]), Err(Fault::Crashed(_))));
            assert!(start.elapsed() < Duration::from_secs(3), "{import}: {:?}", start.elapsed());
        }
    }

    #[test]
    fn a_module_that_reaches_outside_of_its_memory_is_stopped() {
        let m = module("", r#"(func (export "candela_frame") (param i32) (result i32) (i32.load (i32.const 70000)))"#).unwrap();
        assert!(matches!(frame(&m, &MockIo::new(), &listed("00"), &[1]), Err(Fault::Crashed(_))));
        // A pointer outside of it for a function of Candela's is only refused.
        let m = module(SEND, r#"(func (export "candela_frame") (param i32) (result i32) (call $send (i32.const 0) (i32.const -4) (i32.const 65)))"#).unwrap();
        let err = frame(&m, &MockIo::new(), &listed("00"), &[1]).unwrap_err();
        assert_eq!(err, Fault::Failed("the module gave the error -5".into()));
        // And so is a buffer it hasn't got.
        let text = r#"(module (memory (export "memory") 1)
            (func (export "candela_buffer") (param i32) (result i32) i32.const 65530)
            (func (export "candela_open") (param i32) (result i32) i32.const 0)
            (func (export "candela_frame") (param i32) (result i32) i32.const 0))"#;
        let m = Module::new(&wat::parse_str(text).unwrap()).unwrap();
        assert!(matches!(frame(&m, &MockIo::new(), &listed("00"), &[0; 60]), Err(Fault::Crashed(e)) if e.contains("buffer")));
    }

    #[test]
    fn a_module_gets_no_more_memory_than_it_may_have() {
        let m = module("", r#"(func (export "candela_frame") (param i32) (result i32) (memory.grow (i32.const 1000)))"#).unwrap();
        assert_eq!(frame(&m, &MockIo::new(), &listed("00"), &[1]), Err(Fault::Failed("the module gave the error -1".into())));
        let text = r#"(module (memory (export "memory") 1000)
            (func (export "candela_buffer") (param i32) (result i32) i32.const 0)
            (func (export "candela_open") (param i32) (result i32) i32.const 0))"#;
        let m = Module::new(&wat::parse_str(text).unwrap()).unwrap();
        assert!(m.start(boxed(&MockIo::new()), listed("00"), "example").is_err());
        // Calls within calls without end.
        let deep = r#"(func $f (param i32) (result i32) (call $f (local.get 0))) (export "candela_frame" (func $f))"#;
        assert!(matches!(frame(&module("", deep).unwrap(), &MockIo::new(), &listed("00"), &[1]), Err(Fault::Crashed(_))));
    }

    #[test]
    fn what_isnt_a_module_for_candela_is_refused() {
        assert!(Module::new(b"MZ\x90\0").unwrap_err().contains("not a module"));
        assert!(Module::new(b"\0asm\x01\0\0\0").unwrap_err().contains("memory"));
        let wasi = r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#;
        assert!(module(wasi, "").unwrap_err().contains("no files"));
        let newer = r#"(import "candela_2" "send" (func (param i32) (result i32)))"#;
        assert!(module(newer, "").unwrap_err().contains("newer version"));
        let odd = r#"(import "candela_1" "send" (func (param i64) (result i32)))"#;
        assert!(module(odd, "").unwrap_err().contains("send"));
        let frame = r#"(func (export "candela_frame") (param i64) (result i32) i32.const 0)"#;
        assert!(module("", frame).unwrap_err().contains("candela_frame"));
        let start = "(func $s) (start $s)";
        assert!(module("", start).is_err(), "nothing runs by itself");
    }

    #[test]
    fn a_module_reads_answers_and_says_why_it_failed() {
        let imports = r#"(import "candela_1" "receive" (func $receive (param i32 i32 i32 i32) (result i32)))
            (import "candela_1" "fail" (func $fail (param i32 i32)))"#;
        let rest = r#"(data (i32.const 0) "no answer") (func (export "candela_frame") (param i32) (result i32)
            (if (i32.ge_s (call $receive (i32.const 0) (i32.const 2048) (i32.const 64) (i32.const 5)) (i32.const 0))
              (then (return (i32.load8_u (i32.const 2048)))))
            (call $fail (i32.const 0) (i32.const 9)) (i32.const 1))"#;
        let (m, io) = (module(imports, rest).unwrap(), MockIo::new());
        io.push_reply([0u8, 1, 2]);
        assert_eq!(frame(&m, &io, &listed("00"), &[1]), Ok(()));
        assert_eq!(frame(&m, &io, &listed("00"), &[1]), Err(Fault::Failed("no answer".into())));
    }
}
