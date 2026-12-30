//! An AMD card on a fake Linux sysfs (tests only): its folder under the temp
//! directory, with a kernel behind the overdrive table that stages commands
//! and prints them on `c`, as description 3.3 and 4.4 have it. The kernel
//! outlives the backends opened on it, as the real one keeps written values
//! until reboot: the tests open a backend, write, drop it, and open another
//! (the service closing idle drivers, or Candela restarting) on the same card,
//! where the first value read is one Candela wrote itself.

use crate::amd_od::{AmdOdBackend, LEVEL_FILE, OD_FILE, book::Book};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The kernel's side of the card: an RX 7800 XT (RDNA 3, description 4.4).
#[derive(Debug)]
pub(crate) struct Kernel {
    /// Every write, as (file name, text).
    pub sent: Vec<(String, String)>,
    /// Committed: voltage offset, highest core clock, highest memory clock.
    pub vo: i32,
    pub max: u32,
    pub mem: u32,
    /// Staged by commands, committed by `c`.
    pub pending: (i32, u32, u32),
    /// The kernel's own stock, which `r` brings back.
    pub stock: (u32, u32),
    pub level: &'static str,
    /// Table writes are refused while the level is `auto`.
    pub refuse_at_auto: bool,
    /// Commits fail (the command before them is taken and stays staged).
    pub refuse_commit: bool,
    /// The odd RX 7900 XTX form: six curve points, no voltage offset.
    pub odd: bool,
}

impl Kernel {
    fn table(&self) -> String {
        if self.odd {
            return format!(
                "OD_SCLK:\n0: 500Mhz\n1: {}Mhz\nOD_MCLK:\n0: 97Mhz\n1: {}MHz\nOD_VDDC_CURVE:\n0: 0mv\n1: 0mv\n2: 0mv\n3: 0mv\n4: 0mv\n5: 0mv\nOD_RANGE:\nSCLK:     500Mhz       3000Mhz\nMCLK:      97Mhz       1500Mhz\nVDDC_CURVE:    -450mv          0mv\n",
                self.max, self.mem
            );
        }
        format!(
            "OD_SCLK:\n0: 500Mhz\n1: {}Mhz\nOD_MCLK:\n0: 97Mhz\n1: {}MHz\nOD_VDDGFX_OFFSET:\n{}mV\nOD_RANGE:\nSCLK:     500Mhz       3000Mhz\nMCLK:      97Mhz       1500Mhz\nVDDGFX_OFFSET:    -450mv          0mv\n",
            self.max, self.mem, self.vo
        )
    }

    /// What the kernel does with one write to `file`.
    fn take(&mut self, file: &str, text: &str) -> io::Result<()> {
        self.sent.push((file.to_string(), text.to_string()));
        if file == LEVEL_FILE {
            self.level = if text == "manual\n" { "manual" } else { "auto" };
            return Ok(());
        }
        if self.refuse_at_auto && self.level == "auto" {
            return Err(io::Error::from_raw_os_error(22));
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        match words.as_slice() {
            ["vo", v] => self.pending.0 = v.parse().map_err(|_| io::Error::from_raw_os_error(22))?,
            ["s", "1", v] => self.pending.1 = v.parse().map_err(|_| io::Error::from_raw_os_error(22))?,
            ["m", "1", v] => self.pending.2 = v.parse().map_err(|_| io::Error::from_raw_os_error(22))?,
            ["r"] => self.pending = (0, self.stock.0, self.stock.1),
            ["c"] if self.refuse_commit => return Err(io::Error::from_raw_os_error(22)),
            ["c"] => (self.vo, self.max, self.mem) = self.pending,
            _ => return Err(io::Error::from_raw_os_error(22)),
        }
        Ok(())
    }
}

/// One fake card and its folder (removed on drop).
pub(crate) struct FakeAmdCard {
    pub root: PathBuf,
    dev: PathBuf,
    kernel: Arc<Mutex<Kernel>>,
}

fn put(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

impl FakeAmdCard {
    /// An RX 7800 XT at its stock (2430 MHz core, 1219 MHz memory, 0 mV), its
    /// level `auto`, next to an NVIDIA card the backend must leave out.
    pub fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("candela-gpu-amdod-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dev = root.join("card1/device");
        put(&dev.join("vendor"), "0x1002\n");
        put(&dev.join("device"), "0x747e\n");
        put(&dev.join("uevent"), "DRIVER=amdgpu\nPCI_SLOT_NAME=0000:03:00.0\n");
        put(&dev.join("gpu_busy_percent"), "12\n");
        put(&dev.join("hwmon/hwmon3/in0_input"), "812\n");
        put(&dev.join("hwmon/hwmon3/temp2_input"), "71000\n");
        put(&dev.join("hwmon/hwmon3/temp2_label"), "junction\n");
        put(&root.join("card0/device/vendor"), "0x10de\n");
        let kernel = Kernel {
            sent: Vec::new(),
            vo: 0,
            max: 2430,
            mem: 1219,
            pending: (0, 2430, 1219),
            stock: (2430, 1219),
            level: "auto",
            refuse_at_auto: false,
            refuse_commit: false,
            odd: false,
        };
        let card = Self { root, dev, kernel: Arc::new(Mutex::new(kernel)) };
        card.print();
        card
    }

    /// The card's id as the backend names it.
    pub const ID: &'static str = "amdgpu:0000:03:00.0";

    /// The kernel's side, locked: one guard at a time (two in one expression
    /// would wait on each other).
    pub fn kernel(&self) -> MutexGuard<'_, Kernel> {
        self.kernel.lock().unwrap()
    }

    /// The committed voltage offset, highest core clock and memory clock.
    pub fn committed(&self) -> (i32, u32, u32) {
        let k = self.kernel();
        (k.vo, k.max, k.mem)
    }

    /// Changes the kernel's side (another program, a reboot, a test's setup)
    /// and prints the files again.
    pub fn set(&self, f: impl FnOnce(&mut Kernel)) {
        f(&mut self.kernel());
        self.print();
    }

    fn print(&self) {
        let k = self.kernel();
        put(&self.dev.join(OD_FILE), &k.table());
        put(&self.dev.join(LEVEL_FILE), &format!("{}\n", k.level));
    }

    /// A backend on this card, with `book` as its record of the boot.
    pub fn open(&self, book: Arc<Book>) -> AmdOdBackend {
        let kernel = Arc::clone(&self.kernel);
        let dev = self.dev.clone();
        AmdOdBackend::open_at(
            &self.root,
            Box::new(move |path, text| {
                let mut k = kernel.lock().unwrap();
                let file = path.file_name().unwrap().to_string_lossy().into_owned();
                let out = k.take(&file, text);
                put(&dev.join(OD_FILE), &k.table());
                put(&dev.join(LEVEL_FILE), &format!("{}\n", k.level));
                out
            }),
            book,
        )
        .unwrap()
    }

    /// The texts written, in order.
    pub fn sent(&self) -> Vec<String> {
        self.kernel().sent.iter().map(|(_, t)| t.clone()).collect()
    }

    /// Forgets the writes so far.
    pub fn clear_sent(&self) {
        self.kernel().sent.clear();
    }

    /// A book on disk in this card's folder for boot `boot`: a new one is
    /// what a restart of Candela in that boot reads.
    pub fn book(&self, boot: &str) -> Arc<Book> {
        Arc::new(Book::at(Some(self.root.join("state").join(crate::amd_od::book::FILE)), Some(boot.to_string())))
    }
}

impl Drop for FakeAmdCard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
