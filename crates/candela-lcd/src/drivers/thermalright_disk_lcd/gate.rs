//! The allow-list: the only four things that can be said to the disk a screen shows
//! up as. [`Block::new`] is the one place where a SCSI command block is made, from one
//! of the four [`Command`]s; what talks to the system ([`Disk`]) takes nothing but a
//! [`Block`], and nothing outside this file can make one.
//!
//! So no SCSI read, write, format, mode or start/stop command can go out, and none of
//! those of section 11 of the description: `F5 01 02` to `F5 01 04` and `F5 05`, which
//! write the screen's flash, `F5 41 50 49 58`, the chip maker's, or any other `F5`.

use candela_core::{DeviceError, DeviceResult};

/// Bytes of the answers to the two questions.
pub const INQUIRY_LEN: usize = 36;
pub const POLL_LEN: usize = 57_600;
/// Bytes that go with a begin, all of them zero.
pub const BEGIN_LEN: usize = 57_600;

/// The pictures the screens take, by their size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    P240x240,
    P320x240,
    P320x320,
}

impl Picture {
    /// The bytes of each piece it is sent in.
    pub fn pieces(self) -> &'static [usize] {
        match self {
            Picture::P240x240 => &[57_600, 57_600],
            Picture::P320x240 => &[57_600, 57_600, 38_400],
            Picture::P320x320 => &[65_536, 65_536, 65_536, 8_192],
        }
    }
}

/// Everything this driver can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// SCSI's ordinary question what a disk is. Reads.
    Inquiry,
    /// The maker's question which screen it is. Reads.
    Poll,
    /// Once, before the first picture.
    Begin,
    /// One piece of a picture, counted from 0.
    Piece { of: Picture, index: u8 },
}

/// A command block with the data that goes with it, both checked.
pub struct Block<'a> {
    bytes: [u8; 16],
    /// How many of them count.
    len: usize,
    reads: bool,
    poll: bool,
    data: &'a mut [u8],
}

impl<'a> Block<'a> {
    /// The block for `command`. `data` takes the answer to a question and is sent with
    /// the other two; it must be exactly as long as the description says.
    pub fn new(command: Command, data: &'a mut [u8]) -> DeviceResult<Self> {
        let refused =
            |why: &str| DeviceError::Protocol(format!("refusing to send {command:?}: {why}"));
        let (start, reads, wanted) = match command {
            Command::Inquiry => ([0x12, 0, 0, 0], true, INQUIRY_LEN),
            Command::Poll => ([0xF5, 0, 0, 0], true, POLL_LEN),
            Command::Begin => ([0xF5, 1, 0, 0], false, BEGIN_LEN),
            Command::Piece { of, index } => {
                let len = of.pieces().get(usize::from(index));
                let len = *len.ok_or_else(|| refused("the picture has no such piece"))?;
                ([0xF5, 1, 1, index], false, len)
            }
        };
        if data.len() != wanted {
            return Err(refused(&format!("{} bytes, not {wanted}", data.len())));
        }
        if command == Command::Begin && data.iter().any(|&b| b != 0) {
            return Err(refused("not all zeros"));
        }
        let mut bytes = [0; 16];
        bytes[..4].copy_from_slice(&start);
        let len = if command == Command::Inquiry {
            // SCSI's own six bytes, on Windows too (section 14, question 23).
            bytes[4] = INQUIRY_LEN as u8;
            6
        } else {
            bytes[12..].copy_from_slice(&(wanted as u32).to_le_bytes());
            16
        };
        Ok(Self {
            bytes,
            len,
            reads,
            poll: command == Command::Poll,
            data,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The data comes from the screen; otherwise it goes there.
    pub fn reads(&self) -> bool {
        self.reads
    }

    pub fn data(&mut self) -> &mut [u8] {
        self.data
    }

    /// Judges the block once the system has carried it out: an error unless every status
    /// is 0. The poll alone may end with [`RESET`]; whether its answer came, the answer
    /// itself says. Bytes left over are only logged, as nobody knows what a screen
    /// reports there (section 14, question 22).
    pub fn finished(&self, report: Report) -> DeviceResult<()> {
        let Report {
            status,
            way,
            driver,
            left,
        } = report;
        if left != 0 {
            tracing::debug!("Thermalright disk screen: {left} bytes left over");
        }
        if self.poll && status == 0 && way == RESET {
            // Which driver status Linux gives beside it isn't known either.
            tracing::debug!("the poll ended as on real screens: {report:?}");
            return Ok(());
        }
        if (status, way, driver) == (0, 0, 0) {
            return Ok(());
        }
        Err(DeviceError::Io(if cfg!(windows) && way != 0 {
            std::io::Error::from_raw_os_error(way as i32).to_string()
        } else {
            format!("refused with status {status:02x}, {way:02x}, {driver:02x}")
        }))
    }
}

/// What the system reports about a block it has carried out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    /// The disk's own status.
    pub status: u8,
    /// How the way there and back went, 0 for well: Linux' host status, the error of
    /// Windows' call.
    pub way: u32,
    /// Linux' driver status.
    pub driver: u16,
    /// Bytes of the data that didn't go over, where the system says so.
    pub left: i64,
}

/// [`Report::way`] at the end of the poll on real screens: the system misses the end of
/// the command and resets the USB link, although the whole answer came (section 3).
pub const RESET: u32 = if cfg!(windows) { 121 } else { 7 };

/// An open disk. In tests, a recording.
pub trait Disk: Send {
    /// Sends one block and waits until it is done; [`Block::finished`] says whether it
    /// went well.
    fn run(&mut self, block: Block<'_>) -> DeviceResult<()>;
}
