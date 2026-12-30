//! Finding the right collection of a device whose description names its reports but
//! not its usage page, and, on Linux, whether the kernel's own driver has it.

use crate::hid_lamparray::descriptor::{self, Field, Kind};
use crate::hid_util::{self, HidHandle};
use hidapi::HidApi;
use std::path::Path;

/// The longest report descriptor read (HID's limit).
const DESCRIPTOR_MAX: usize = 4096;

/// One opened node and what its report descriptor declares.
pub(crate) struct Node {
    pub io: HidHandle,
    pub fields: Vec<Field>,
}

/// Opens every node of the device `info` belongs to (of `interface` only, if given)
/// whose report descriptor can be read. Nothing is sent. The ones the system keeps
/// for itself (keyboard collections on Windows) are left out.
pub(crate) fn nodes(api: &HidApi, info: &hidapi::DeviceInfo, interface: Option<i32>) -> Vec<Node> {
    nodes_at(api, info, interface).0.into_iter().map(|(_, node)| node).collect()
}

/// [`nodes`], each with the first collection the system lists it under, and the first
/// reason a node couldn't be opened or its report descriptor read (on Linux a missing
/// permission, with its hint): what to tell when no node could be read.
pub(crate) fn nodes_at(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    interface: Option<i32>,
) -> (Vec<(hidapi::DeviceInfo, Node)>, Option<String>) {
    let key = hid_util::physical_key(info);
    let mut paths = Vec::new();
    let mut out = Vec::new();
    let mut first_error = None;
    for found in api.device_list().filter(|i| {
        (i.vendor_id(), i.product_id()) == (info.vendor_id(), info.product_id())
            && interface.is_none_or(|n| i.interface_number() == n)
            && hid_util::physical_key(i) == key
    }) {
        // A hidraw node is listed once per collection.
        if paths.contains(&found.path()) {
            continue;
        }
        paths.push(found.path());
        let io = match hid_util::open_device(api, found) {
            Ok(io) => io,
            Err(e) => {
                first_error.get_or_insert(e);
                continue;
            }
        };
        let mut desc = vec![0u8; DESCRIPTOR_MAX];
        let n = match io.get_report_descriptor(&mut desc) {
            Ok(n) => n,
            Err(e) => {
                first_error.get_or_insert_with(|| format!("reading its report descriptor failed: {e}"));
                continue;
            }
        };
        match descriptor::parse(&desc[..n]) {
            Ok(fields) => out.push((found.clone(), Node { io, fields })),
            Err(e) => tracing::debug!("{:?}: report descriptor: {e}", found.path()),
        }
    }
    (out, first_error)
}

/// How many bytes report `id` of this kind has after its id; `None` when the
/// descriptor doesn't declare it.
pub(crate) fn report_len(fields: &[Field], kind: Kind, id: u8) -> Option<usize> {
    let bits = fields
        .iter()
        .filter(|f| f.kind == kind && f.report == id)
        .map(Field::end)
        .max()?;
    Some(bits.div_ceil(8) as usize)
}

/// The hwmon device a kernel driver made for the HID device at `hidraw`
/// (`/dev/hidrawN`), by name, looked up below `class` (`/sys/class/hidraw`). Plain
/// HID devices have none, so one there means that a driver for exactly this device
/// has it, whatever that driver is called.
pub(crate) fn kernel_hwmon(class: &Path, hidraw: &str) -> Option<String> {
    let node = Path::new(hidraw).file_name()?;
    let hwmon = class.join(node).join("device").join("hwmon");
    let first = std::fs::read_dir(hwmon).ok()?.find_map(Result::ok)?;
    let name = std::fs::read_to_string(first.path().join("name")).unwrap_or_default();
    Some(name.trim().to_string())
}

/// Why Candela leaves the device at `hidraw` alone, when the kernel's driver has it.
pub(crate) fn kernel_has_it(hidraw: &str) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let name = kernel_hwmon(Path::new("/sys/class/hidraw"), hidraw)?;
    Some(format!(
        "Linux's own driver has this controller ({name}), so Candela leaves it alone; its \
         readings are on the Sensors page"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kernel_driver_shows_by_its_hwmon_device() {
        let root =
            std::env::temp_dir().join(format!("candela-device-nodes-{}", std::process::id()));
        let chip = root.join("hidraw3/device/hwmon/hwmon7");
        std::fs::create_dir_all(&chip).unwrap();
        std::fs::create_dir_all(root.join("hidraw4/device")).unwrap();
        std::fs::write(chip.join("name"), "some_fan\n").unwrap();
        let of = |node: &str| kernel_hwmon(&root, node);
        assert_eq!(of("/dev/hidraw3").as_deref(), Some("some_fan"));
        assert_eq!(of("/dev/hidraw4"), None);
        assert_eq!(of("/dev/hidraw5"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn report_lengths_come_from_the_descriptor() {
        let desc = crate::logitech_interface::fixtures::collection(0xFF00, 1, &[(1, 31, 20)]);
        let fields = descriptor::parse(&desc).unwrap();
        assert_eq!(report_len(&fields, Kind::Input, 1), Some(31));
        assert_eq!(report_len(&fields, Kind::Output, 1), Some(20));
        assert_eq!(report_len(&fields, Kind::Feature, 1), None);
        assert_eq!(report_len(&fields, Kind::Input, 2), None);
    }
}
