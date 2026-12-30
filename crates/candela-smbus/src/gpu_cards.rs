//! The graphics cards Candela lights over their I²C port: which driver has which
//! card, and how its port is opened. Both platforms' detection goes through here.
//!
//! The drivers' lists name a card by its maker and its GPU, the GPU as the public PCI
//! ID list (pci-ids.ucw.cz) calls it, not by its product name: which product an id
//! is was only ever known from another project's list. Only the cards Candela knows
//! itself (it has a drawing or the sensors of) say more: ASUS's ROG Astral and its TUF
//! Radeon RX 7900 XTX. So one name often stands for several cards, which differ in
//! their ids.

use crate::bus::{Bus, SharedBus};
use crate::card_light::{ANY_GPU, Card};
use crate::pci::PciIds;
use crate::ports::Locked;
use crate::sysmutex::SystemMutex;
use crate::{
    SmbusSettings, asrock_gpu, asus_aura_gpu, colorful_gpu, conflicts, ene, evga_gpu, galax_gpu, gigabyte_gpu, msi_gpu, nvapi, palit_gpu, pny_gpu,
    powercolor_gpu, sapphire_gpu, zotac_gpu,
};
use candela_core::Device;

/// A driver of graphics cards over their I²C port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuDriver {
    Ene,
    AsusAura,
    Gigabyte,
    Evga,
    Galax,
    Palit,
    Asrock,
    Pny,
    Msi,
    Colorful,
    Zotac,
    PowerColor,
    Sapphire,
}

/// A card of a driver's list, for the hardware list: once for all with its name and GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListedCard {
    pub name: &'static str,
    /// PCI vendor and device id of the GPU; no device id for a card known by its
    /// maker's ids alone.
    pub vendor: u16,
    pub device: Option<u16>,
    /// Another card of this name is driven, this one isn't.
    pub others_driven: bool,
}

impl ListedCard {
    /// Its name in the hardware list, which says so where only some cards of the name
    /// are left alone.
    pub fn listed_name(&self) -> String {
        if self.others_driven { format!("{} (some models)", self.name) } else { self.name.to_string() }
    }
}

/// `cards` with each name and GPU once, in their order.
fn once(cards: impl Iterator<Item = (&'static str, u16, u16)>) -> Vec<ListedCard> {
    let mut all: Vec<ListedCard> = Vec::new();
    for (name, vendor, device) in cards {
        let card = ListedCard { name, vendor, device: Some(device).filter(|&d| d != ANY_GPU), others_driven: false };
        if !all.contains(&card) {
            all.push(card);
        }
    }
    all
}

impl GpuDriver {
    pub const ALL: [GpuDriver; 13] = [
        GpuDriver::Ene,
        GpuDriver::AsusAura,
        GpuDriver::Gigabyte,
        GpuDriver::Evga,
        GpuDriver::Galax,
        GpuDriver::Palit,
        GpuDriver::Asrock,
        GpuDriver::Pny,
        GpuDriver::Msi,
        GpuDriver::Colorful,
        GpuDriver::Zotac,
        GpuDriver::PowerColor,
        GpuDriver::Sapphire,
    ];

    /// Its driver name, as in device ids and `disabled_drivers`.
    pub fn id(self) -> &'static str {
        match self {
            GpuDriver::Ene => ene::DRIVER,
            GpuDriver::AsusAura => asus_aura_gpu::DRIVER,
            GpuDriver::Gigabyte => gigabyte_gpu::DRIVER,
            GpuDriver::Evga => evga_gpu::DRIVER,
            GpuDriver::Galax => galax_gpu::DRIVER,
            GpuDriver::Palit => palit_gpu::DRIVER,
            GpuDriver::Asrock => asrock_gpu::DRIVER,
            GpuDriver::Pny => pny_gpu::DRIVER,
            GpuDriver::Msi => msi_gpu::DRIVER,
            GpuDriver::Colorful => colorful_gpu::DRIVER,
            GpuDriver::Zotac => zotac_gpu::DRIVER,
            GpuDriver::PowerColor => powercolor_gpu::DRIVER,
            GpuDriver::Sapphire => sapphire_gpu::DRIVER,
        }
    }

    /// Whose cards it drives, for notes.
    pub fn maker(self) -> &'static str {
        match self {
            GpuDriver::Ene => "ASUS",
            GpuDriver::AsusAura => "ASUS",
            GpuDriver::Gigabyte => "Gigabyte",
            GpuDriver::Evga => "EVGA",
            GpuDriver::Galax => "Galax",
            GpuDriver::Palit => "Palit/Gainward",
            GpuDriver::Asrock => "ASRock",
            GpuDriver::Pny => "PNY",
            GpuDriver::Msi => "MSI",
            GpuDriver::Colorful => "Colorful",
            GpuDriver::Zotac => "Zotac",
            GpuDriver::PowerColor => "PowerColor",
            GpuDriver::Sapphire => "Sapphire",
        }
    }

    /// The programs among `running` that write to its cards too.
    pub fn clash(self, running: &[String]) -> Vec<&'static str> {
        match self {
            GpuDriver::Ene => conflicts::find(running, conflicts::GPU_CONFLICTS),
            GpuDriver::AsusAura => conflicts::asus_gpu_clash(running),
            GpuDriver::Gigabyte => conflicts::gigabyte_gpu_clash(running),
            GpuDriver::Evga => conflicts::evga_gpu_clash(running),
            GpuDriver::Galax => conflicts::galax_gpu_clash(running),
            GpuDriver::Palit => conflicts::palit_gpu_clash(running),
            GpuDriver::Asrock => conflicts::asrock_gpu_clash(running),
            GpuDriver::Pny => conflicts::pny_gpu_clash(running),
            GpuDriver::Msi => conflicts::msi_gpu_clash(running),
            GpuDriver::Colorful => conflicts::colorful_gpu_clash(running),
            GpuDriver::Zotac => conflicts::zotac_gpu_clash(running),
            GpuDriver::PowerColor => conflicts::powercolor_gpu_clash(running),
            GpuDriver::Sapphire => conflicts::sapphire_gpu_clash(running),
        }
    }

    /// Its list, for the drivers whose lists are [`Card`]s.
    fn list(self) -> &'static [Card] {
        match self {
            GpuDriver::Ene | GpuDriver::Gigabyte => &[],
            GpuDriver::AsusAura => asus_aura_gpu::SUPPORTED,
            GpuDriver::Asrock => asrock_gpu::SUPPORTED,
            GpuDriver::Galax => galax_gpu::SUPPORTED,
            GpuDriver::Palit => palit_gpu::SUPPORTED,
            GpuDriver::Evga => evga_gpu::SUPPORTED,
            GpuDriver::Pny => pny_gpu::SUPPORTED,
            GpuDriver::Msi => msi_gpu::SUPPORTED,
            GpuDriver::Colorful => colorful_gpu::SUPPORTED,
            GpuDriver::Zotac => zotac_gpu::SUPPORTED,
            GpuDriver::PowerColor => powercolor_gpu::SUPPORTED,
            GpuDriver::Sapphire => sapphire_gpu::SUPPORTED,
        }
    }

    /// The lists of its older families, for the drivers whose families have lists of
    /// their own next to [`GpuDriver::list`] (wave 2).
    fn older(self) -> &'static [&'static [Card]] {
        match self {
            GpuDriver::Evga => evga_gpu::OLDER,
            GpuDriver::Palit => palit_gpu::OLDER,
            GpuDriver::Galax => galax_gpu::OLDER,
            _ => &[],
        }
    }

    /// Every card of its lists.
    fn every(self) -> impl Iterator<Item = &'static Card> {
        self.list().iter().chain(self.older().iter().flat_map(|&list| list))
    }

    /// Every card it drives.
    pub fn cards(self) -> Vec<ListedCard> {
        let every = self.every();
        match self {
            GpuDriver::Ene => once(ene::SUPPORTED_GPUS.iter().map(|c| (c.name, c.vendor, c.device))),
            GpuDriver::Gigabyte => once(gigabyte_gpu::SUPPORTED.iter().map(|c| (c.name, c.vendor, c.device))),
            // Zotac's RTX 50 cards are found and named, and get nothing. So are EVGA's
            // RTX 20 Black cards and Sapphire's RX 5000 to RX 9000.
            GpuDriver::Zotac => once(every.filter(|c| zotac_gpu::drives(c)).map(|c| (c.name, c.vendor, c.device))),
            GpuDriver::Evga => once(every.filter(|c| evga_gpu::drives(c)).map(|c| (c.name, c.vendor, c.device))),
            GpuDriver::Sapphire => once(every.filter(|c| sapphire_gpu::drives(c)).map(|c| (c.name, c.vendor, c.device))),
            _ => once(every.map(|c| (c.name, c.vendor, c.device))),
        }
    }

    /// Every card of its lists that it names when it finds one and sends nothing at
    /// all, for the hardware list: Gigabyte's cards left alone, Zotac's RTX 50, EVGA's
    /// RTX 20 Black and Sapphire's RX 5000 to RX 9000 cards.
    pub fn not_driven(self) -> Vec<ListedCard> {
        let every = self.every();
        let mut alone = match self {
            GpuDriver::Gigabyte => once(gigabyte_gpu::cards::LEFT_ALONE.iter().map(|c| (c.name, c.vendor, c.device))),
            GpuDriver::Zotac => once(every.filter(|c| !zotac_gpu::drives(c)).map(|c| (c.name, c.vendor, c.device))),
            GpuDriver::Evga => once(every.filter(|c| !evga_gpu::drives(c)).map(|c| (c.name, c.vendor, c.device))),
            GpuDriver::Sapphire => once(every.filter(|c| !sapphire_gpu::drives(c)).map(|c| (c.name, c.vendor, c.device))),
            _ => Vec::new(),
        };
        let driven = self.cards();
        for card in &mut alone {
            card.others_driven = driven.iter().any(|d| d.name == card.name);
        }
        alone
    }

    /// Whether it drives any card with a GPU of this PCI vendor.
    pub fn drives(self, vendor: u16) -> bool {
        self.cards().iter().any(|c| c.vendor == vendor)
    }

    fn find(self, ids: &PciIds) -> Option<KnownCard> {
        match self {
            GpuDriver::Ene => ene::find_gpu(ids).map(KnownCard::Ene),
            GpuDriver::Gigabyte => gigabyte_gpu::find_card(ids).map(KnownCard::Gigabyte),
            _ => self.every().find(|c| c.is(ids)).map(|c| KnownCard::Listed(self, c)),
        }
    }

    /// Whether `ids` is a card of its maker with a GPU it could drive, for the note
    /// naming cards that aren't in its list.
    pub(crate) fn is_makers(self, ids: &PciIds) -> bool {
        match self {
            GpuDriver::Ene => ene::is_asus_gpu(ids),
            GpuDriver::AsusAura => ene::is_asus_gpu(ids),
            GpuDriver::Gigabyte => gigabyte_gpu::is_gigabyte_card(ids),
            GpuDriver::Evga => evga_gpu::is_evga_card(ids),
            // Its cards carry NVIDIA's own subsystem ids, as the Founders Edition does.
            GpuDriver::Galax => false,
            GpuDriver::Palit => palit_gpu::is_palit_card(ids),
            GpuDriver::Asrock => asrock_gpu::is_asrock_card(ids),
            GpuDriver::Pny => pny_gpu::is_pny_card(ids),
            GpuDriver::Msi => msi_gpu::is_msi_card(ids),
            GpuDriver::Colorful => colorful_gpu::is_colorful_card(ids),
            GpuDriver::Zotac => zotac_gpu::is_zotac_card(ids),
            GpuDriver::PowerColor => powercolor_gpu::is_powercolor_card(ids),
            GpuDriver::Sapphire => sapphire_gpu::is_sapphire_card(ids),
        }
    }
}

/// The I²C graphics card drivers, each on or off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuDrivers(u16);

impl GpuDrivers {
    /// Those `on` says are on.
    pub fn new(on: impl Fn(GpuDriver) -> bool) -> Self {
        Self(GpuDriver::ALL.into_iter().filter(|&d| on(d)).fold(0, |set, d| set | 1 << d as u16))
    }

    #[cfg(test)]
    pub fn of(on: &[GpuDriver]) -> Self {
        Self::new(|d| on.contains(&d))
    }

    pub fn without(self, driver: GpuDriver) -> Self {
        Self(self.0 & !(1 << driver as u16))
    }

    pub fn has(self, driver: GpuDriver) -> bool {
        self.0 & 1 << driver as u16 != 0
    }

    pub fn any(self) -> bool {
        self.0 != 0
    }

    pub fn iter(self) -> impl Iterator<Item = GpuDriver> {
        GpuDriver::ALL.into_iter().filter(move |&d| self.has(d))
    }

    /// Whether one that is on drives cards with a GPU of this PCI vendor.
    pub fn drive(self, vendor: u16) -> bool {
        self.iter().any(|d| d.drives(vendor))
    }

    /// The card with these PCI ids, if a driver that is on has it.
    pub fn find(self, ids: &PciIds) -> Option<KnownCard> {
        self.iter().find_map(|d| d.find(ids))
    }
}

/// A card one of the drivers has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KnownCard {
    Ene(&'static ene::AsusGpu),
    Gigabyte(&'static gigabyte_gpu::GigabyteCard),
    /// Of the driver's [`GpuDriver::list`].
    Listed(GpuDriver, &'static Card),
}

impl KnownCard {
    pub fn name(self) -> &'static str {
        match self {
            KnownCard::Ene(c) => c.name,
            KnownCard::Gigabyte(c) => c.name,
            KnownCard::Listed(_, c) => c.name,
        }
    }

    pub fn driver(self) -> GpuDriver {
        match self {
            KnownCard::Ene(_) => GpuDriver::Ene,
            KnownCard::Gigabyte(_) => GpuDriver::Gigabyte,
            KnownCard::Listed(driver, _) => driver,
        }
    }

    /// Whether cards of other makers carry its PCI ids too (the GPU's own, twice), so
    /// that only the controller's answer says whether it is its driver's.
    pub fn shares_ids(self) -> bool {
        matches!(self, KnownCard::Listed(_, c) if (c.subsystem_vendor, c.subsystem) == (c.vendor, c.device))
    }

    /// The only addresses on the card's port its driver may reach.
    pub fn addresses(self) -> Vec<u8> {
        match self {
            KnownCard::Ene(_) => vec![ene::GPU_ADDRESS],
            KnownCard::Gigabyte(c) => c.controllers(cfg!(windows)).into_iter().map(|(addr, _)| addr).collect(),
            // An EVGA card with three chips, and the listed ones that get nothing.
            KnownCard::Listed(GpuDriver::Evga, c) => evga_gpu::addresses(c),
            KnownCard::Listed(GpuDriver::Sapphire, c) => sapphire_gpu::addresses(c),
            KnownCard::Listed(_, c) => vec![c.address],
        }
    }

    /// Whether the card is opened on Linux only while NVIDIA's own driver has it, as
    /// one public driver asks for EVGA's GeForce GTX 10 cards (item 85).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn needs_nvidias_driver(self) -> bool {
        matches!(self, KnownCard::Listed(GpuDriver::Evga, c) if evga_gpu::needs_nvidias_driver(c))
    }

    /// The speed asked of NVAPI. Gigabyte's own software runs the one-colour
    /// controller at 0x62 and the five-zone ones at 100 kHz (docs/protocols/gpu-lighting.md,
    /// sections 3 and 4); everything else uses the port's own speed. Zotac's and PNY's
    /// programs ask for 100 kHz too, but OpenRGB leaves their cards at the driver's
    /// default, and so does Candela since the third check (item 64). MSI's and
    /// Colorful's programs ask for speeds whose NVAPI values Candela doesn't know
    /// (question 29 there).
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn nvapi_speed(self) -> u32 {
        match self {
            KnownCard::Gigabyte(c)
                if c.protocol == gigabyte_gpu::Protocol::FiveZones
                    || (c.protocol == gigabyte_gpu::Protocol::OneColour && c.addresses == [gigabyte_gpu::ONE_WRITE]) =>
            {
                nvapi::I2C_SPEED_100KHZ
            }
            _ => nvapi::I2C_SPEED_DEFAULT,
        }
    }

    /// `bus` with its port's lock and the mutex other programs share, held for each
    /// whole command: most makers' commands are several transactions.
    pub fn locked<B: Bus + 'static>(self, bus: B, port: &str, mutex: Option<Box<dyn SystemMutex>>) -> Box<dyn Bus> {
        Box::new(Locked::for_sequences(bus, port).sharing(mutex))
    }

    /// Identifies the card's controller and opens it. `Err` is a note for the user.
    pub fn open(
        self,
        bus: SharedBus,
        key: String,
        location: String,
        settings: &SmbusSettings,
    ) -> Result<Box<dyn Device>, String> {
        match self {
            KnownCard::Ene(model) => {
                let card = ene::GpuCard {
                    model,
                    key,
                    location,
                };
                let dev = ene::open(bus, &card, &settings.trusted_ene_versions)?;
                Ok(Box::new(dev))
            }
            KnownCard::Gigabyte(card) => {
                let dev = gigabyte_gpu::open(&bus, card, &key, &location)?;
                Ok(Box::new(dev))
            }
            KnownCard::Listed(driver, card) => {
                let open = match driver {
                    GpuDriver::Ene | GpuDriver::Gigabyte => return Err(format!("{}: not opened", card.name)),
                    GpuDriver::AsusAura => asus_aura_gpu::open,
                    GpuDriver::Asrock => asrock_gpu::open,
                    GpuDriver::Galax => galax_gpu::open,
                    GpuDriver::Palit => palit_gpu::open,
                    GpuDriver::Evga => evga_gpu::open,
                    GpuDriver::Pny => pny_gpu::open,
                    GpuDriver::Msi => msi_gpu::open,
                    GpuDriver::Colorful => colorful_gpu::open,
                    GpuDriver::Zotac => zotac_gpu::open,
                    GpuDriver::PowerColor => powercolor_gpu::open,
                    GpuDriver::Sapphire => sapphire_gpu::open,
                };
                Ok(Box::new(open(&bus, card, &key, &location)?))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card is in one driver's lists only, once, and opened by that driver at its
    /// own address. Since wave 2 the older families' lists count too, an EVGA GTX 10
    /// high end card reaches its three chips' addresses, and a card that is listed and
    /// gets nothing (EVGA's RTX 20 Black, Sapphire's RX 5000 to 9000) reaches none.
    /// Which those are is written here, not taken from the drivers' `drives`, so that
    /// one that wrongly says false fails this: every card of the other lists, E4, P2
    /// and K2 among them, reaches its own address.
    #[test]
    fn every_card_has_one_driver() {
        let all = GpuDrivers::new(|_| true);
        let mut seen = Vec::new();
        let mut undriven = Vec::new();
        for driver in GpuDriver::ALL {
            assert_eq!(GpuDrivers::of(&[driver]).iter().collect::<Vec<_>>(), [driver]);
            assert!(!driver.cards().is_empty(), "{driver:?}");
            for c in driver.every() {
                let ids = PciIds {
                    vendor: c.vendor,
                    device: c.device,
                    subsystem_vendor: c.subsystem_vendor,
                    subsystem_device: c.subsystem,
                };
                assert_eq!(all.find(&ids), Some(KnownCard::Listed(driver, c)), "{}", c.name);
                let reach = all.find(&ids).unwrap().addresses();
                let black = evga_gpu::RTX_20.contains(c) && [0x2281, 0x2081, 0x2082, 0x2071].contains(&c.subsystem);
                let newer_sapphire = driver == GpuDriver::Sapphire && c.address == 0x28;
                if evga_gpu::GTX_10_HIGH_END.contains(c) {
                    assert_eq!(reach, [0x4A, 0x2A, 0x4F], "{}", c.name);
                } else if black || newer_sapphire {
                    assert_eq!(reach, [0u8; 0], "{}", c.name);
                    undriven.push(c.name);
                } else {
                    assert_eq!(reach, [c.address], "{}", c.name);
                }
                for other in GpuDriver::ALL.into_iter().filter(|&o| o != driver) {
                    assert_eq!(other.find(&ids), None, "{}", c.name);
                }
                assert!(!seen.contains(&ids), "{} twice", c.name);
                seen.push(ids);
            }
        }
        // The four Black cards and the 29 newer Sapphires, and no other.
        assert_eq!(undriven.len(), 4 + 29, "{undriven:?}");
    }

    /// Until the third check PNY's and Zotac's cards got 100 kHz, as their makers'
    /// programs ask; now none of the listed ones gets another speed than the driver's
    /// default, as from OpenRGB (item 64).
    #[test]
    fn no_card_of_the_listed_ones_gets_its_makers_speed() {
        for driver in GpuDriver::ALL {
            let speed = nvapi::I2C_SPEED_DEFAULT;
            assert!(driver.every().all(|c| KnownCard::Listed(driver, c).nvapi_speed() == speed), "{driver:?}");
        }
    }

    /// Wave 2: the older families are found and in the hardware list; the cards that
    /// get nothing are found, so that the user learns why, and aren't in it. Only EVGA's
    /// GTX 10 cards ask for NVIDIA's own driver on Linux.
    #[test]
    fn the_older_families_are_found_and_listed() {
        let all = GpuDrivers::new(|_| true);
        let known = |c: &Card| {
            let ids = PciIds {
                vendor: c.vendor,
                device: c.device,
                subsystem_vendor: c.subsystem_vendor,
                subsystem_device: c.subsystem,
            };
            all.find(&ids)
        };
        // By its addresses too: a card that gets nothing may share its name with one driven.
        let in_list = |driver: GpuDriver, c: &Card| {
            driver.cards().iter().any(|l| l.name == c.name && l.device == Some(c.device))
                && known(c).is_some_and(|k| !k.addresses().is_empty())
        };
        for (driver, list, lit) in [
            (GpuDriver::Evga, evga_gpu::GTX_10, 5),
            (GpuDriver::Evga, evga_gpu::GTX_10_HIGH_END, 8),
            (GpuDriver::Evga, evga_gpu::RTX_20, 22),
            (GpuDriver::Palit, palit_gpu::GTX_10, 7),
            (GpuDriver::Galax, galax_gpu::FIRST_MAP, 8),
            (GpuDriver::Sapphire, sapphire_gpu::SUPPORTED, 5),
        ] {
            assert!(list.iter().all(|c| known(c).is_some_and(|k| k.driver() == driver)), "{driver:?}");
            assert_eq!(list.iter().filter(|c| in_list(driver, c)).count(), lit, "{driver:?}");
        }
        let nvidias = |c: &Card| known(c).unwrap().needs_nvidias_driver();
        assert!(evga_gpu::GTX_10.iter().all(nvidias));
        for list in [evga_gpu::SUPPORTED, evga_gpu::GTX_10_HIGH_END, evga_gpu::RTX_20, palit_gpu::GTX_10, galax_gpu::FIRST_MAP] {
            assert!(!list.iter().any(nvidias));
        }
        // E4, P2 and K2 as they were.
        assert_eq!(GpuDriver::Evga.list(), evga_gpu::SUPPORTED);
        assert_eq!(GpuDriver::Palit.list(), palit_gpu::SUPPORTED);
        assert_eq!(GpuDriver::Galax.list(), galax_gpu::SUPPORTED);
        assert_eq!(GpuDriver::Sapphire.maker(), "Sapphire");
        assert!(GpuDriver::Sapphire.drives(0x1002) && !GpuDriver::Sapphire.drives(0x10DE));
    }

    /// The hardware list would show no GPU id for a card known by its maker's ids
    /// alone. PNY's seven such ids left in the third check (item 53): none is left.
    #[test]
    fn a_card_without_a_known_gpu_is_listed_without_one() {
        let ids = |driver: GpuDriver| driver.cards().iter().filter(|c| c.device.is_none()).count();
        assert!(GpuDriver::ALL.into_iter().all(|d| ids(d) == 0));
    }

    /// The hardware list names every card of a driver's lists, each name and GPU once
    /// (many ids share one): those it drives
    /// ([`GpuDriver::cards`]) and those it names and sends nothing
    /// ([`GpuDriver::not_driven`]). Until 2026-12-24 the cards named and sent nothing
    /// were in neither list.
    #[test]
    fn a_card_is_listed_once_driven_or_not() {
        for driver in GpuDriver::ALL {
            let (driven, alone) = (driver.cards(), driver.not_driven());
            let mut every: Vec<(&str, Option<u16>)> = match driver {
                GpuDriver::Ene => ene::SUPPORTED_GPUS.iter().map(|c| (c.name, Some(c.device))).collect(),
                GpuDriver::Gigabyte => {
                    let all = gigabyte_gpu::SUPPORTED.iter().chain(gigabyte_gpu::cards::LEFT_ALONE);
                    all.map(|c| (c.name, Some(c.device))).collect()
                }
                _ => driver.every().map(|c| (c.name, Some(c.device))).collect(),
            };
            every.sort_unstable();
            every.dedup();
            // A name may be in both, cards of it driven and others left alone: the second
            // list says so.
            let mut both: Vec<(String, Option<u16>)> = driven.iter().chain(&alone).map(|c| (c.listed_name(), c.device)).collect();
            both.sort_unstable();
            let listed = both.len();
            both.dedup();
            assert_eq!(both.len(), listed, "{driver:?} names one twice");
            let mut named: Vec<(&str, Option<u16>)> = driven.iter().chain(&alone).map(|c| (c.name, c.device)).collect();
            named.sort_unstable();
            named.dedup();
            assert_eq!(named, every, "{driver:?}");
        }
        let gigabytes = GpuDriver::Gigabyte.not_driven();
        assert!(gigabytes.iter().any(|c| c.others_driven && c.listed_name() == "Gigabyte GeForce RTX 4090 (some models)"));
        let alone = |d: GpuDriver| d.not_driven().into_iter().map(|c| c.name).collect::<Vec<_>>();
        let gigabyte = alone(GpuDriver::Gigabyte);
        assert!(gigabyte.contains(&"Gigabyte GeForce RTX 4090"), "{gigabyte:?}");
        assert!(gigabyte_gpu::cards::LEFT_ALONE.iter().all(|c| c.left_alone.is_some()));
        assert!(gigabyte_gpu::SUPPORTED.iter().all(|c| c.left_alone.is_none()));
        for d in [GpuDriver::Zotac, GpuDriver::Evga, GpuDriver::Sapphire] {
            assert!(!alone(d).is_empty(), "{d:?}");
        }
        let all = GpuDrivers::new(|_| true);
        for c in GpuDriver::Evga.every().chain(GpuDriver::Sapphire.every()) {
            let ids = PciIds { vendor: c.vendor, device: c.device, subsystem_vendor: c.subsystem_vendor, subsystem_device: c.subsystem };
            let driver = all.find(&ids).unwrap().driver();
            let reaches = !all.find(&ids).unwrap().addresses().is_empty();
            let left = driver.not_driven().into_iter().find(|l| l.name == c.name && l.device == Some(c.device));
            assert!(if reaches { left.is_none_or(|l| l.others_driven) } else { left.is_some() }, "{}", c.name);
        }
    }
}
