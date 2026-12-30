//! Which USB device a sound device and a HID interface belong to, so a headset's
//! controls show on the page of the brand driver that has its HID side.
//!
//! - Windows: the container id. Windows gives every part of one physical device
//!   the same one (the HID interfaces, the audio function, a dongle's parts), and
//!   both sides read it from the device tree.
//! - Linux: the USB device in sysfs. A hidraw node's device and a sound card's
//!   device both sit below one of the USB device's interfaces (`1-4.2:1.3`,
//!   `1-4.2:1.0`); the directory above that interface is the USB device.

use super::Function;
use std::fmt;
use std::path::{Path, PathBuf};

/// The container Windows gives everything that is part of the PC itself (onboard
/// sound, a laptop's keyboard): it ties nothing together.
const MACHINE_CONTAINER: &str = "00000000-0000-0000-ffff-ffffffffffff";
const NO_CONTAINER: &str = "00000000-0000-0000-0000-000000000000";

/// The USB device a sound device or HID interface belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    /// Windows' container id, lower case and without braces.
    Container(String),
    /// The USB device's directory in sysfs (`/sys/devices/…/usb1/1-4/1-4.2`).
    Usb(PathBuf),
}

impl Link {
    /// A container id as Windows writes it (`{8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C}`,
    /// braces or not). `None` for anything else, and for the PC's own container
    /// and the empty one, which belong to no one device.
    pub fn container(id: &str) -> Option<Self> {
        let id = id.trim();
        let id = id.strip_prefix('{').and_then(|i| i.strip_suffix('}')).unwrap_or(id);
        let id = id.to_ascii_lowercase();
        let shape = id.len() == 36
            && id.char_indices().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit(),
            });
        (shape && id != MACHINE_CONTAINER && id != NO_CONTAINER).then_some(Self::Container(id))
    }

    /// The USB device a sysfs device path belongs to (the directory above the USB
    /// interface the path goes through), or `None` when it goes through none
    /// (onboard sound, HDMI, Bluetooth, I²C).
    pub fn usb(path: &Path) -> Option<Self> {
        let parts: Vec<&str> = path.iter().filter_map(|c| c.to_str()).collect();
        // The interface nearest the device; the USB device is the part above it,
        // named after the same port chain.
        let at = parts.iter().rposition(|p| usb_interface(p).is_some())?;
        let port = usb_interface(parts[at])?;
        if at == 0 || parts[at - 1] != port {
            return None;
        }
        Some(Self::Usb(parts[..at].iter().collect()))
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Link::Container(id) => write!(f, "container {{{id}}}"),
            Link::Usb(path) => write!(f, "{}", path.display()),
        }
    }
}

/// The port chain of a USB interface's sysfs name (`1-4.2` of `1-4.2:1.3`: bus,
/// ports, then configuration and interface); `None` for any other name (a PCI
/// address `0000:00:14.0`, a HID device `0003:1038:12AD.0005`, a root hub's
/// `1-0:1.0` has no port of its own and fails the check above it).
fn usb_interface(name: &str) -> Option<&str> {
    let (port, config) = name.split_once(':')?;
    let (bus, chain) = port.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (c, i) = config.split_once('.')?;
    (digits(bus) && chain.split('.').all(digits) && digits(c) && digits(i)).then_some(port)
}

/// The USB audio device that belongs to the same USB device as a HID interface
/// (`link`: the interface's, see [`super::System::link_of_hid`]), if one does.
pub fn matching<'a>(link: Option<&Link>, functions: &'a [Function]) -> Option<&'a Function> {
    let link = link?;
    functions.iter().find(|f| f.link == *link)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(link: Link) -> Function {
        Function {
            link,
            key: String::new(),
            name: "Headset".into(),
            ids: None,
            serial: None,
            place: String::new(),
            headset: true,
            playback: true,
            capture: true,
            controls: Vec::new(),
        }
    }

    #[test]
    fn container_ids_are_read_with_or_without_braces() {
        let id = "8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C";
        let want = Some(Link::Container("8c7ed206-3f8a-4827-b3ab-ae9e1faefc6c".into()));
        assert_eq!(Link::container(id), want);
        assert_eq!(Link::container(&format!("{{{id}}}")), want);
        assert_eq!(Link::container(&format!(" {{{}}} ", id.to_lowercase())), want);
        // The PC's own container and the empty one belong to no one device.
        assert_eq!(Link::container("{00000000-0000-0000-FFFF-FFFFFFFFFFFF}"), None);
        assert_eq!(Link::container("00000000-0000-0000-0000-000000000000"), None);
        for bad in ["", "{}", "8C7ED206-3F8A-4827-B3AB", "8C7ED206x3F8A-4827-B3AB-AE9E1FAEFC6C", "{8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6Z}"] {
            assert_eq!(Link::container(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_hidraw_node_and_a_sound_card_meet_at_their_usb_device() {
        let usb = |p: &str| Link::usb(Path::new(p));
        let device = Some(Link::Usb(PathBuf::from("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2")));
        // A hidraw node's device (`/sys/class/hidraw/hidraw3/device`, resolved).
        assert_eq!(usb("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2/1-4.2:1.3/0003:1038:12AD.0005"), device);
        // A sound card's device (`/sys/class/sound/card1/device`, resolved): the interface itself.
        assert_eq!(usb("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.2/1-4.2:1.0"), device);
        // Another port is another device.
        assert_ne!(usb("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4.3/1-4.3:1.0"), device);
        // A device straight on the root hub.
        assert_eq!(
            usb("/sys/devices/pci0000:00/0000:00:1e.0/0000:02:1b.0/usb2/2-1/2-1:1.0"),
            Some(Link::Usb(PathBuf::from("/sys/devices/pci0000:00/0000:00:1e.0/0000:02:1b.0/usb2/2-1")))
        );
    }

    #[test]
    fn sound_that_is_not_on_usb_has_no_usb_device() {
        let usb = |p: &str| Link::usb(Path::new(p));
        // Onboard sound and HDMI (PCI), Bluetooth HID, I²C HID.
        assert_eq!(usb("/sys/devices/pci0000:00/0000:00:1f.3"), None);
        assert_eq!(usb("/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.1"), None);
        assert_eq!(usb("/sys/devices/virtual/misc/uhid/0005:046D:B023.0007"), None);
        assert_eq!(usb("/sys/devices/platform/AMDI0010:01/i2c-1/i2c-ELAN0001:00/0018:04F3:3195.0003"), None);
        // A root hub's own interface, and an interface whose device isn't above it.
        assert_eq!(usb("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-0:1.0"), None);
        assert_eq!(usb("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4.2:1.0"), None);
        assert_eq!(usb(""), None);
    }

    #[test]
    fn a_hid_interface_finds_the_sound_of_its_own_usb_device() {
        let a = Link::container("{11111111-2222-3333-4444-555555555555}").unwrap();
        let b = Link::container("{66666666-7777-8888-9999-aaaaaaaaaaaa}").unwrap();
        let sysfs = Link::Usb(PathBuf::from("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2"));
        let functions = [function(a.clone()), function(sysfs.clone())];
        assert_eq!(matching(Some(&a), &functions).map(|f| &f.link), Some(&a));
        assert_eq!(matching(Some(&sysfs), &functions).map(|f| &f.link), Some(&sysfs));
        // Another headset's container, or no link at all (Bluetooth HID): none.
        assert!(matching(Some(&b), &functions).is_none());
        assert!(matching(None, &functions).is_none());
        // A sysfs path never matches a container id, even made up to look alike.
        let odd = Link::Usb(PathBuf::from("11111111-2222-3333-4444-555555555555"));
        assert!(matching(Some(&odd), &functions).is_none());
    }
}
