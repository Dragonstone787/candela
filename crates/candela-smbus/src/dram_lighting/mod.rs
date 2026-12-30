//! Memory-stick lighting on the board's memory SMBus, built from
//! docs/protocols/dram-lighting.md alone (Candela's clean-room process):
//!
//! - **ENE sticks:** DDR5 G.Skill Trident Z5 RGB and Z5 Neo RGB (at 0x70 plus the
//!   hub's id; colours through the chip's static effect), and
//!   DDR4 G.Skill Trident Z RGB, T-Force Delta RGB and GeIL Super Luce RGB (live
//!   colours in direct mode, once the sticks have addresses of their own: the move
//!   from 0x77 that gives them one has a switch of its own).
//! - **T-Force Xtreem ARGB** (DDR4), where another program already gave the sticks
//!   addresses of their own.
//! - **Corsair DDR4 with addressable lighting:** Vengeance RGB PRO, PRO SL and RS
//!   and Dominator Platinum RGB, with the frames of Corsair's DDR5 sticks
//!   ([`crate::corsair_dram`]) at 0x58 plus the slot. Only sticks with protocol 4
//!   or newer; older ones know stored effects only and are named, not lit. On a
//!   board whose sticks are all Corsair no other family's probes run.
//! - **Kingston FURY Beast and Renegade RGB** (DDR5 at 0x60 plus the HID, DDR4 at
//!   0x58 plus the slot), identified by reads alone and given still colours only,
//!   at most one change a second for the whole kit ([`kingston`]): what their chip
//!   keeps over a power cut isn't known.
//! - **HyperX Predator and Fury RGB**, and FURY DDR4 kits with the same chip: one
//!   chip at 0x27 for the whole kit, live colours, on DDR4 boards of Kingston
//!   sticks only.
//! - **KLEVV DDR5 RGB:** named from the memory table, never reached (no public
//!   driver Candela follows lights them: section 14, question 37). **Crucial and
//!   Patriot:** left out; nothing goes to 0x27, 0x39-0x3C or 0x77 on their boards,
//!   and nothing ever to 0x20-0x23 (question 46).
//!
//! The module is installed only by the user, and every family stays off until the
//! user turns it on ([`SWITCHES`]). How it keeps the bus safe:
//!
//! - The makers come from the firmware's memory table or, on Linux, the kernel's
//!   SPD files ([`makers`]). Nothing is probed for a maker they don't name, and no
//!   SPD is read over the bus.
//! - One gate ([`gate`]) checks every request right before the only place this
//!   driver reaches the bus, and lets through exactly the requests of sections 6
//!   and 7 this version uses. Everything else is refused: the 0xAA save, any write
//!   to an SPD or a hub, a write to a Kingston or HyperX chip before its identity
//!   passed and any effect of theirs, anything at 0x20-0x23 and at 0x78 and above.
//!   Each stick's handle of the bus forwards only its own address.
//! - A search runs when the service starts, when a family is turned on, and when
//!   the user asks for one; otherwise only the sticks found before are tested
//!   again. On DDR5 boards each part of the search runs at most once per boot
//!   ([`set_memo_place`]).
//! - Sleep and resume (7.5): the sticks keep the last colours while the PC sleeps.
//!   After it wakes ([`woke`]) each stick passes its identity test again before
//!   Candela writes to it, and no stick is moved until the user asks for a search. A
//!   mutex taken from a program that ended holding it does the same, and stops the
//!   move until Candela restarts. Each stick is handed back to its own effect when
//!   Candela stops with it.
//! - Nothing is ever saved to a stick, and another program's changes (moved
//!   addresses, a hub page left elsewhere) are reported, never undone.

mod detect;
pub(crate) mod gate;
mod kingston;
pub mod makers;
pub(crate) mod protocol;
mod sticks;
#[cfg(test)]
mod tests;

use crate::bus::{SharedBus, bus_seconds, paced_fps};
use crate::{Detected, conflicts};
use detect::{Ask, FoundStick, Known};
use gate::Session;
use makers::{Board, Stick};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime};
use sticks::{MemoryStick, Running};

pub use kingston::STOP_WAIT;
pub use makers::{MemoryDevice, memory_devices};

/// This driver's name, in device ids and the daemon's module list.
pub const DRIVER: &str = "dram_lighting";

/// The sticks whose lighting this driver drives, as `(maker, product line)` (2.3.1,
/// 2.4, 2.5, 2.6), for the service's list of supported hardware.
pub const SUPPORTED: &[(&str, &str)] = &[
    ("G.Skill", "Trident Z5 RGB and Trident Z5 Neo RGB (DDR5)"),
    ("G.Skill", "Trident Z RGB (DDR4)"),
    ("TeamGroup", "T-Force Delta RGB (DDR4)"),
    ("GeIL", "Super Luce RGB (DDR4)"),
    ("TeamGroup", "T-Force Xtreem ARGB (DDR4)"),
    ("Corsair", "Vengeance RGB PRO, PRO SL and RS (DDR4)"),
    ("Corsair", "Dominator Platinum RGB (DDR4)"),
    ("Kingston", "FURY Beast RGB and Renegade RGB (DDR5), still colours"),
    ("Kingston", "FURY Beast RGB (DDR4), still colours"),
    ("Kingston", "HyperX Predator RGB and Fury RGB, FURY RGB with the same chip (DDR4)"),
];

/// The user's switches, one per family, all off by default (1.2).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DramSettings {
    /// "ENE DDR5 sticks".
    pub ene_ddr5: bool,
    /// "ENE DDR4 sticks": finds sticks that already have an address of their own.
    pub ene_ddr4: bool,
    /// "Give ENE DDR4 sticks their own addresses": the move, only while
    /// [`DramSettings::ene_ddr4`] is on too.
    pub ene_ddr4_move: bool,
    /// "T-Force Xtreem sticks": finds sticks another program already moved.
    pub xtreem: bool,
    /// "Kingston FURY and HyperX sticks": both chips, one switch.
    pub kingston: bool,
    /// "Corsair DDR4 sticks".
    pub corsair_ddr4: bool,
}

impl DramSettings {
    /// Whether any family is on (the move alone finds nothing).
    pub fn any(&self) -> bool {
        self.ene_ddr5 || self.ene_ddr4 || self.xtreem || self.kingston || self.corsair_ddr4
    }

    /// The switch called `key` (see [`SWITCHES`]).
    pub fn get(&self, key: &str) -> Option<bool> {
        Some(match key {
            "ene_ddr5" => self.ene_ddr5,
            "ene_ddr4" => self.ene_ddr4,
            "ene_ddr4_move" => self.ene_ddr4_move,
            "xtreem" => self.xtreem,
            "kingston" => self.kingston,
            "corsair_ddr4" => self.corsair_ddr4,
            _ => return None,
        })
    }

    /// Whether a switch is on now that was off in `before`: a reason for a new
    /// search (7.1).
    fn turned_on_since(&self, before: &DramSettings) -> bool {
        SWITCHES
            .iter()
            .any(|s| self.get(s.key) == Some(true) && before.get(s.key) == Some(false))
    }
}

/// One of the user's switches, with the words the website shows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Switch {
    /// Its key in [`DramSettings`] (and the configuration).
    pub key: &'static str,
    pub label: &'static str,
    /// The sticks it covers.
    pub devices: &'static str,
    /// What can go wrong, in plain words (1.2, 2.8), shown before it is turned on.
    pub warning: &'static str,
    /// The switch it needs: it does nothing while that one is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<&'static str>,
}

/// The switches, in the order the website lists them.
pub const SWITCHES: [Switch; 6] = [
    Switch {
        key: "ene_ddr5",
        label: "ENE DDR5 sticks",
        devices: "G.Skill Trident Z5 RGB and Trident Z5 Neo RGB",
        warning: "Experimental and not yet tested on real sticks. The lighting chips share their wires \
                  with the chips that hold each stick's settings, and a wrong write there can stop the PC \
                  from booting. Candela only looks for these sticks when the firmware's memory table names \
                  G.Skill, reads at 0x70 plus each filled slot's number, and writes only to chips that \
                  answer with the ENE signature and the version these sticks report. It searches at most \
                  once per boot: on some PCs repeated searches by other programs lost the sticks until a \
                  full shutdown. Close OpenRGB, SignalRGB and the memory and board makers' lighting apps \
                  first.",
        needs: None,
    },
    Switch {
        key: "ene_ddr4",
        label: "ENE DDR4 sticks",
        devices: "G.Skill Trident Z RGB, T-Force Delta RGB, GeIL Super Luce RGB",
        warning: "Experimental and not yet tested on real sticks. These sticks all start at one shared \
                  address (0x77). With this switch alone Candela only finds sticks that already have an \
                  address of their own, given by another program or by the next switch, and never writes \
                  to 0x77; it reads there only when every filled slot holds a G.Skill, TeamGroup or GeIL \
                  stick. It reads at the ENE addresses (0x70-0x76 and 0x39-0x3D, not 0x39-0x3C beside a \
                  Crucial, Micron, Patriot or unnamed stick) only when the memory table names G.Skill, \
                  TeamGroup or GeIL, and writes only to chips that answered as ENE memory. The lighting \
                  chips share their wires with the chips that hold each stick's settings; a wrong write \
                  there can stop the PC from booting.",
        needs: None,
    },
    Switch {
        key: "ene_ddr4_move",
        label: "Give ENE DDR4 sticks their own addresses",
        devices: "ENE DDR4 sticks still at 0x77",
        warning: "One public driver (OpenRGB) does this step, and it has open reports of memory buses that \
                  locked up during it. Writes to the sticks waiting at 0x77 so each takes an address of its \
                  own: the identity test's register pointers, then two register writes per round. Every stick \
                  still at 0x77 receives them. Candela does it only after the chip at 0x77 passed the full ENE \
                  identity test, only when the memory table shows one kit of G.Skill, TeamGroup or GeIL \
                  sticks (the same maker and part number in every slot), never on DDR5 boards and never \
                  right after the PC woke up. The new addresses \
                  last until the PC is switched off and Candela can't undo them: the firmware and other \
                  programs find the sticks there after a restart. OpenRGB's move has hung some PCs after \
                  sleep or hibernation.",
        needs: Some("ene_ddr4"),
    },
    Switch {
        key: "xtreem",
        label: "T-Force Xtreem sticks",
        devices: "T-Force Xtreem ARGB (DDR4)",
        warning: "Experimental, not yet tested, and known from one source only. Candela finds only sticks \
                  that another program already moved to an address of their own (0x70-0x76 or 0x39-0x3D, \
                  not 0x39-0x3C beside a Crucial, Micron, Patriot or unnamed stick); it doesn't move them \
                  itself. It reads there only when the memory table names TeamGroup, and writes only to \
                  chips that answered with the Xtreem identity.",
        needs: None,
    },
    Switch {
        key: "kingston",
        label: "Kingston FURY and HyperX sticks",
        devices: "Kingston FURY Beast and Renegade RGB (still colours), HyperX Predator RGB and Fury RGB",
        warning: "Experimental and never tried on real sticks. The lighting chips share their wires with \
                  the chips that hold each stick's settings, and a wrong write there can stop the PC from \
                  booting. Candela looks only when every filled slot is a Kingston stick without a register \
                  chip, and writes only to a chip that answered its identity to reads alone. Kingston \
                  sticks get still colours, at most one change a second, because whether they keep them \
                  after a power-off isn't known. Close Kingston FURY CTRL first. When Candela stops, the \
                  sticks get back what they showed where they can; HyperX sticks their rainbow.",
        needs: None,
    },
    Switch {
        key: "corsair_ddr4",
        label: "Corsair DDR4 sticks",
        devices: "Vengeance RGB PRO, PRO SL and RS, Dominator Platinum RGB (DDR4)",
        warning: "Experimental and not yet tested on real sticks. The lighting chips share their wires with \
                  the chips that hold each stick's settings, and a wrong write there can stop the PC from \
                  booting. Candela looks at 0x58 plus the number of each filled slot, only when the memory \
                  table lists nothing but Corsair DDR4 sticks and names one with addressable lighting (on \
                  Linux the kernel's SPD files can tell the slots of a mixed kit), and writes only to a chip \
                  that answered with Corsair's signature. Sticks with an older protocol are named but not \
                  lit. Close iCUE, OpenRGB and SignalRGB first.",
        needs: None,
    },
];

/// Every address this driver may ever reach on the memory bus: the bus's handle
/// is opened for these (and the other memory drivers' own), and each search and
/// stick narrows it further.
pub fn addresses() -> Vec<u8> {
    detect::every_address()
}

/// The PC's current boot for a memo kept in a file ([`MemoPlace::File`]), to keep
/// DDR5 searches to one per boot (7.1): the service's boot marker, whole, in the
/// form the file keeps, and the comparison the service makes for the memo (the
/// kernel's boot id; for a file without one, the time the PC started or the time
/// the file was last written). This crate needn't know the type.
#[derive(Clone, Debug)]
pub struct MemoBoot {
    /// This boot, as the file keeps it.
    pub now: serde_json::Value,
    /// Whether a boot kept in a file (the first), which was last written at the
    /// time given (`None` when that can't be read), is this one (the last); `None`
    /// when that can't be told, or the first isn't a boot.
    pub same: fn(&serde_json::Value, Option<SystemTime>, &serde_json::Value) -> Option<bool>,
}

impl MemoBoot {
    /// Whether `kept`, a boot a memo file holds, is this one, the file last written
    /// at `written`; `None` when that can't be told (the memo then counts:
    /// [`BootKeeper::load`]).
    pub fn is(&self, kept: &serde_json::Value, written: Option<SystemTime>) -> Option<bool> {
        (self.same)(kept, written, &self.now)
    }
}

/// Where the memo of this boot's DDR5 searches is kept besides the service's
/// memory (7.1), so a restart of the service in the same boot doesn't search again.
#[derive(Clone, Debug)]
pub enum MemoPlace {
    /// A file in `dir` (the configuration's folder), kept with this boot (`boot`),
    /// which tells whether the file is this boot's.
    File { dir: PathBuf, boot: MemoBoot },
    /// A text the PC keeps for exactly as long as the boot lasts, for every account
    /// (Windows: a value of the machine's registry key that lives in memory only):
    /// what it holds is this boot's, so nothing is compared. `read` gives it (`None`
    /// when there is none) and `write` stores it. `older`: the folder an older
    /// version kept its file in ([`MemoPlace::File`]), with this boot to tell that
    /// file's by: taken over at the first load while the store has no memo
    /// ([`take_over`]).
    Store {
        read: fn() -> Option<String>,
        write: fn(&str) -> std::io::Result<()>,
        older: Option<(PathBuf, MemoBoot)>,
    },
}

/// What searches on a DDR5 board did in this boot (7.1): each part runs once. A
/// part is kept as begun before its first request on the bus, with nothing found,
/// and its result replaces that when it ends, so a search the service didn't live
/// to end (the emergency service ended it, a crash) isn't run again either. A part
/// none of whose requests went out is put back as it was (it hasn't run); one cut
/// short after a request went out (the service's stop, an abandoned SMBus mutex) is
/// kept as unfinished with what it found (`detect::Part`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct BootMemo {
    /// The filled slots (HIDs) the slot search found, if it ran or began; whether
    /// it began and didn't finish.
    pub slots: Option<Vec<u8>>,
    pub slots_unfinished: bool,
    /// Whether the ENE DDR5 search ran or began, the HIDs it found sticks at, and
    /// whether it didn't finish.
    pub ene_searched: bool,
    pub ene: Vec<u8>,
    pub ene_unfinished: bool,
    /// Whether the Kingston search ran or began, the HIDs it found lit sticks at,
    /// its notes about sticks it named but doesn't light, and whether it didn't
    /// finish (also when the service's stop cut its reads short).
    pub kingston_searched: bool,
    pub kingston: Vec<u8>,
    pub kingston_notes: Vec<String>,
    pub kingston_unfinished: bool,
}

impl BootMemo {
    /// What an older version's file brings into the store ([`take_over`]): the
    /// flags and the slot lists, each slot one of 0 to 7 and each family's list
    /// within the filled slots where those are known. Never the notes: the file is
    /// an account's, which any program of that account can write, and the store
    /// shows on every account's Devices page (the notes about Kingston sticks named
    /// but not lit are then missing until the PC restarts).
    fn taken_over(self) -> BootMemo {
        let numbers = |list: Vec<u8>, within: Option<&Vec<u8>>| {
            let mut list: Vec<u8> = list
                .into_iter()
                .filter(|n| *n <= 7 && within.is_none_or(|w| w.contains(n)))
                .collect();
            list.sort_unstable();
            list.dedup();
            list
        };
        let slots = self.slots.map(|s| numbers(s, None));
        BootMemo {
            ene: numbers(self.ene, slots.as_ref()),
            kingston: numbers(self.kingston, slots.as_ref()),
            slots,
            slots_unfinished: self.slots_unfinished,
            ene_searched: self.ene_searched,
            ene_unfinished: self.ene_unfinished,
            kingston_searched: self.kingston_searched,
            kingston_notes: Vec::new(),
            kingston_unfinished: self.kingston_unfinished,
        }
    }
}

/// The file the boot's memo is kept in, next to the configuration.
const MEMO_FILE: &str = "dram-lighting-boot.json";

#[derive(Serialize, Deserialize)]
struct MemoFile {
    boot: serde_json::Value,
    ddr5: BootMemo,
}

/// Where the boot's memo lives: only in memory (tests, and before the service set a
/// place), or also in its place.
#[derive(Default)]
struct BootKeeper {
    place: Option<MemoPlace>,
    memo: Option<BootMemo>,
    /// A write failed and the log said so: the next failures aren't logged.
    warned: bool,
    /// An older version's file whose memo was taken over and isn't in the store yet:
    /// removed at the first write to the store that succeeds ([`take_over`]).
    taken_from: Option<PathBuf>,
}

impl BootKeeper {
    /// The memo of this boot, read from its place while there is none in memory.
    ///
    /// - A store's memo is this boot's; a value that doesn't parse is no memo.
    ///   While the store has none, at the first load, an older version's file is
    ///   taken over ([`take_over`]).
    /// - A file's memo counts when the service's comparison says its boot is this
    ///   one ([`MemoBoot::is`], with the time the file was last written). One whose
    ///   boot can't be told counts too (fewer searches): it is written again with
    ///   this boot's value (or goes into the store), so it is this boot's from then
    ///   on and ends with it.
    fn load(&mut self) -> Option<BootMemo> {
        if self.memo.is_some() {
            return self.memo.clone();
        }
        // The memo, whether to keep it in its place, and an older version's file to
        // remove once it is kept there.
        let (memo, write, taken_from) = match &mut self.place {
            None => (None, false, None),
            Some(MemoPlace::File { dir, boot }) => match read_memo_file(&dir.join(MEMO_FILE)) {
                Some((file, written)) => {
                    let untold = boot.is(&file.boot, written).is_none();
                    (this_boot(file, written, boot), untold, None)
                }
                None => (None, false, None),
            },
            Some(MemoPlace::Store { read, older, .. }) => {
                let memo = read().and_then(|text| serde_json::from_str::<BootMemo>(&text).ok());
                match older.take() {
                    Some((dir, boot)) if memo.is_none() => {
                        let path = dir.join(MEMO_FILE);
                        match take_over(&path, &boot) {
                            Some(taken) => (Some(taken), true, Some(path)),
                            None => (None, false, None),
                        }
                    }
                    _ => (memo, false, None),
                }
            }
        };
        self.taken_from = taken_from;
        if write && let Some(memo) = &memo {
            self.write(memo);
        }
        self.memo = memo;
        self.memo.clone()
    }

    fn store(&mut self, memo: BootMemo) {
        if self.memo.as_ref() == Some(&memo) {
            return;
        }
        self.write(&memo);
        self.memo = Some(memo);
    }

    /// Keeps `memo` in its place. A write that fails is logged once; the memo stays
    /// in memory, so only the next start of the service searches again. The first
    /// that succeeds removes an older version's file taken over ([`take_over`]).
    fn write(&mut self, memo: &BootMemo) {
        let Some(place) = &self.place else {
            return;
        };
        match keep(place, memo) {
            Ok(()) => {
                if let Some(path) = self.taken_from.take() {
                    remove_older(&path);
                }
            }
            Err(e) => {
                if !std::mem::replace(&mut self.warned, true) {
                    tracing::warn!("{e}");
                }
            }
        }
    }
}

/// The memo file at `path`, if there is one that parses, with the time it was last
/// written (`None` when that can't be read). Read through Candela's own helper
/// ([`candela_core::files::read`]): while the service has administrator rights,
/// never through a link another program put in the file's or the folder's place, as
/// its writer and remover do.
fn read_memo_file(path: &Path) -> Option<(MemoFile, Option<SystemTime>)> {
    let (bytes, written) = candela_core::files::read(path).ok()?;
    Some((serde_json::from_slice::<MemoFile>(&bytes).ok()?, written))
}

/// An older version's memo file at `path`, taken over at the first load while the
/// store has no memo ([`BootKeeper::load`]): 0.2.0-beta.3 and older kept the memo
/// next to the settings on Windows too, and an update in the middle of a boot then
/// doesn't search a second time. This can go once nobody updates from 0.2.0-beta.3
/// or older any more.
///
/// The file is read the way it is removed ([`read_memo_file`]). Its memo counts as a
/// file's does ([`this_boot`], with the time the file was last written), and only
/// its numbers are taken ([`BootMemo::taken_over`]). The file is removed once a memo
/// of this service reached the store (the keeper's first write that succeeds), and
/// stays while none did, so the next start takes it over again. A file that isn't
/// taken (another boot's, or one that doesn't parse) is removed now.
fn take_over(path: &Path, now: &MemoBoot) -> Option<BootMemo> {
    let taken = read_memo_file(path)
        .and_then(|(file, written)| this_boot(file, written, now))
        .map(BootMemo::taken_over);
    if taken.is_none() {
        remove_older(path);
    }
    taken
}

/// Removes an older version's memo file through Candela's own remover
/// ([`candela_core::files::remove`]: while the service has administrator rights,
/// never through a link another program put in the folder's place); a removal that
/// fails only warns.
fn remove_older(path: &Path) {
    match candela_core::files::remove(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!(
            "cannot remove {}, where an older version kept the memory sticks' search: {e}",
            path.display()
        ),
    }
}

/// Writes `memo` to `place`. A file is written with this boot, through Candela's
/// own writer of whole files ([`candela_core::files::write`]): the bytes go into a
/// temporary file of this write's own, made new beside the file, and that takes the
/// file's place, so a write cut short (the PC loses power) leaves the old file as it
/// was (a half-written one wouldn't parse, would be no memo, and a search would run
/// a second time in this boot); and while the service has administrator rights it
/// writes through no link another program put in the file's or the folder's place.
fn keep(place: &MemoPlace, memo: &BootMemo) -> Result<(), String> {
    match place {
        MemoPlace::File { dir, boot } => {
            let path = dir.join(MEMO_FILE);
            let file = MemoFile {
                boot: boot.now.clone(),
                ddr5: memo.clone(),
            };
            serde_json::to_vec_pretty(&file)
                .map_err(|e| e.to_string())
                .and_then(|bytes| candela_core::files::write(&path, &bytes).map_err(|e| e.to_string()))
                .map_err(|e| {
                    format!(
                        "cannot keep the memory sticks' search in {}: {e}; the next start of the service in this \
                         boot searches for DDR5 sticks again",
                        path.display()
                    )
                })
        }
        MemoPlace::Store { write, .. } => serde_json::to_string(memo)
            .map_err(|e| e.to_string())
            .and_then(|text| write(&text).map_err(|e| e.to_string()))
            .map_err(|e| {
                format!(
                    "cannot keep the memory sticks' search for this boot: {e}; the next start of the service in \
                     this boot searches for DDR5 sticks again"
                )
            }),
    }
}

/// The memo `file` holds (last written at `written`), if it is this boot's
/// (`now`): when the service's comparison says so, or can't tell (see
/// [`BootKeeper::load`]).
fn this_boot(file: MemoFile, written: Option<SystemTime>, now: &MemoBoot) -> Option<BootMemo> {
    (now.is(&file.boot, written) != Some(false)).then_some(file.ddr5)
}

/// What the last search found.
struct Last {
    settings: DramSettings,
    sticks: Vec<FoundStick>,
    recognised: Vec<String>,
}

/// How long after the PC woke up a search the user asks for may move sticks
/// (7.5 says "not within the first seconds"; the time is Candela's choice:
/// section 14, question 23).
const MOVE_AFTER_WAKE: Duration = Duration::from_secs(30);

/// What this driver keeps for the life of the service: when to search, what was
/// found, what the bus went through.
pub(crate) struct Run {
    /// See [`Session`]: bumped by [`woke`] and by an abandoned mutex.
    epoch: Arc<AtomicU64>,
    /// Bumped by [`woke`] only: a stick stopped after a wake-up is started again
    /// at once, without a hand-back in between.
    wakes: Arc<AtomicU64>,
    last: Option<Last>,
    new_search_asked: bool,
    woke_at: Option<Instant>,
    /// A port took the SMBus mutex abandoned since the service started.
    abandoned: bool,
    boot: BootKeeper,
    /// The last search's session, to learn whether its ports met an abandoned mutex.
    session: Weak<Session>,
    /// The DDR5 sticks' own state, read when Candela first took each one (by
    /// address): what hand-back restores, also after the devices were opened again.
    own: sticks::OwnStates,
    /// Corsair DDR4 sticks that get nothing more.
    left_alone: sticks::LeftAlone,
    /// What the Kingston sticks share.
    kit: kingston::Kit,
    /// Wait between addresses during a search.
    gap: Duration,
    /// How often a lit stick looks for other lighting programs.
    look_every: Duration,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            epoch: Arc::default(),
            wakes: Arc::default(),
            last: None,
            new_search_asked: false,
            woke_at: None,
            abandoned: false,
            boot: BootKeeper::default(),
            session: Weak::new(),
            own: sticks::OwnStates::default(),
            left_alone: sticks::LeftAlone::default(),
            kit: kingston::Kit::default(),
            gap: detect::PROBE_GAP,
            look_every: sticks::LOOK_EVERY,
        }
    }
}

impl Run {
    fn woke(&mut self, at: Instant) {
        self.wakes.fetch_add(1, Ordering::AcqRel);
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.woke_at = Some(at);
    }

    /// Why the move can't run now (7.5), if it can't. `asked`: the user asked for
    /// this search.
    fn move_blocked(&self, asked: bool, now: Instant) -> Option<String> {
        if self.abandoned {
            return Some(
                "another program ended while holding the SMBus mutex; sticks are moved again only after \
                 Candela restarts"
                    .into(),
            );
        }
        let woke = self.woke_at?;
        if asked && now.saturating_duration_since(woke) >= MOVE_AFTER_WAKE {
            return None;
        }
        Some(format!(
            "the PC woke from sleep since Candela started; the move waits for Candela's next start, or for a \
             search you ask for at least {} seconds after waking",
            MOVE_AFTER_WAKE.as_secs()
        ))
    }

    /// One detection on the memory bus: a search, or the identity tests at the
    /// sticks found before (see the module's docs). Opens a device per stick.
    pub(crate) fn detect(
        &mut self,
        bus: &SharedBus,
        bus_key: &str,
        settings: &DramSettings,
        board: &Board,
        running: Running,
        now: Instant,
    ) -> Detected {
        let mut out = Detected::default();
        let asked = std::mem::take(&mut self.new_search_asked);
        let clash = conflicts::dram_clash(&running());
        if !clash.is_empty() {
            out.notes.push(format!(
                "Memory stick lighting doesn't start while {} runs: two programs on the memory bus at once \
                 can damage the sticks' settings. Close it and search again.",
                clash.join(", ")
            ));
            return out;
        }
        if self.session.upgrade().is_some_and(|s| s.saw_abandoned()) {
            self.abandoned = true;
        }
        if self.abandoned {
            out.notes.push(
                "Memory stick lighting: another program ended while holding the SMBus mutex since Candela \
                 started, so Candela only tests the sticks it found before and moves none until it restarts."
                    .into(),
            );
        }
        let new_search = !self.abandoned
            && (asked
                || self
                    .last
                    .as_ref()
                    .is_none_or(|l| settings.turned_on_since(&l.settings)));
        if new_search {
            // A Kingston stick a write failed at is tried again (7.3), with five
            // tries again.
            self.kit.given_up.clear();
            self.kit.fails.clear_all();
        }
        // A search once the service's wait for a stop is over: the service lives on.
        self.kit.ending.search_at(self.kit.clock.now());
        let memo = self.boot.load();
        let last = self.last.take();
        // The user started this search: asked for it, or turned a family on since
        // the service's last search (its first is the start's).
        let started = asked
            || last
                .as_ref()
                .is_some_and(|l| settings.turned_on_since(&l.settings));
        let known = match (&last, new_search) {
            (Some(l), false) => Some(Known {
                sticks: &l.sticks,
                recognised: &l.recognised,
            }),
            (None, false) => Some(Known {
                sticks: &[],
                recognised: &[],
            }),
            (_, true) => None,
        };
        let move_blocked = self.move_blocked(asked, now);
        // Each part of a DDR5 search is kept as it begins and ends (7.1).
        let boot = RefCell::new(&mut self.boot);
        let keep = |m: &BootMemo| boot.borrow_mut().store(m.clone());
        let ask = Ask {
            settings,
            board,
            epoch: Arc::clone(&self.epoch),
            move_blocked,
            known,
            asked: started,
            ddr5: memo.as_ref(),
            keep: &keep,
            left_alone: &self.left_alone,
            kit: &self.kit,
            gap: self.gap,
        };
        let search = detect::search(bus, &ask);
        if let Some(m) = &search.ddr5 {
            keep(m);
        }
        if let Some(session) = &search.session {
            self.abandoned |= session.saw_abandoned();
            self.session = Arc::downgrade(session);
        }
        self.last = Some(Last {
            settings: settings.clone(),
            sticks: search.sticks.clone(),
            recognised: search.recognised.clone(),
        });
        out.notes.extend(search.notes);
        let Some(session) = search.session else {
            return out;
        };
        let fps = frame_rate(&search.sticks);
        let shared = sticks::Shared {
            running,
            own: self.own.clone(),
            left_alone: self.left_alone.clone(),
            wakes: Arc::clone(&self.wakes),
            look_every: self.look_every,
            kit: self.kit.clone(),
        };
        for stick in search.sticks {
            let port = gate::Port::new(
                bus,
                Arc::clone(&session),
                gate::Scope::Stick(stick.addr),
                &[stick.addr],
            );
            out.devices.push(Box::new(MemoryStick::new(
                port,
                bus_key,
                stick,
                fps,
                shared.clone(),
            )));
        }
        out
    }
}

/// The memory bus's clock on AMD boards (8), and the host's cost per transfer.
const BUS_HZ: f64 = 93_750.0;
const OVERHEAD_PER_OP: f64 = 0.0005;
/// The share of the memory bus all sticks together may use: it also carries the
/// sensors' reads and the firmware's.
const BUS_SHARE: f64 = 0.4;

/// The frame rate for every stick: at most 10 frames per second for the whole
/// bus (8), less when one full frame of every stick takes longer. Kingston sticks
/// take still colours at their own pace ([`kingston`]) and don't count.
fn frame_rate(sticks: &[FoundStick]) -> f32 {
    let seconds: f64 = sticks
        .iter()
        .filter(|s| !matches!(s.chip, gate::Chip::Kingston { .. }))
        .map(|s| bus_seconds(&sticks::full_frame(s).concat(), BUS_HZ, OVERHEAD_PER_OP))
        .sum();
    paced_fps(seconds, BUS_SHARE, 1.0, 10.0)
}

fn run() -> MutexGuard<'static, Run> {
    static RUN: OnceLock<Mutex<Run>> = OnceLock::new();
    RUN.get_or_init(|| {
        let mut run = Run::default();
        run.kit.ending = ending().clone();
        Mutex::new(run)
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

/// The moment the service began the stop it ends with ([`service_stops`]),
/// for [`run`]'s kit: kept apart from [`run`], whose lock a search holds for
/// seconds.
fn ending() -> &'static kingston::Ending {
    static ENDING: OnceLock<kingston::Ending> = OnceLock::new();
    ENDING.get_or_init(Default::default)
}

/// The service begins the stop it ends with: call it once, as it tells its
/// device workers to stop (or as the session's end begins, which leaves less
/// time). From now on no Kingston or HyperX frame begins, one under way ends
/// early with its end, and the sticks' hand-backs count their time from here
/// (section 14, question 43). Never waits. Other memory sticks see no change.
pub fn service_stops() {
    ending().set(Instant::now());
}

/// The PC woke from sleep or hibernation: every stick passes its identity test
/// again before Candela writes to it, and no stick is moved now (7.5). Call it
/// before the devices are started again.
pub fn woke() {
    run().woke(Instant::now());
}

/// The user asked for a new search (the website's rescan): the next detection
/// searches again instead of testing only the sticks found before. On DDR5 boards
/// the parts that ran or began in this boot (a request of them went out) still
/// don't run again (7.1): only a restart of the PC searches anew.
pub fn ask_new_search() {
    run().new_search_asked = true;
}

/// Keeps what DDR5 searches did in this boot in `place` besides the service's
/// memory, so a restart of the service in the same boot doesn't search again (7.1).
/// Call it once at start; without it the memo lasts as long as the service.
pub fn set_memo_place(place: MemoPlace) {
    run().boot = BootKeeper {
        place: Some(place),
        ..BootKeeper::default()
    };
}

/// The board's sticks, as `table` (the firmware's raw memory table, if it could be
/// read) and `files` (the kernel's SPD files on the memory bus) tell them.
pub(crate) fn board(table: Option<&[u8]>, files: makers::SpdFiles) -> Board {
    Board {
        table: table
            .map(memory_devices)
            .unwrap_or_default()
            .iter()
            .map(Stick::from_table)
            .collect(),
        files: files.sticks,
        unread: files.unread,
    }
}

/// The sticks in the firmware's memory table (`table`, raw as Windows gives it)
/// whose lighting the families switched on in `settings` would drive, by maker and
/// part number: for the service's notice of what needs PawnIO. Reads nothing but
/// the table.
pub fn driven_sticks(table: &[u8], settings: &DramSettings) -> Vec<String> {
    use makers::Maker::{GSkill, Geil, TeamGroup};
    let devices = memory_devices(table);
    let board = board(Some(table), Default::default());
    let Some(memory) = board.memory() else {
        return Vec::new();
    };
    let f = detect::families(settings, &board, memory);
    let mut out: Vec<String> = Vec::new();
    for (device, stick) in devices.iter().zip(&board.table) {
        let of = |makers: &[makers::Maker]| makers.iter().any(|m| stick.is(*m));
        let driven = (f.ene_ddr5 && of(&[GSkill]))
            || (f.ene_ddr4 && of(&[GSkill, TeamGroup, Geil]))
            || (f.xtreem && of(&[TeamGroup]))
            || (f.corsair && stick.corsair_product().is_some())
            || (f.kingston && stick.kingston_only());
        let name = format!("{} {}", device.maker.trim(), device.part.trim())
            .trim()
            .to_string();
        let name = if name.is_empty() {
            format!("the stick in {}", device.slot)
        } else {
            name
        };
        if driven && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Detection on the memory bus `bus` (`bus_key` names it in device ids), for the
/// platform code: the switches in `settings`, the board's sticks in `board`.
pub(crate) fn detect_on(
    bus: &SharedBus,
    bus_key: &str,
    settings: &DramSettings,
    board: &Board,
    out: &mut Detected,
) {
    let found = run().detect(
        bus,
        bus_key,
        settings,
        board,
        Arc::new(conflicts::running_processes),
        Instant::now(),
    );
    out.devices.extend(found.devices);
    out.notes.extend(found.notes);
}
