//! The overdrive table's files on a Linux system: finding the AMD cards, reading
//! them, and the one place that writes ([`AmdOdBackend::send`]).

use super::book::{Book, Clock, Source};
use super::{LEVEL_FILE, OD_FILE, OdCommand, OdTable, controls, memory_writable, odd_form, parse, permitted};
use crate::backend::{GpuBackend, WriteError};
use crate::memory::MemoryFacts;
use crate::model::{Control, GpuReading, Live, Pci, Setting, Unit, Vendor};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Offers the stock of another Candela record ([`GpuBackend::known_stock`]) to the
/// book. The core clock is the record's stock top; the memory's is the record's
/// offset range, turned into a clock once the table's range is read.
fn note_stock(book: &Book, stock: &crate::guard::Stock) {
    if stock.vendor != Vendor::Amd || !stock.card.starts_with("amdgpu:") {
        return;
    }
    if let Some(l) = stock.limits.get(&Setting::CoreClockMax) {
        book.offer(&stock.card, Clock::Core, l.stock, Source::Record);
    }
    if let Some(l) = stock.limits.get(&Setting::MemOffset) {
        book.hint_memory(&stock.card, (l.min, l.max));
    }
}

/// Everything Candela ever writes to these files: the allow-list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Message {
    /// To the overdrive table.
    Table(OdCommand),
    /// `manual` to the performance level, when the table refused a write at
    /// `auto` (description 3.3).
    LevelManual,
    /// `auto` back, once the values are at stock again.
    LevelAuto,
    /// `r`: the kernel's reset of the overdrive table, then `c` (G13).
    TableReset,
}

impl Message {
    /// The file in the card's `device` folder and the bytes of the one write.
    pub(crate) fn file_and_text(self) -> (&'static str, String) {
        match self {
            Message::Table(c) => (OD_FILE, c.text()),
            Message::TableReset => (OD_FILE, "r\n".to_string()),
            Message::LevelManual => (LEVEL_FILE, "manual\n".to_string()),
            Message::LevelAuto => (LEVEL_FILE, "auto\n".to_string()),
        }
    }
}

/// Writes one text to one file; the tests put a fake kernel here.
pub(crate) type Sender = Box<dyn FnMut(&Path, &str) -> io::Result<()> + Send>;

/// The one write of a command: no creating, no truncating, one `write` call.
fn write_file(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    let mut f = fs::OpenOptions::new().write(true).open(path)?;
    let n = f.write(text.as_bytes())?;
    if n != text.len() {
        return Err(io::Error::other("the kernel took only part of the command"));
    }
    Ok(())
}

struct Card {
    id: String,
    /// `/sys/class/drm/cardN/device`.
    dev: PathBuf,
    name: String,
    pci: Option<Pci>,
}

/// AMD cards with the amdgpu driver, through the overdrive table.
pub(crate) struct AmdOdBackend {
    cards: Vec<Card>,
    send: Sender,
    /// The stock clocks, the level Candela set and the values to stage again,
    /// for this boot: shared with every backend the process opens.
    book: Arc<Book>,
}

fn read(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn read_num(p: &Path) -> Option<f64> {
    read(p)?.parse().ok()
}

fn hex(p: &Path) -> Option<u16> {
    u16::from_str_radix(read(p)?.trim_start_matches("0x"), 16).ok()
}

/// `0000:03:00.0` into bus, device and function.
fn slot(text: &str) -> Option<(u8, u8, u8)> {
    let mut parts = text.rsplitn(3, ':');
    let dev_fn = parts.next()?;
    let bus = u8::from_str_radix(parts.next()?, 16).ok()?;
    let (dev, func) = dev_fn.split_once('.')?;
    Some((bus, u8::from_str_radix(dev, 16).ok()?, func.parse().ok()?))
}

impl AmdOdBackend {
    /// Finds the cards under `root` (`/sys/class/drm`). Reads only.
    pub(crate) fn open_at(root: &Path, send: Sender, book: Arc<Book>) -> Result<Self, String> {
        let none = || "No AMD card with the amdgpu driver".to_string();
        let dir = fs::read_dir(root).map_err(|_| none())?;
        let mut cards: Vec<Card> = Vec::new();
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(n) = name.strip_prefix("card") else { continue };
            if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let dev = entry.path().join("device");
            if hex(&dev.join("vendor")) != Some(0x1002) {
                continue;
            }
            let uevent = read(&dev.join("uevent")).unwrap_or_default();
            let field = |k: &str| uevent.lines().find_map(|l| l.strip_prefix(k)).map(str::to_string);
            let (Some(at), Some(driver)) = (field("PCI_SLOT_NAME="), field("DRIVER=")) else {
                continue;
            };
            if driver != "amdgpu" || cards.iter().any(|c| c.id.ends_with(&at)) {
                continue;
            }
            let device_id = hex(&dev.join("device")).unwrap_or(0);
            let pci = slot(&at).map(|(bus, device, function)| Pci {
                bus,
                device,
                function,
                vendor: 0x1002,
                device_id,
                subsystem_vendor: hex(&dev.join("subsystem_vendor")).unwrap_or(0),
                subsystem_device: hex(&dev.join("subsystem_device")).unwrap_or(0),
            });
            let name = read(&dev.join("product_name"))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("AMD GPU (1002:{device_id:04x})"));
            cards.push(Card { id: format!("amdgpu:{at}"), dev, name, pci });
        }
        if cards.is_empty() {
            return Err(none());
        }
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(AmdOdBackend { cards, send, book })
    }

    /// The real system's cards.
    pub(crate) fn open() -> Result<Self, String> {
        Self::open_at(Path::new("/sys/class/drm"), Box::new(write_file), super::book::global())
    }

    fn card(&self, id: &str) -> Result<usize, WriteError> {
        self.cards
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| WriteError::NotFound(format!("{id} is gone")))
    }

    fn table(&self, i: usize) -> Option<OdTable> {
        read(&self.cards[i].dev.join(OD_FILE)).map(|t| parse(&t))
    }

    /// The one place that writes: only [`Message`]s go out.
    fn send(&mut self, i: usize, m: Message) -> Result<(), WriteError> {
        let (file, text) = m.file_and_text();
        let path = self.cards[i].dev.join(file);
        tracing::info!("{}: {} <- {:?}", self.cards[i].id, file, text.trim_end());
        (self.send)(&path, &text).map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => {
                WriteError::NoPermission("Changing AMD overdrive values needs root".to_string())
            }
            io::ErrorKind::NotFound => WriteError::NotFound(format!(
                "{}: the overdrive file is gone (card removed, or the overdrive bit is off)",
                self.cards[i].id
            )),
            _ => WriteError::Failed(format!(
                "The kernel refused \"{}\" ({e})",
                text.trim_end()
            )),
        })
    }

    /// The stock highest core and memory clocks of card `id` whose table is
    /// `t` now: as the book has them for this boot, else as read now (then
    /// recorded). A memory stock a record offered is taken here, where the
    /// table's range turns it into a clock: both ends of the record's offset
    /// range must give the same clock, or the record is of another table.
    fn stocks(&self, id: &str, t: Option<&OdTable>) -> (Option<f64>, Option<f64>) {
        if let Some((min, max)) = self.book.take_memory_hint(id)
            && let Some((lo, hi)) = t.and_then(|t| t.range_mclk)
            && ((lo - min) - (hi - max)).abs() < 0.5
        {
            self.book.offer(id, Clock::Memory, lo - min, Source::Record);
        }
        let core = self.book.stock(id, Clock::Core, t.and_then(|t| t.sclk).map(|(_, hi)| hi));
        let mem = self.book.stock(id, Clock::Memory, t.and_then(|t| t.mclk));
        (core, mem)
    }

    /// The command, then the commit; `before` is the table as read before it.
    /// After a commit that failed, the command it staged would go with the
    /// next commit: until a commit goes through, every other value the card
    /// had before is staged again first, each checked against the allow-list
    /// (open question 14.18).
    fn command(&mut self, i: usize, c: OdCommand, before: &OdTable) -> Result<(), WriteError> {
        let id = self.cards[i].id.clone();
        let pending = self.book.restage(&id);
        let again: Vec<OdCommand> = pending
            .iter()
            .flatten()
            .copied()
            .filter(|r| std::mem::discriminant(r) != std::mem::discriminant(&c))
            .collect();
        if let Some(bad) = again.iter().find(|r| !permitted(before, **r)) {
            return Err(WriteError::Failed(format!(
                "An earlier change on this card wasn't committed, and Candela can't stage {:?} again within the card's limits: use AMD's reset (factory reset) first",
                bad.text().trim_end()
            )));
        }
        for r in again {
            self.send(i, Message::Table(r))?;
        }
        self.send(i, Message::Table(c))?;
        match self.send(i, Message::Table(OdCommand::Commit)) {
            Ok(()) => {
                if pending.is_some() {
                    self.book.set_restage(&id, None);
                }
                Ok(())
            }
            Err(e) => {
                if pending.is_none() {
                    self.book.set_restage(&id, Some(super::restage(before)));
                }
                Err(e)
            }
        }
    }

    /// Puts `auto` back once the table is at stock, if Candela set `manual`
    /// (in this boot, whichever backend or run of Candela it was) and the level
    /// still reads `manual`; a level someone else chose since is left alone.
    fn level_back_at_stock(&mut self, i: usize) {
        let id = self.cards[i].id.clone();
        if !self.book.manual(&id) {
            return;
        }
        if read(&self.cards[i].dev.join(LEVEL_FILE)).as_deref() != Some("manual") {
            self.book.set_manual(&id, false);
            return;
        }
        let Some(t) = self.table(i) else { return };
        let (stock, mem) = self.stocks(&id, Some(&t));
        let at_stock = t.vddgfx_offset.is_none_or(|v| v == 0.0)
            && t.sclk_offset.is_none_or(|v| v == 0.0)
            && t.sclk.is_none_or(|(_, hi)| Some(hi) == stock)
            && (!memory_writable(&t) || t.mclk == mem);
        if at_stock && self.send(i, Message::LevelAuto).is_ok() {
            self.book.set_manual(&id, false);
        }
    }

    fn reading(&self, card: &Card) -> GpuReading {
        let table = read(&card.dev.join(OD_FILE)).map(|t| parse(&t));
        let (stock, mem) = self.stocks(&card.id, table.as_ref());
        let c = controls(table.as_ref(), stock, mem);
        let (voltage, max_clock, offset) = (c.voltage, c.max_clock, c.offset);
        let mut notes = vec![
            "The voltage is an offset from the card's own curve; 0 is stock, lower is an undervolt.".to_string(),
        ];
        if max_clock.range().is_some() || c.memory.range().is_some() {
            notes.push(
                "The kernel states no stock highest clock: the one read first in this boot of the PC counts as stock, until AMD's reset (factory reset) shows the kernel's own."
                    .to_string(),
            );
        }
        GpuReading {
            id: card.id.clone(),
            vendor: Vendor::Amd,
            backend: "amdgpu",
            name: card.name.clone(),
            driver_version: read(Path::new("/proc/sys/kernel/osrelease")).map(|v| format!("Linux {v}")),
            experimental: true,
            live: live(&card.dev),
            power_limit: Control::unsupported(
                Unit::Watt,
                "Candela doesn't change AMD power limits on Linux",
            ),
            core_offset: offset,
            mem_offset: c.memory,
            extra: vec![(Setting::Voltage, voltage), (Setting::CoreClockMax, max_clock)],
            writes_need_admin: true,
            factory_reset: table.as_ref().is_some_and(|t| !odd_form(t)),
            notes,
            pci: card.pci,
            memory: MemoryFacts {
                vram_mb: read_num(&card.dev.join("mem_info_vram_total")).map(|b| b / 1_048_576.0),
                pci_id: card.pci.map(|p| (p.vendor, p.device_id)),
                ..MemoryFacts::default()
            },
            bases: crate::model::CardBases::default(),
        }
    }
}

/// The live values from the card's hwmon folder and the busy counter.
fn live(dev: &Path) -> Live {
    let mut l = Live {
        load_pct: read_num(&dev.join("gpu_busy_percent")),
        vram_used_mb: read_num(&dev.join("mem_info_vram_used")).map(|b| b / 1_048_576.0),
        vram_total_mb: read_num(&dev.join("mem_info_vram_total")).map(|b| b / 1_048_576.0),
        ..Live::default()
    };
    let Some(h) = fs::read_dir(dev.join("hwmon")).ok().and_then(|d| d.flatten().map(|e| e.path()).next()) else {
        return l;
    };
    // A resting card may read 0 MHz and 0 mV: not read, not a clock of 0.
    l.core_clock_mhz = read_num(&h.join("freq1_input")).map(|hz| hz / 1e6).filter(|mhz| *mhz > 0.0);
    l.mem_clock_mhz = read_num(&h.join("freq2_input")).map(|hz| hz / 1e6).filter(|mhz| *mhz > 0.0);
    l.core_voltage_mv = read_num(&h.join("in0_input")).filter(|mv| *mv > 0.0);
    l.power_w = read_num(&h.join("power1_average"))
        .or_else(|| read_num(&h.join("power1_input")))
        .map(|uw| uw / 1e6);
    l.power_limit_w = read_num(&h.join("power1_cap")).filter(|uw| *uw > 0.0).map(|uw| uw / 1e6);
    l.fan_rpm = read_num(&h.join("fan1_input"));
    for i in 1..=8 {
        let Some(t) = read_num(&h.join(format!("temp{i}_input"))).map(|m| m / 1000.0) else {
            continue;
        };
        match read(&h.join(format!("temp{i}_label"))).unwrap_or_default().as_str() {
            "junction" => l.hotspot_c = Some(t),
            "mem" => l.vram_temp_c = Some(t),
            _ if l.temp_c.is_none() => l.temp_c = Some(t),
            _ => {}
        }
    }
    l
}

impl GpuBackend for AmdOdBackend {
    fn name(&self) -> &'static str {
        "amdgpu"
    }

    fn read(&mut self) -> Vec<GpuReading> {
        self.cards.iter().map(|c| self.reading(c)).collect()
    }

    fn write(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError> {
        let i = self.card(id)?;
        let table = self.table(i).ok_or_else(|| WriteError::Unsupported(super::NO_OVERDRIVE.to_string()))?;
        if odd_form(&table) {
            return Err(WriteError::Unsupported(super::ODD_FORM.to_string()));
        }
        if !value.is_finite() || value.fract() != 0.0 {
            return Err(WriteError::Failed(format!("{value} isn't a whole number")));
        }
        // Only what the description allows ([`permitted`]): never a positive
        // voltage offset (description 11, for every goal); clocks only within
        // the range the kernel prints (11.1). Raising a clock is the "Faster"
        // goal's alone, which the guard and the card's range check on top.
        let (_, mem) = self.stocks(&self.cards[i].id, Some(&table));
        let c = match setting {
            Setting::Voltage if value <= 0.0 => Some(OdCommand::VoltOffset(value as i32)),
            Setting::CoreClockMax if value > 0.0 => Some(OdCommand::MaxClock(value as u32)),
            Setting::CoreOffset => Some(OdCommand::ClockOffset(value as i32)),
            Setting::MemOffset => mem.map(|m| m + value).filter(|v| *v > 0.0).map(|v| OdCommand::MemMaxClock(v as u32)),
            _ => None,
        };
        let Some(c) = c.filter(|c| permitted(&table, *c)) else {
            return Err(WriteError::Unsupported(format!(
                "Candela doesn't set the {} to {value} through the overdrive table",
                setting.label()
            )));
        };
        let first = self.command(i, c, &table);
        let out = match first {
            Err(WriteError::Failed(_))
                if !self.book.manual(&self.cards[i].id)
                    && read(&self.cards[i].dev.join(LEVEL_FILE)).as_deref() == Some("auto") =>
            {
                // Description 3.3: set manual, try once more.
                self.send(i, Message::LevelManual)?;
                self.book.set_manual(&self.cards[i].id, true);
                self.command(i, c, &table)
            }
            other => other,
        };
        self.level_back_at_stock(i);
        out
    }

    fn factory_reset(&mut self, id: &str) -> Result<(), WriteError> {
        let i = self.card(id)?;
        if self.table(i).is_some_and(|t| odd_form(&t)) {
            return Err(WriteError::Unsupported(super::ODD_FORM.to_string()));
        }
        // G13: `r` then `c`, which both generations take (description 4.4).
        self.send(i, Message::TableReset)?;
        self.send(i, Message::Table(OdCommand::Commit))?;
        let card = self.cards[i].id.clone();
        // Nothing staged is left: `r` reset the table.
        self.book.set_restage(&card, None);
        // The table right after the reset has the kernel's own stock
        // (description 10): it replaces what was read first.
        if let Some(t) = self.table(i) {
            if let Some((_, hi)) = t.sclk {
                self.book.offer(&card, Clock::Core, hi, Source::Reset);
            }
            if let Some(m) = t.mclk {
                self.book.offer(&card, Clock::Memory, m, Source::Reset);
            }
        }
        self.level_back_at_stock(i);
        Ok(())
    }

    /// A record's stock wins over the first reading, not over the table read
    /// after AMD's reset ([`Book::offer`]).
    fn known_stock(&mut self, stock: &crate::guard::Stock) {
        note_stock(&self.book, stock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::amd_sysfs::FakeAmdCard;

    const ID: &str = FakeAmdCard::ID;

    /// A card and a backend on it, with a book of its own in memory.
    fn setup(tag: &str) -> (AmdOdBackend, FakeAmdCard) {
        let card = FakeAmdCard::new(tag);
        let b = card.open(Arc::new(Book::at(None, None)));
        (b, card)
    }

    fn range(b: &mut AmdOdBackend, s: Setting) -> crate::model::Range {
        let g = b.read().remove(0);
        if s == Setting::MemOffset {
            return g.mem_offset.range().unwrap().clone();
        }
        g.control(s).unwrap().range().unwrap().clone()
    }

    #[test]
    fn reads_and_writes_the_golden_commands() {
        let (mut b, card) = setup("golden");
        let r = b.read();
        assert_eq!(r.len(), 1, "the NVIDIA card is left out");
        let g = &r[0];
        assert_eq!((g.id.as_str(), g.backend, g.experimental, g.writes_need_admin), (ID, "amdgpu", true, true));
        assert_eq!(g.pci.unwrap().bus, 3);
        assert_eq!((g.live.core_voltage_mv, g.live.hotspot_c, g.live.load_pct), (Some(812.0), Some(71.0), Some(12.0)));
        let v = g.control(Setting::Voltage).unwrap().range().unwrap();
        assert_eq!((v.current, v.min, v.max), (0.0, -450.0, 0.0));
        assert!(g.power_limit.range().is_none() && g.core_offset.range().is_none());
        // The memory as an offset from its stock maximum (1219 MHz).
        let m = g.mem_offset.range().unwrap();
        assert_eq!((m.current, m.min, m.max), (0.0, 97.0 - 1219.0, 1500.0 - 1219.0));
        // G10, G11, G13, each with its commit, byte for byte.
        b.write(&g.id, Setting::Voltage, -50.0).unwrap();
        // G14: the read-back.
        assert_eq!(range(&mut b, Setting::Voltage).current, -50.0);
        b.write(&g.id, Setting::CoreClockMax, 2400.0).unwrap();
        b.factory_reset(&g.id).unwrap();
        let sent = card.sent();
        let bytes: Vec<&[u8]> = sent.iter().map(|t| t.as_bytes()).collect();
        assert_eq!(
            bytes,
            [
                &[0x76, 0x6F, 0x20, 0x2D, 0x35, 0x30, 0x0A][..],
                &[0x63, 0x0A],
                &[0x73, 0x20, 0x31, 0x20, 0x32, 0x34, 0x30, 0x30, 0x0A],
                &[0x63, 0x0A],
                &[0x72, 0x0A],
                &[0x63, 0x0A],
            ]
        );
        assert!(card.kernel().sent.iter().all(|(f, _)| f == OD_FILE));
        assert_eq!(range(&mut b, Setting::Voltage).current, 0.0);
    }

    #[test]
    fn a_resting_card_that_reads_0_mhz_can_still_be_tuned() {
        let (mut b, card) = setup("resting");
        let hw = card.root.join("card1/device/hwmon/hwmon3");
        std::fs::write(hw.join("freq1_input"), "0\n").unwrap();
        std::fs::write(hw.join("freq2_input"), "0\n").unwrap();
        std::fs::write(hw.join("in0_input"), "0\n").unwrap();
        let g = b.read().remove(0);
        assert_eq!((g.live.core_clock_mhz, g.live.mem_clock_mhz, g.live.core_voltage_mv), (None, None, None));
        assert_eq!(crate::guard::sane(&g, None), Ok(()));
        std::fs::write(hw.join("freq1_input"), "2400000000\n").unwrap();
        assert_eq!(b.read()[0].live.core_clock_mhz, Some(2400.0));
    }

    /// Everything that can go out is one of these texts: no voltage above
    /// stock, clocks within OD_RANGE (SCLK 500..3000, MCLK 97..1500).
    fn allowed(t: &str) -> bool {
        t == "c\n" || t == "r\n" || t == "manual\n" || t == "auto\n" || {
            let w: Vec<&str> = t.trim_end().split(' ').collect();
            t.ends_with('\n')
                && match w.as_slice() {
                    ["vo", n] => n.parse::<i32>().is_ok_and(|n| n <= 0),
                    ["s", "1", n] => n.parse::<u32>().is_ok_and(|n| (500..=3000).contains(&n)),
                    ["m", "1", n] => n.parse::<u32>().is_ok_and(|n| (97..=1500).contains(&n)),
                    ["s", n] => n.parse::<i32>().is_ok(),
                    _ => false,
                }
        }
    }

    #[test]
    fn never_sends_what_the_description_forbids() {
        let (mut b, card) = setup("forbidden");
        let id = b.read()[0].id.clone();
        // A positive voltage offset (for any goal), clocks beyond the kernel's
        // range, a power limit, fans, an offset this card hasn't: refused before
        // anything goes out.
        for (s, v) in [
            (Setting::Voltage, 10.0),
            (Setting::Voltage, -451.0),
            (Setting::MemOffset, 282.0),
            (Setting::MemOffset, -1219.0),
            (Setting::PowerLimit, 300.0),
            (Setting::FanTarget, 1500.0),
            (Setting::CoreOffset, -100.0),
            (Setting::TdcLimit, 90.0),
            (Setting::Voltage, -10.5),
            (Setting::CoreClockMax, f64::NAN),
            (Setting::CoreClockMax, 3001.0),
            (Setting::CoreClockMax, 499.0),
        ] {
            assert!(b.write(&id, s, v).is_err(), "{s:?} {v}");
        }
        assert!(card.sent().is_empty());
        // Faster's writes (description 11.1): within the range, at stock voltage.
        b.write(&id, Setting::CoreClockMax, 2600.0).unwrap();
        b.write(&id, Setting::MemOffset, 50.0).unwrap();
        b.write(&id, Setting::MemOffset, 281.0).unwrap();
        b.factory_reset(&id).unwrap();
        let sent = card.sent();
        assert_eq!(sent, ["s 1 2600\n", "c\n", "m 1 1269\n", "c\n", "m 1 1500\n", "c\n", "r\n", "c\n"]);
        for t in &sent {
            assert!(allowed(t), "{t:?}");
        }
        for m in [
            Message::Table(OdCommand::VoltOffset(-30)),
            Message::Table(OdCommand::MaxClock(2300)),
            Message::Table(OdCommand::ClockOffset(-100)),
            Message::Table(OdCommand::MemMaxClock(1269)),
            Message::Table(OdCommand::Commit),
            Message::TableReset,
            Message::LevelManual,
            Message::LevelAuto,
        ] {
            let (file, text) = m.file_and_text();
            assert!(allowed(&text) && (file == OD_FILE || file == LEVEL_FILE), "{m:?}");
        }
        // The allow-list's check, which every command (staged again ones
        // too) passes before it goes out.
        let t = parse(&fs::read_to_string(card.root.join("card1/device").join(OD_FILE)).unwrap());
        for (c, ok) in [
            (OdCommand::VoltOffset(1), false),
            (OdCommand::VoltOffset(-451), false),
            (OdCommand::VoltOffset(-450), true),
            (OdCommand::MaxClock(3001), false),
            (OdCommand::MaxClock(3000), true),
            (OdCommand::MemMaxClock(1501), false),
            (OdCommand::ClockOffset(0), false),
        ] {
            assert_eq!(permitted(&t, c), ok, "{c:?}");
        }
    }

    /// The guard on this backend's card: "Efficient" and "Balanced" only lower
    /// (the voltage, the highest clock); "Faster" may raise the core and memory
    /// clocks within the kernel's range, at stock voltage; no goal raises the
    /// voltage.
    #[test]
    fn only_faster_raises_and_no_goal_raises_the_voltage() {
        use crate::guard::{Goal, Guard, Stock};
        let (mut b, _card) = setup("goals");
        let g = b.read().remove(0);
        let stock = Stock::of(&g).unwrap();
        assert_eq!(
            stock.limits.keys().copied().collect::<Vec<_>>(),
            [Setting::Voltage, Setting::CoreClockMax, Setting::MemOffset]
        );
        let st = |v: &[(Setting, f64)]| v.iter().copied().collect::<crate::guard::State>();
        for goal in [Goal::Efficient, Goal::Balanced] {
            let guard = Guard::new(goal, stock.clone());
            assert!(guard.check_state(&st(&[(Setting::Voltage, -50.0), (Setting::CoreClockMax, 2300.0)])).is_ok());
            assert!(guard.check_state(&st(&[(Setting::CoreClockMax, 2445.0)])).is_err(), "{goal:?}");
            assert!(guard.check_state(&st(&[(Setting::MemOffset, 20.0)])).is_err(), "{goal:?}");
        }
        let faster = Guard::new(Goal::Faster, stock.clone());
        assert!(faster.check_state(&st(&[(Setting::CoreClockMax, 2600.0), (Setting::MemOffset, 100.0)])).is_ok());
        assert!(faster.check_state(&st(&[(Setting::CoreClockMax, 3001.0)])).is_err(), "beyond the range");
        assert!(faster.check_state(&st(&[(Setting::MemOffset, 282.0)])).is_err(), "beyond the range");
        assert!(faster.check_state(&st(&[(Setting::Voltage, -50.0)])).is_err(), "Faster keeps stock voltage");
        for goal in Goal::ALL {
            assert!(Guard::new(goal, stock.clone()).check_state(&st(&[(Setting::Voltage, 10.0)])).is_err());
        }
    }

    #[test]
    fn sets_manual_once_when_refused_at_auto_and_puts_auto_back_at_stock() {
        let card = FakeAmdCard::new("level");
        card.set(|k| k.refuse_at_auto = true);
        let mut b = card.open(Arc::new(Book::at(None, None)));
        b.write(ID, Setting::Voltage, -30.0).unwrap();
        b.write(ID, Setting::Voltage, 0.0).unwrap();
        assert_eq!(card.sent(), ["vo -30\n", "manual\n", "vo -30\n", "c\n", "vo 0\n", "c\n", "auto\n"]);
        assert_eq!(card.kernel().level, "auto");
    }

    /// Finding F2: that Candela set `manual` outlives the backend (the service
    /// closes idle drivers and opens them again) and a restart of Candela in
    /// the same boot, so `auto` still goes back at stock.
    #[test]
    fn auto_goes_back_after_a_reopen_and_a_restart() {
        let card = FakeAmdCard::new("level-reopen");
        card.set(|k| k.refuse_at_auto = true);
        let book = card.book("boot-a");
        let mut first = card.open(Arc::clone(&book));
        first.write(ID, Setting::Voltage, -30.0).unwrap();
        drop(first);
        // Reopened with the same book: back to stock puts `auto` back.
        let mut again = card.open(book);
        again.write(ID, Setting::Voltage, 0.0).unwrap();
        assert_eq!(card.sent()[4..], ["vo 0\n", "c\n", "auto\n"]);
        assert_eq!(card.kernel().level, "auto");
        // The same across a restart (a new book read from the file).
        card.clear_sent();
        again.write(ID, Setting::Voltage, -20.0).unwrap();
        assert_eq!(card.sent(), ["vo -20\n", "manual\n", "vo -20\n", "c\n"]);
        drop(again);
        let mut restarted = card.open(card.book("boot-a"));
        restarted.factory_reset(ID).unwrap();
        assert_eq!(card.sent()[4..], ["r\n", "c\n", "auto\n"]);
        // A level someone else chose since is left alone.
        restarted.write(ID, Setting::Voltage, -20.0).unwrap();
        card.set(|k| k.level = "auto");
        card.set(|k| k.refuse_at_auto = false);
        card.clear_sent();
        restarted.write(ID, Setting::Voltage, 0.0).unwrap();
        assert_eq!(card.sent(), ["vo 0\n", "c\n"]);
        // After a reboot the record is gone with the kernel's values.
        card.set(|k| k.level = "manual");
        let mut rebooted = card.open(card.book("boot-b"));
        card.clear_sent();
        rebooted.write(ID, Setting::Voltage, 0.0).unwrap();
        assert_eq!(card.sent(), ["vo 0\n", "c\n"], "no record of this boot: the level isn't Candela's to change");
    }

    /// Finding F1: a value Candela wrote is never taken for stock after a
    /// restart in the same boot (the kernel keeps it until reboot).
    #[test]
    fn a_restart_in_the_same_boot_keeps_the_stock_read_first() {
        let card = FakeAmdCard::new("stock-restart");
        let mut first = card.open(card.book("boot-a"));
        assert_eq!(range(&mut first, Setting::CoreClockMax).default, Some(2430.0));
        // A "Faster" step: 2600 MHz core, 1300 MHz memory.
        first.write(ID, Setting::CoreClockMax, 2600.0).unwrap();
        first.write(ID, Setting::MemOffset, 81.0).unwrap();
        assert_eq!(card.committed(), (0, 2600, 1300));
        drop(first);
        // Candela restarts; the card still has 2600/1300.
        let mut b = card.open(card.book("boot-a"));
        let core = range(&mut b, Setting::CoreClockMax);
        assert_eq!((core.current, core.default), (2600.0, Some(2430.0)));
        let mem = range(&mut b, Setting::MemOffset);
        assert_eq!((mem.current, mem.default), (81.0, Some(0.0)));
        // Plain Reset (the stock values written back) lowers both.
        card.clear_sent();
        b.write(ID, Setting::CoreClockMax, 2430.0).unwrap();
        b.write(ID, Setting::MemOffset, 0.0).unwrap();
        assert_eq!(card.sent(), ["s 1 2430\n", "c\n", "m 1 1219\n", "c\n"]);
        // The other way round: an "Efficient" 2300 applied, then a restart:
        // stock is still 2430, so Reset brings it back.
        b.write(ID, Setting::CoreClockMax, 2300.0).unwrap();
        drop(b);
        let mut b = card.open(card.book("boot-a"));
        assert_eq!(range(&mut b, Setting::CoreClockMax).default, Some(2430.0));
    }

    /// Finding F1 where the book's file is lost (or Candela was updated
    /// mid-boot): the first reading has Candela's own values, and the
    /// tuning's journal, which knows the stock, wins over it.
    #[test]
    fn a_record_of_the_stock_wins_over_the_first_reading() {
        use crate::guard::Stock;
        let card = FakeAmdCard::new("stock-journal");
        let mut first = card.open(card.book("boot-a"));
        let journal = Stock::of(&first.read().remove(0)).unwrap();
        first.write(ID, Setting::CoreClockMax, 2600.0).unwrap();
        first.write(ID, Setting::MemOffset, 81.0).unwrap();
        drop(first);
        // No book of this boot: 2600/1300 read first count as stock.
        let book = Arc::new(Book::at(None, None));
        let mut b = card.open(Arc::clone(&book));
        assert_eq!(range(&mut b, Setting::CoreClockMax).default, Some(2600.0));
        // The journal's stock: 2430, and the memory's 1219 (from its range).
        b.known_stock(&journal);
        let core = range(&mut b, Setting::CoreClockMax);
        assert_eq!((core.current, core.default), (2600.0, Some(2430.0)));
        assert_eq!(range(&mut b, Setting::MemOffset).current, 81.0);
        card.clear_sent();
        b.write(ID, Setting::MemOffset, 0.0).unwrap();
        assert_eq!(card.sent(), ["m 1 1219\n", "c\n"]);
        // A record of another card, or of another vendor, changes nothing.
        let mut other = journal.clone();
        other.card = "nvml:GPU-1".into();
        other.limits.get_mut(&Setting::CoreClockMax).unwrap().stock = 2000.0;
        b.known_stock(&other);
        assert_eq!(range(&mut b, Setting::CoreClockMax).default, Some(2430.0));
    }

    /// AMD's reset (`r`, `c`) shows the kernel's own stock (description 10):
    /// it replaces a first reading that had another value on, and no record
    /// replaces it.
    #[test]
    fn the_reset_shows_the_kernels_stock() {
        use crate::guard::Stock;
        let card = FakeAmdCard::new("stock-reset");
        // Another program (or Candela before an update) left 2300/1250 on.
        card.set(|k| {
            (k.max, k.mem) = (2300, 1250);
            k.pending = (0, 2300, 1250);
        });
        let book = Arc::new(Book::at(None, None));
        let mut b = card.open(Arc::clone(&book));
        let wrong = Stock::of(&b.read().remove(0)).unwrap();
        assert_eq!(range(&mut b, Setting::CoreClockMax).default, Some(2300.0));
        b.factory_reset(ID).unwrap();
        let core = range(&mut b, Setting::CoreClockMax);
        assert_eq!((core.current, core.default), (2430.0, Some(2430.0)));
        let mem = range(&mut b, Setting::MemOffset);
        assert_eq!((mem.current, mem.default, mem.max), (0.0, Some(0.0), 1500.0 - 1219.0));
        b.known_stock(&wrong);
        assert_eq!(range(&mut b, Setting::CoreClockMax).default, Some(2430.0));
        assert_eq!(range(&mut b, Setting::MemOffset).current, 0.0);
    }

    /// Finding F6: the odd RX 7900 XTX form is read, and nothing is written
    /// to it, the reset included.
    #[test]
    fn the_odd_form_gets_no_write() {
        let card = FakeAmdCard::new("odd");
        card.set(|k| k.odd = true);
        let mut b = card.open(Arc::new(Book::at(None, None)));
        let g = b.read().remove(0);
        assert!(!g.factory_reset);
        for s in [Setting::Voltage, Setting::CoreClockMax, Setting::CoreOffset] {
            assert!(
                matches!(g.control(s), Some(Control::Unsupported { reason, .. }) if reason == super::super::ODD_FORM),
                "{s:?}"
            );
        }
        assert!(g.mem_offset.range().is_none());
        for (s, v) in [(Setting::CoreClockMax, 2400.0), (Setting::Voltage, -10.0), (Setting::MemOffset, 0.0)] {
            assert!(matches!(b.write(ID, s, v), Err(WriteError::Unsupported(_))), "{s:?}");
        }
        assert!(matches!(b.factory_reset(ID), Err(WriteError::Unsupported(_))));
        assert!(card.sent().is_empty());
    }

    /// Finding F7: a command the kernel took whose commit failed stays
    /// staged; until a commit goes through, every other value is staged again
    /// first, so the next commit doesn't apply it.
    #[test]
    fn a_failed_commit_leaves_nothing_for_the_next_one() {
        let card = FakeAmdCard::new("commit");
        let mut b = card.open(card.book("boot-a"));
        b.write(ID, Setting::Voltage, -50.0).unwrap();
        card.set(|k| k.refuse_commit = true);
        card.clear_sent();
        // A "Faster" step whose commit fails: 2600 stays staged. The retry
        // under `manual` (3.3) already stages the other values again.
        assert!(b.write(ID, Setting::CoreClockMax, 2600.0).is_err());
        assert_eq!(card.sent(), ["s 1 2600\n", "c\n", "manual\n", "vo -50\n", "m 1 1219\n", "s 1 2600\n", "c\n"]);
        assert_eq!((card.committed().1, card.kernel().pending.1), (2430, 2600));
        assert!(card.book("boot-a").restage(ID).is_some(), "kept on disk for a restart");
        card.set(|k| k.refuse_commit = false);
        drop(b);
        // The restore (after a restart in the same boot) puts the voltage
        // back: the clock is staged again at what it was, not committed at 2600.
        let mut b = card.open(card.book("boot-a"));
        card.clear_sent();
        b.write(ID, Setting::Voltage, 0.0).unwrap();
        // The failed commit at `auto` had Candela set `manual` (3.3): back at
        // stock, `auto` goes back.
        assert_eq!(card.sent(), ["s 1 2430\n", "m 1 1219\n", "vo 0\n", "c\n", "auto\n"]);
        assert_eq!(card.committed(), (0, 2430, 1219));
        for t in card.sent() {
            assert!(allowed(&t), "{t:?}");
        }
        // Committed: the next command goes alone again.
        card.clear_sent();
        b.write(ID, Setting::Voltage, -10.0).unwrap();
        assert_eq!(card.sent(), ["vo -10\n", "c\n"]);
        assert!(card.book("boot-a").restage(ID).is_none(), "the record on disk is gone too");
    }

    fn admin() -> crate::model::Context {
        crate::model::Context { elevated: Some(true), experimental: true, demo: false }
    }

    /// The service on one fake card; every opening of the drivers makes a new
    /// backend on it with the book `book` gives (the same one: the process's;
    /// a new one: a restart of Candela).
    fn service(card: &Arc<FakeAmdCard>, book: impl Fn() -> Arc<Book> + Send + Sync + 'static) -> Arc<crate::Service> {
        let card = Arc::clone(card);
        let opener: crate::Opener = Box::new(move |_| crate::Opened {
            backends: vec![Box::new(card.open(book()))],
            notes: Vec::new(),
        });
        crate::Service::with_timings(opener, std::time::Duration::ZERO, std::time::Duration::ZERO)
    }

    /// Finding F2 through the service: it closes idle drivers and opens new
    /// ones, and the plain Reset still puts `auto` back.
    #[test]
    fn the_service_puts_auto_back_after_closing_idle_drivers() {
        let card = Arc::new(FakeAmdCard::new("svc-level"));
        card.set(|k| k.refuse_at_auto = true);
        let book = Arc::new(Book::at(None, None));
        let svc = service(&card, move || Arc::clone(&book));
        let values = crate::Values { voltage_mv: Some(-30.0), ..crate::Values::default() };
        svc.change(ID, &values, admin()).unwrap();
        assert_eq!(card.kernel().level, "manual");
        assert!(svc.close_if_idle() && !svc.is_open());
        svc.reset(ID, false, admin()).unwrap();
        assert!(svc.times_opened() >= 2, "the drivers were opened again");
        assert_eq!(card.sent()[4..], ["vo 0\n", "c\n", "auto\n"]);
        assert_eq!(card.kernel().level, "auto");
    }

    /// Finding F1 through the service: Candela restarts in the same boot
    /// with its book lost, the card still has a "Faster" step on, and the
    /// crash journal's stock puts both clocks back (the memory's too, which
    /// as an offset from the wrong stock would read 0 and be left at 1300).
    #[test]
    fn a_restore_with_the_journals_stock_puts_both_clocks_back() {
        use crate::guard::{Goal, Guard, Stock};
        let card = Arc::new(FakeAmdCard::new("svc-journal"));
        let mut first = card.open(card.book("boot-a"));
        let journal = Stock::of(&first.read().remove(0)).unwrap();
        first.write(ID, Setting::CoreClockMax, 2600.0).unwrap();
        first.write(ID, Setting::MemOffset, 81.0).unwrap();
        drop(first);
        card.clear_sent();
        let svc = service(&card, || Arc::new(Book::at(None, None)));
        let hold = svc.hold(ID, admin()).unwrap();
        let back = svc.guarded_restore(&hold, admin(), &Guard::new(Goal::Faster, journal.clone())).unwrap();
        assert_eq!(card.sent(), ["m 1 1219\n", "c\n", "s 1 2430\n", "c\n"]);
        assert_eq!(card.committed(), (0, 2430, 1219));
        assert_eq!(Guard::new(Goal::Faster, journal.clone()).state_of(&back), journal.state());
    }

    #[test]
    fn only_this_file_writes() {
        // The one writer: `write_file`, called only through `send`.
        let src = include_str!("backend.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        assert_eq!(code.matches("(self.send)(").count(), 1);
        assert_eq!(code.matches(".write(").count(), 2, "the open for writing and the write");
        assert_eq!(code.matches("write_file").count(), 2, "its definition and the real sender");
        assert!(!code.contains("fs::write") && !code.contains("write_all"));
    }
}
