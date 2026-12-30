//! The card bus process's side: requests in, answers out, until the pipe closes.

use super::protocol::{Answer, Card, Failure, Hello, Request, line};
use crate::bus::{Op, Reply};
use std::io::{BufRead, Write};
use std::sync::mpsc;

/// The cards a request can be for: NVAPI's, a fake in tests.
pub trait Cards {
    /// Runs `ops` on `card`'s port as one sequence, stopping at the first failure.
    fn run(&mut self, card: &Card, speed: u32, ops: &[Op]) -> Result<Vec<Reply>, Failure>;
}

/// Answers every request of `input` on `output`, after the hello. `input` is read on
/// a thread of its own, which calls `closed` as soon as it ends: a call that hangs in
/// the driver, or a library that takes long to load, must not keep the process.
pub fn serve<C: Cards>(
    mut input: impl BufRead + Send + 'static,
    mut output: impl Write,
    open: impl FnOnce() -> Result<C, String>,
    closed: impl FnOnce() + Send + 'static,
) {
    let (tx, requests) = mpsc::channel::<Vec<u8>>();
    let reader = std::thread::Builder::new().name("requests".into()).spawn(move || {
        loop {
            let mut text = Vec::new();
            match input.read_until(b'\n', &mut text) {
                Ok(n) if n > 0 && text.ends_with(b"\n") => {
                    if tx.send(text).is_err() {
                        break;
                    }
                }
                // The end, half a line before it included: the service is gone.
                _ => break,
            }
        }
        closed();
    });
    if reader.is_err() {
        return;
    }
    let mut say = |line: Vec<u8>| output.write_all(&line).and_then(|()| output.flush()).is_ok();
    let mut cards = match open() {
        Ok(cards) => cards,
        Err(why) => {
            say(line(&Hello::new(Some(why))));
            return;
        }
    };
    if !say(line(&Hello::new(None))) {
        return;
    }
    for text in requests {
        // Anything else than a request means the two don't understand each other: it
        // ends, and the service starts another.
        let Ok(Request { id, card, speed, ops }) = serde_json::from_slice(&text) else {
            return;
        };
        // The service checked every transaction already ([`crate::bus::SharedBus`]);
        // once more before anything of the sequence goes out.
        let result = match ops.iter().try_for_each(Op::validate) {
            Ok(()) => cards.run(&card, speed, &ops),
            Err(e) => Err(Failure::new(e, None)),
        };
        if !say(line(&Answer { id, result })) {
            return;
        }
    }
}

#[cfg(windows)]
pub use nvapi::main;

#[cfg(windows)]
mod nvapi {
    use super::*;
    use crate::bus::Bus;
    use crate::nvapi::NvapiBus;
    use crate::nvapi::win::{Api, GpuHandle, Port};
    use std::sync::Arc;

    /// NVIDIA's cards through this process's own NVAPI.
    struct Nvapi {
        api: Arc<Api>,
        cards: Vec<(Card, GpuHandle)>,
    }

    impl Nvapi {
        fn open() -> Result<Self, String> {
            let api = Api::load()?;
            if !api.has_i2c() {
                return Err(crate::nvapi::NO_I2C_NOTE.into());
            }
            let cards = list(&api)?;
            Ok(Self { api, cards })
        }

        fn find(&self, card: &Card) -> Option<GpuHandle> {
            self.cards.iter().find(|(c, _)| card.is(c)).map(|(_, handle)| *handle)
        }
    }

    fn list(api: &Api) -> Result<Vec<(Card, GpuHandle)>, String> {
        let gpus = api.gpus()?.into_iter();
        Ok(gpus.map(|g| (Card { index: g.index, ids: g.ids, address: g.address }, g.handle)).collect())
    }

    impl Cards for Nvapi {
        fn run(&mut self, card: &Card, speed: u32, ops: &[Op]) -> Result<Vec<Reply>, Failure> {
            let handle = match self.find(card) {
                Some(handle) => handle,
                // One that came after this process started.
                None => {
                    self.cards = list(&self.api).map_err(|e| Failure::Disconnected(Some(e)))?;
                    self.find(card).ok_or_else(|| {
                        Failure::Disconnected(Some(format!("the NVIDIA driver lists no such card at {}", card.place())))
                    })?
                }
            };
            let mut bus = NvapiBus::new(Port::new(self.api.clone(), handle), "").with_speed(speed);
            bus.execute_all(ops).map_err(|e| Failure::new(e, bus.lost_because()))
        }
    }

    /// The whole of `candela --card-bus`.
    pub fn main() {
        use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        // SAFETY: a plain call. A crash in the driver's library ends the process at
        // once, without an error box or a report being written first.
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
        // SAFETY: ends this process, which keeps nothing that needs an orderly end.
        // Not an ordinary exit: that waits for the libraries, and so for a call that
        // hangs in one of them.
        let end = || unsafe {
            TerminateProcess(GetCurrentProcess(), 0);
        };
        serve(std::io::BufReader::new(std::io::stdin()), std::io::stdout(), Nvapi::open, end);
        end();
    }
}
