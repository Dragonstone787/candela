//! Linux: the screen's disk through the kernel's SCSI generic node, such as `/dev/sg3`.
//!
//! These numbers are given out again to whatever disk comes next, so the node is found
//! by going down from the USB device in sysfs, and that is done a second time once the
//! node is open.

use super::gate::{Block, Disk, Report};
use candela_core::{DeviceError, DeviceResult};
use std::ffi::{c_int, c_void};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Opens the disk behind the USB device; `None` while there is none.
pub fn open(dev: &nusb::DeviceInfo) -> DeviceResult<Option<Box<dyn Disk>>> {
    let node = open_node(Path::new("/dev"), || find(dev.sysfs_path()))?;
    Ok(node.map(|n| Box::new(n) as Box<dyn Disk>))
}

/// A SCSI generic node as sysfs has it.
#[derive(Debug, PartialEq, Eq)]
struct Node {
    name: String,
    /// Its device number: `21:3`.
    number: String,
}

/// Opens the node in `nodes` that `find` finds, before and after.
fn open_node(
    nodes: &Path,
    find: impl Fn() -> DeviceResult<Option<Node>>,
) -> DeviceResult<Option<SgNode>> {
    let Some(node) = find()? else {
        return Ok(None);
    };
    let path = nodes.join(&node.name);
    // Fails rather than waits when a program has the node for itself.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&path)
        .map_err(|e| {
            DeviceError::Io(format!(
                "cannot open {}: {e} (this usually means missing udev permissions; see \
                 docs/linux-permissions.md)",
                path.display()
            ))
        })?;
    // The screen may be gone by now and its number another disk's. Two disks never have
    // one number at a time, and an open node stays with the disk it was opened for: if
    // the screen has this number still, this is the screen.
    let meta = file
        .metadata()
        .map_err(|e| DeviceError::Io(e.to_string()))?;
    let number = format!("{}:{}", libc::major(meta.rdev()), libc::minor(meta.rdev()));
    if !meta.file_type().is_char_device()
        || number != node.number
        || find()?.as_ref() != Some(&node)
    {
        return Err(DeviceError::Disconnected);
    }
    Ok(Some(SgNode(file)))
}

/// The node of the one disk behind the USB device whose folder in sysfs is `usb`.
/// `None` while there is none.
fn find(usb: &Path) -> DeviceResult<Option<Node>> {
    let port = format!("{}:", usb.file_name().unwrap_or_default().to_string_lossy());
    let mut at = usb.to_path_buf();
    // Its interface (`1-4:1.0`), the host (`host6`), the target (`target6:0:0`), the
    // disk (`6:0:0:0`) and its node (`sg3`), each a folder in the one before.
    for start in [&port, "host", "target", "", "scsi_generic", "sg"] {
        match only(&at, start)? {
            Some(next) => at = next,
            None => return Ok(None),
        }
    }
    let read = |file: PathBuf| {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        text.trim().to_string()
    };
    let ids = [usb.join("idVendor"), usb.join("idProduct")].map(read);
    if ids != [super::VID, super::PID].map(|id| format!("{id:04x}")) {
        return Err(DeviceError::Disconnected);
    }
    Ok(Some(Node {
        name: at
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        number: read(at.join("dev")),
    }))
}

/// The one folder in `dir` whose name is `start`, or `start` and a number. Links are
/// passed over: they lead away from the device.
fn only(dir: &Path, start: &str) -> DeviceResult<Option<PathBuf>> {
    let fits = |name: &str| {
        name.strip_prefix(start)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    let mut found = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| fits(&e.file_name().to_string_lossy()))
        .map(|e| e.path());
    let one = found.next();
    if found.next().is_some() {
        return Err(DeviceError::Unsupported(super::NOT_ONE_DISK.into()));
    }
    Ok(one)
}

#[derive(Debug)]
struct SgNode(File);

const SG_IO: libc::Ioctl = 0x2285;
const TO_DISK: c_int = -2;
const FROM_DISK: c_int = -3;

/// The kernel's `struct sg_io_hdr` (scsi/sg.h).
#[repr(C)]
struct Request {
    interface_id: c_int,
    direction: c_int,
    command_len: u8,
    sense_room: u8,
    pieces: u16,
    data_len: u32,
    data: *mut c_void,
    command: *const u8,
    sense: *mut u8,
    timeout_ms: u32,
    flags: u32,
    pack_id: c_int,
    user: *mut c_void,
    status: u8,
    masked_status: u8,
    message_status: u8,
    sense_len: u8,
    host_status: u16,
    driver_status: u16,
    /// Bytes of the data that didn't go over.
    left: c_int,
    duration_ms: u32,
    info: u32,
}

impl Disk for SgNode {
    fn run(&mut self, mut block: Block<'_>) -> DeviceResult<()> {
        let mut request = Request {
            interface_id: c_int::from(b'S'),
            direction: if block.reads() { FROM_DISK } else { TO_DISK },
            command_len: block.bytes().len() as u8,
            sense_room: 0,
            pieces: 0,
            data_len: block.data().len() as u32,
            data: block.data().as_mut_ptr().cast(),
            command: block.bytes().as_ptr(),
            sense: std::ptr::null_mut(),
            timeout_ms: super::TIMEOUT.as_millis() as u32,
            flags: 0,
            pack_id: 0,
            user: std::ptr::null_mut(),
            status: 0,
            masked_status: 0,
            message_status: 0,
            sense_len: 0,
            host_status: 0,
            driver_status: 0,
            left: 0,
            duration_ms: 0,
            info: 0,
        };
        // SAFETY: the node is open; the command and the data have the lengths the
        // request says and outlive the call. The kernel works on copies (no direct I/O
        // in the flags), so it touches neither after the call, even one a signal ended.
        if unsafe { libc::ioctl(self.0.as_raw_fd(), SG_IO, &mut request) } < 0 {
            return Err(DeviceError::Io(std::io::Error::last_os_error().to_string()));
        }
        block.finished(Report {
            status: request.status,
            way: request.host_status.into(),
            driver: request.driver_status,
            left: request.left.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::gate::{Command, INQUIRY_LEN};
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    /// A folder that stands for sysfs, gone at the end of the test.
    struct Tree(PathBuf);

    impl Tree {
        fn new(test: &str) -> Self {
            let name = format!("candela-disk-lcd-{test}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        /// A USB device `usb` with a disk behind it: its node's name and number.
        fn disk(&self, usb: &str, ids: (&str, &str), sg: (&str, &str)) -> PathBuf {
            let dev = self.0.join(usb);
            let port = dev.file_name().unwrap().to_str().unwrap().to_string();
            let scsi = dev.join(format!("{port}:1.0/host6/target6:0:0/6:0:0:0"));
            let node = scsi.join("scsi_generic").join(sg.0);
            fs::create_dir_all(&node).unwrap();
            fs::create_dir_all(scsi.join("block/sdb")).unwrap();
            fs::create_dir_all(dev.join("power")).unwrap();
            fs::write(node.join("dev"), format!("{}\n", sg.1)).unwrap();
            fs::write(dev.join("idVendor"), format!("{}\n", ids.0)).unwrap();
            fs::write(dev.join("idProduct"), format!("{}\n", ids.1)).unwrap();
            dev
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const SCREEN: (&str, &str) = ("0402", "3922");
    const STICK: (&str, &str) = ("0781", "5567");

    fn node(name: &str, number: &str) -> Node {
        Node {
            name: name.into(),
            number: number.into(),
        }
    }

    #[test]
    fn the_node_is_the_one_below_the_screens_usb_device() {
        let t = Tree::new("find");
        let screen = t.disk("usb1/1-4", SCREEN, ("sg3", "21:3"));
        t.disk("usb1/1-5", STICK, ("sg0", "21:0"));
        assert_eq!(find(&screen).unwrap(), Some(node("sg3", "21:3")));
    }

    #[test]
    fn a_disk_with_another_id_is_never_taken() {
        let t = Tree::new("other");
        for (i, ids) in [
            STICK,
            // The chip in its flash programmer, and ids that share a half.
            ("0402", "2019"),
            ("0402", "3923"),
            ("0403", "3922"),
            ("", ""),
        ]
        .into_iter()
        .enumerate()
        {
            let dev = t.disk(&format!("usb1/1-{i}"), ids, ("sg3", "21:3"));
            let found = find(&dev);
            assert!(matches!(found, Err(DeviceError::Disconnected)), "{ids:?}");
            // Nor is a node opened for it.
            let opened = open_node(&t.0, || find(&dev));
            assert!(matches!(opened, Err(DeviceError::Disconnected)), "{ids:?}");
        }
    }

    #[test]
    fn no_other_device_is_reached_from_the_screens() {
        let t = Tree::new("stray");
        // A screen without a disk, and sticks everywhere around it: on a hub with the
        // screen's ids, and at the end of a link.
        let stick = t.disk("usb1/1-5", STICK, ("sg0", "21:0"));
        let screen = t.0.join("usb1/1-4");
        t.disk("usb1/1-4/1-4.1", STICK, ("sg1", "21:1"));
        fs::create_dir_all(screen.join("1-4:1.0")).unwrap();
        fs::write(screen.join("idVendor"), "0402\n").unwrap();
        fs::write(screen.join("idProduct"), "3922\n").unwrap();
        assert_eq!(find(&screen).unwrap(), None);
        symlink(stick.join("1-5:1.0/host6"), screen.join("1-4:1.0/host6")).unwrap();
        assert_eq!(find(&screen).unwrap(), None);
    }

    #[test]
    fn a_disk_that_is_not_there_yet_is_no_error() {
        let t = Tree::new("early");
        let dev = t.disk("usb1/1-4", SCREEN, ("sg3", "21:3"));
        let mut at = dev.join("1-4:1.0/host6/target6:0:0/6:0:0:0/scsi_generic/sg3");
        while at != dev {
            fs::remove_dir_all(&at).unwrap();
            assert_eq!(find(&dev).unwrap(), None, "without {}", at.display());
            at.pop();
        }
        // Nor is a device that went away.
        fs::remove_dir_all(&dev).unwrap();
        assert_eq!(find(&dev).unwrap(), None);
    }

    #[test]
    fn several_disks_or_interfaces_are_refused() {
        let t = Tree::new("several");
        for (i, second) in [
            "1-0:1.0/host6/target6:0:0/6:0:0:1",
            "1-1:1.0/host6/target6:0:1",
            "1-2:1.0/host7",
            "1-3:1.1",
        ]
        .into_iter()
        .enumerate()
        {
            let dev = t.disk(&format!("usb1/1-{i}"), SCREEN, ("sg3", "21:3"));
            assert!(find(&dev).unwrap().is_some());
            fs::create_dir_all(dev.join(second)).unwrap();
            let found = find(&dev);
            assert!(
                matches!(found, Err(DeviceError::Unsupported(_))),
                "{second}"
            );
        }
    }

    // /dev/null stands for a node here: a character device, number 1:3, that any
    // program may open.
    #[test]
    fn a_node_is_kept_only_if_it_is_still_the_screens() {
        let t = Tree::new("open");
        symlink("/dev/null", t.0.join("sg3")).unwrap();
        fs::write(t.0.join("sg4"), "").unwrap();
        let screen = || node("sg3", "1:3");

        let mut opened = open_node(&t.0, || Ok(Some(screen()))).unwrap().unwrap();
        // It takes no SCSI commands, which is an error like any other.
        let mut answer = [0; INQUIRY_LEN];
        let asked = opened.run(Block::new(Command::Inquiry, &mut answer).unwrap());
        assert!(matches!(asked, Err(DeviceError::Io(_))));

        assert!(open_node(&t.0, || Ok(None)).unwrap().is_none());
        // The number is another disk's by now, or the node no device at all.
        for other in [node("sg3", "21:3"), node("sg3", ""), node("sg4", "0:0")] {
            let opened = open_node(&t.0, || Ok(Some(node(&other.name, &other.number))));
            assert!(
                matches!(opened, Err(DeviceError::Disconnected)),
                "{other:?}"
            );
        }
        // The screen went away while the node was opened, or has another one now.
        for later in [None, Some(node("sg5", "1:3")), Some(node("sg3", "21:5"))] {
            let looks = std::cell::Cell::new(0);
            let opened = open_node(&t.0, || {
                looks.set(looks.get() + 1);
                Ok(match (looks.get(), &later) {
                    (1, _) => Some(screen()),
                    (_, Some(n)) => Some(node(&n.name, &n.number)),
                    (_, None) => None,
                })
            });
            assert!(
                matches!(opened, Err(DeviceError::Disconnected)),
                "{later:?}"
            );
            assert_eq!(looks.get(), 2);
        }
        // No such node, or no right to it.
        let gone = open_node(&t.0, || Ok(Some(node("sg9", "21:9"))));
        assert!(matches!(gone, Err(DeviceError::Io(_))));
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_request_is_laid_out_as_the_kernel_has_it() {
        use std::mem::offset_of;
        assert_eq!(size_of::<Request>(), 88);
        assert_eq!(offset_of!(Request, command_len), 8);
        assert_eq!(offset_of!(Request, pieces), 10);
        assert_eq!(offset_of!(Request, data_len), 12);
        assert_eq!(offset_of!(Request, data), 16);
        assert_eq!(offset_of!(Request, command), 24);
        assert_eq!(offset_of!(Request, sense), 32);
        assert_eq!(offset_of!(Request, timeout_ms), 40);
        assert_eq!(offset_of!(Request, flags), 44);
        assert_eq!(offset_of!(Request, user), 56);
        assert_eq!(offset_of!(Request, status), 64);
        assert_eq!(offset_of!(Request, host_status), 68);
        assert_eq!(offset_of!(Request, driver_status), 70);
        assert_eq!(offset_of!(Request, left), 72);
        assert_eq!(offset_of!(Request, info), 80);
    }
}
