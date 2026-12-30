//! The version of the graphics card's driver, from where the system keeps it: Windows'
//! registry, or `/sys` on Linux. No driver is opened for it.
//!
//! It is written as its maker does, however it was read ([`spelled`]): Windows counts
//! NVIDIA's 576.02 as `32.0.15.7602`, NVML says `576.02`.

/// PCI vendor ids.
pub const NVIDIA: u16 = 0x10DE;
pub const AMD: u16 = 0x1002;
/// Longer is no version.
const LONGEST: usize = 40;

/// Where a card sits: PCI bus, device and function.
pub type Place = (u32, u32, u32);

/// The card whose driver is asked for, as far as it is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub place: Option<Place>,
    pub vendor: Option<u16>,
}

impl Wanted {
    /// By the sensors' key of a card: `pci-1-0-0`. One in another PCI domain
    /// (`pci-1-1-0-0`) has no place here, as Windows' list doesn't say the domain.
    pub fn by_key(key: &str, vendor: Option<u16>) -> Self {
        let numbers: Option<Vec<u32>> = key.strip_prefix("pci-").and_then(|k| k.split('-').map(|n| n.parse().ok()).collect());
        let place = match numbers.as_deref() {
            Some(&[bus, device, function]) => Some((bus, device, function)),
            _ => None,
        };
        Self { place, vendor }
    }
}

/// The version of the driver `wanted` runs with; `None` where it can't be told.
#[cfg(windows)]
pub fn installed(wanted: Wanted) -> Option<String> {
    pick(&super::win::display_cards(), wanted)
}

/// NVIDIA's kernel module is one for all its cards. AMD's and Intel's drivers are the
/// kernel's own and have no version.
#[cfg(target_os = "linux")]
pub fn installed(wanted: Wanted) -> Option<String> {
    let nvidia = wanted.vendor == Some(NVIDIA);
    let raw = nvidia.then(|| std::fs::read_to_string("/sys/module/nvidia/version").ok())??;
    spelled(NVIDIA, &raw)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn installed(_: Wanted) -> Option<String> {
    None
}

/// `raw` as the driver's maker writes it, so that every source gives one text for one
/// driver.
pub fn spelled(vendor: u16, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > LONGEST {
        return None;
    }
    match vendor {
        NVIDIA => Some(nvidia_version(raw).unwrap_or_else(|| raw.to_string())),
        // The name of AMD's package (`24.20.39.01-241209a-…`), which only its own
        // interface states, and only where it doesn't know AMD Software's version.
        AMD if raw.contains('-') => None,
        _ => Some(raw.to_string()),
    }
}

/// NVIDIA's own number in Windows' four: the last five digits (`32.0.15.7602` → `576.02`).
fn nvidia_version(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split('.').collect();
    let &[_, _, third, fourth] = parts.as_slice() else { return None };
    // Windows' basic display driver has Windows' own numbers (`10.0.26100.1`).
    if !(1..=2).contains(&third.len()) || !(1..=4).contains(&fourth.len()) {
        return None;
    }
    let third: u32 = third.parse().ok()?;
    let fourth: u32 = fourth.parse().ok()?;
    let digits = third % 10 * 10_000 + fourth;
    Some(format!("{}.{:02}", digits / 100, digits % 100))
}

/// A graphics card in the PC, as Windows' registry has it.
#[cfg(any(windows, test))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// The PCI vendor.
    pub vendor: u16,
    pub name: String,
    pub place: Option<Place>,
    /// The driver's maker, as it calls itself.
    pub provider: Option<String>,
    /// `DriverVersion`: Windows' four numbers.
    pub version: Option<String>,
    /// `RadeonSoftwareVersion`: AMD Software's version, the number people know.
    pub software: Option<String>,
}

#[cfg(any(windows, test))]
impl Installed {
    fn driver(&self) -> Option<String> {
        let software = self.software.as_deref().filter(|_| self.vendor == AMD);
        software.and_then(|s| spelled(AMD, s)).or_else(|| spelled(self.vendor, self.version.as_deref()?))
    }
}

/// The driver of the card at the place `wanted` states. Where that or the cards' own
/// places aren't known: of the one card it can be, or of several with the same driver.
#[cfg(any(windows, test))]
fn pick(cards: &[Installed], wanted: Wanted) -> Option<String> {
    let maybe = || cards.iter().filter(|c| wanted.vendor.is_none_or(|v| v == c.vendor));
    if let Some(card) = maybe().find(|c| c.place.is_some() && c.place == wanted.place) {
        return card.driver();
    }
    let mut drivers = maybe().filter(|c| c.place.is_none() || wanted.place.is_none()).map(Installed::driver);
    let first = drivers.next()??;
    drivers.all(|d| d.as_ref() == Some(&first)).then_some(first)
}

/// The vendor in the name of a PCI device's key: `VEN_10DE&DEV_2204&SUBSYS_…`.
#[cfg(any(windows, test))]
pub fn vendor_of(key: &str) -> Option<u16> {
    let (head, rest) = key.split_at_checked(4)?;
    head.eq_ignore_ascii_case("VEN_").then(|| u16::from_str_radix(rest.get(..4)?, 16).ok())?
}

/// Whether a device's `ClassGUID` is the graphics cards'. Windows 8 and later don't say
/// the class by its name (`Class`) any more.
#[cfg(any(windows, test))]
pub fn is_display(class: &str) -> bool {
    class.trim().eq_ignore_ascii_case("{4d36e968-e325-11ce-bfc1-08002be10318}")
}

/// The place in a PCI device's `LocationInformation`, in whichever language:
/// `@System32\drivers\pci.sys,#65536;PCI bus %1, device %2, function %3;(1,0,0)`, or
/// `PCI bus 1, device 0, function 0` from earlier Windows.
#[cfg(any(windows, test))]
pub fn place_in(location: &str) -> Option<Place> {
    let text = match location.rsplit_once(";(") {
        Some((_, numbers)) => numbers,
        // Another resource's text without its numbers says nothing.
        None if location.starts_with('@') => return None,
        None => location,
    };
    let mut numbers = text.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).map(str::parse);
    let place = (numbers.next()?.ok()?, numbers.next()?.ok()?, numbers.next()?.ok()?);
    numbers.next().is_none().then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(vendor: u16, place: Option<Place>, version: &str) -> Installed {
        Installed { vendor, place, version: Some(version.into()), ..Installed::default() }
    }

    fn amd(place: Option<Place>, version: &str, software: &str) -> Installed {
        Installed { software: Some(software.into()), ..card(AMD, place, version) }
    }

    fn at(place: Place) -> Wanted {
        Wanted { place: Some(place), vendor: None }
    }

    #[test]
    fn a_graphics_card_is_told_by_its_class() {
        assert!(is_display("{4d36e968-e325-11ce-bfc1-08002be10318}"));
        assert!(is_display("{4D36E968-E325-11CE-BFC1-08002BE10318}"));
        // A sound device, and one without a class.
        assert!(!is_display("{4d36e96c-e325-11ce-bfc1-08002be10318}"));
        assert!(!is_display(""));
    }

    #[test]
    fn nvidia_s_driver_is_one_text_however_it_was_read() {
        // Windows' registry, and what NVML says of the same driver.
        for (registry, nvml) in [
            ("32.0.15.7602", "576.02"),
            ("32.0.15.6094", "560.94"),
            ("31.0.15.3623", "536.23"),
            ("27.21.14.5671", "456.71"),
            ("21.21.13.7270", "372.70"),
            // A last part under 1000 is still four digits.
            ("32.0.16.12", "600.12"),
            ("32.0.16.0012", "600.12"),
        ] {
            assert_eq!(spelled(NVIDIA, registry).as_deref(), Some(nvml), "{registry}");
            assert_eq!(spelled(NVIDIA, nvml).as_deref(), Some(nvml), "NVML's own stays");
        }
        // Linux: /sys/module/nvidia/version ends with a line break, NVML doesn't.
        assert_eq!(spelled(NVIDIA, "595.112.07\n"), spelled(NVIDIA, "595.112.07"));
        assert_eq!(spelled(NVIDIA, "595.112.07\n").as_deref(), Some("595.112.07"));
        // Windows' basic display driver on an NVIDIA card.
        assert_eq!(spelled(NVIDIA, "10.0.26100.1").as_deref(), Some("10.0.26100.1"));
    }

    #[test]
    fn amd_s_driver_is_the_number_people_know() {
        // The registry's RadeonSoftwareVersion and ADLX's AMDSoftwareVersion.
        let known = amd(None, "32.0.12033.1030", "24.12.1").driver();
        assert_eq!(known.as_deref(), Some("24.12.1"));
        assert_eq!(known, spelled(AMD, "24.12.1"));
        // Without it Windows' number, as it is; the package's name is neither.
        assert_eq!(card(AMD, None, "32.0.12033.1030").driver().as_deref(), Some("32.0.12033.1030"));
        assert_eq!(amd(None, "32.0.12033.1030", " ").driver().as_deref(), Some("32.0.12033.1030"));
        assert_eq!(spelled(AMD, "24.20.39.01-241209a-410345C"), None);
        // Intel's is Windows' number.
        assert_eq!(card(0x8086, None, "32.0.101.6647").driver().as_deref(), Some("32.0.101.6647"));
        assert_eq!((spelled(AMD, " "), spelled(NVIDIA, &"1".repeat(41))), (None, None));
    }

    #[test]
    fn the_place_is_read_in_any_language() {
        let new = r"@System32\drivers\pci.sys,#65536;PCI bus %1, device %2, function %3;(10,0,1)";
        assert_eq!(place_in(new), Some((10, 0, 1)));
        assert_eq!(place_in(r"@System32\drivers\pci.sys,#65536;PCI-Bus %1, Gerät %2, Funktion %3;(1,0,0)"), Some((1, 0, 0)));
        assert_eq!(place_in("PCI bus 1, device 0, function 0"), Some((1, 0, 0)));
        for none in ["", "Internal High Definition Audio Bus", r"@System32\drivers\pci.sys,#65536", "PCI bus 1, device 0", "1,2,3,4", ";(,,)"] {
            assert_eq!(place_in(none), None, "{none:?}");
        }
        assert_eq!(vendor_of("VEN_10DE&DEV_2204&SUBSYS_147D10DE&REV_A1"), Some(NVIDIA));
        assert_eq!(vendor_of("ven_1002&dev_744c"), Some(AMD));
        assert_eq!((vendor_of("VEN_10"), vendor_of("ROOT"), vendor_of("")), (None, None, None));
    }

    #[test]
    fn a_card_is_wanted_by_the_sensors_key() {
        assert_eq!(Wanted::by_key("pci-1-0-0", Some(NVIDIA)), Wanted { place: Some((1, 0, 0)), vendor: Some(NVIDIA) });
        for other in ["pci-1-1-0-0", "gpu-5f1c", "gpu0", "1002-7550-0", "pci-a-0-0"] {
            assert_eq!(Wanted::by_key(other, None), Wanted::default(), "{other}");
        }
    }

    #[test]
    fn the_wanted_card_s_driver_is_told_among_several() {
        let igpu = amd(Some((21, 0, 0)), "32.0.12033.1030", "24.12.1");
        let big = card(NVIDIA, Some((1, 0, 0)), "32.0.15.7602");
        let both = [igpu.clone(), big.clone()];
        assert_eq!(pick(&both, at((1, 0, 0))).as_deref(), Some("576.02"));
        assert_eq!(pick(&both, at((21, 0, 0))).as_deref(), Some("24.12.1"));
        assert_eq!(pick(&both, at((5, 0, 0))), None, "a card Windows doesn't list");
        // No place: by its maker, or the only one.
        let nvidia = Wanted { place: None, vendor: Some(NVIDIA) };
        assert_eq!(pick(&both, nvidia).as_deref(), Some("576.02"));
        assert_eq!(pick(&both, Wanted::default()), None, "either");
        assert_eq!(pick(&both[..1], Wanted::default()).as_deref(), Some("24.12.1"));
        assert_eq!(pick(&[], Wanted::default()), None);
        // Windows doesn't say where one of them is: it is the one left over.
        let lost = Installed { place: None, ..big.clone() };
        assert_eq!(pick(&[igpu, lost], at((1, 0, 0))).as_deref(), Some("576.02"));
        // Two of one maker: told only where it makes no difference.
        let second = Installed { place: Some((2, 0, 0)), ..big.clone() };
        assert_eq!(pick(&[big.clone(), second], nvidia).as_deref(), Some("576.02"));
        let older = card(NVIDIA, Some((2, 0, 0)), "31.0.15.3623");
        assert_eq!(pick(&[big, older], nvidia), None);
        // A card without a driver.
        assert_eq!(pick(&[Installed { vendor: NVIDIA, ..Installed::default() }], nvidia), None);
    }
}
