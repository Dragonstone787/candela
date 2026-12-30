//! The saved bytes of every header Candela took over (7.3 step 3), in a file next
//! to the configuration. A record is written before the first write to its
//! header and deleted after a successful hand-back (7.5); whatever is left after a
//! crash is handed back on the next start (7.6).
//!
//! The file is rewritten as a whole through a temporary file, and removed when it
//! holds no record. A file that can't be read is left where it is (renamed aside
//! when it can't be parsed), never overwritten blindly.

use super::chips::{BoardName, EcMap};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What a header was before Candela took it over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Saved {
    /// Nuvoton classic: the whole mode byte and the manual duty byte.
    Nuvoton { mode: u8, duty: u8 },
    /// ITE: the control byte, the duty byte and, for outputs 1 to 3, the output's
    /// bit of register 0x13.
    Ite {
        control: u8,
        duty: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        main_bit: Option<bool>,
    },
    /// Linux: `pwmN_enable` and `pwmN`.
    Sysfs { enable: i64, pwm: u8 },
    /// The EC layout (7.3.3.1, open question 47 point 6): the channel (from 0),
    /// the map, its manual bit and command byte, and the customer id the map came
    /// from. The board's name is the record's [`Record::board`].
    Ec {
        map: EcMap,
        channel: u8,
        manual: bool,
        command: u8,
        customer: u16,
    },
}

/// One header taken over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    /// The chip's name and id (Nuvoton: id << 8 | revision; ITE: the id word).
    pub chip: String,
    pub id: u16,
    /// Windows: the hardware monitor's base. Linux: the base the platform device
    /// is named after, or 0.
    pub base: u16,
    /// The output number, from 1.
    pub header: u8,
    pub saved: Saved,
    /// `false`: the header was in manual mode already when Candela took it over,
    /// so these are not the BIOS's settings (7.3.1 step 2).
    pub bios: bool,
    /// The lowest duty byte Candela writes to it (a pump's floor; 0 for fans).
    pub lowest: u8,
    /// Linux: the hwmon device's name and its device folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Windows: the port pair (0: 0x2E/0x2F, 1: 0x4E/0x4F). Records of older
    /// versions have none; their chip is looked for at both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u8>,
    /// EC layout: the board's maker and name as SMBIOS gave them at the take-over,
    /// which the crash recovery must find again (7.3.3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<BoardName>,
}

impl Record {
    /// The same header of the same chip.
    pub(crate) fn same_header(&self, other: &Record) -> bool {
        self.id == other.id
            && self.base == other.base
            && self.header == other.header
            && self.device == other.device
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct FileBody {
    #[serde(default)]
    headers: Vec<Record>,
}

/// The records file.
#[derive(Clone, Debug)]
pub(crate) struct RecordFile {
    path: PathBuf,
}

impl RecordFile {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Every record; none when the file is missing or can't be read.
    #[cfg(test)]
    pub(crate) fn load(&self) -> Vec<Record> {
        self.load_checked().unwrap_or_default()
    }

    /// Every record; none when the file is missing, an error when it is there but
    /// can't be read (then nothing can be handed back: open question 45). A file
    /// that can't be parsed is renamed aside (`.bad`) and logged, so that it is
    /// neither lost nor trusted.
    pub(crate) fn load_checked(&self) -> Result<Vec<Record>, String> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                tracing::warn!("motherboard fans: can't read {}: {e}", self.path.display());
                return Err(format!("{} can't be read ({e})", self.path.display()));
            }
        };
        match serde_json::from_str::<FileBody>(&text) {
            Ok(body) => Ok(body.headers),
            Err(e) => {
                let aside = self.path.with_extension("json.bad");
                tracing::warn!(
                    "motherboard fans: {} can't be read ({e}); moved to {}",
                    self.path.display(),
                    aside.display()
                );
                let _ = candela_core::files::rename(&self.path, &aside);
                Err(format!(
                    "{} can't be read ({e}); it was moved to {}",
                    self.path.display(),
                    aside.display()
                ))
            }
        }
    }

    fn store(&self, headers: Vec<Record>) -> Result<(), String> {
        if headers.is_empty() {
            return match candela_core::files::remove(&self.path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("can't remove {}: {e}", self.path.display())),
            };
        }
        let text =
            serde_json::to_string_pretty(&FileBody { headers }).map_err(|e| e.to_string())?;
        candela_core::files::write(&self.path, text.as_bytes())
            .map_err(|e| format!("can't save the header's settings to {}: {e}", self.path.display()))
    }

    /// Adds `record`, replacing the same header's. A file that can't be read is an
    /// error: writing it anew would lose the other headers' records.
    pub(crate) fn put(&self, record: Record) -> Result<(), String> {
        let mut all = self.load_checked()?;
        all.retain(|r| !r.same_header(&record));
        all.push(record);
        self.store(all)
    }

    /// Removes the record of `record`'s header.
    pub(crate) fn remove(&self, record: &Record) -> Result<(), String> {
        let mut all = self.load_checked()?;
        let before = all.len();
        all.retain(|r| !r.same_header(record));
        if all.len() == before {
            return Ok(());
        }
        self.store(all)
    }

    /// The record of this header, if any; an error when the file can't be read.
    pub(crate) fn find(
        &self,
        id: u16,
        base: u16,
        header: u8,
        device: Option<&str>,
    ) -> Result<Option<Record>, String> {
        Ok(self.load_checked()?.into_iter().find(|r| {
            r.id == id && r.base == base && r.header == header && r.device.as_deref() == device
        }))
    }
}
