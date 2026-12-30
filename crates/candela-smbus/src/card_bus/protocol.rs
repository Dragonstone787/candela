//! What the service and its card bus process say to each other: one JSON object per
//! line, on the process's stdin and stdout.
//!
//! The process says [`Hello`] first. Then every [`Request`] gets one [`Answer`], in
//! turn: the service sends the next request only once it has the answer.

use crate::bus::{Op, Reply};
use crate::pci::{PciAddress, PciIds};
use candela_core::DeviceError;
use serde::{Deserialize, Serialize};

/// Goes up with every change to the lines below.
pub const PROTOCOL: u32 = 1;

/// The process's first line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// Candela's version: an update may have changed the program file under a
    /// running service.
    pub version: String,
    /// Why it can't work (no NVAPI); it ends then.
    pub trouble: Option<String>,
}

impl Hello {
    pub fn new(trouble: Option<String>) -> Self {
        Self { protocol: PROTOCOL, version: env!("CARGO_PKG_VERSION").into(), trouble }
    }

    /// Whether the service can work with the process that said this.
    pub fn check(self) -> Result<(), String> {
        if let Some(trouble) = self.trouble {
            return Err(trouble);
        }
        let own = Self::new(None);
        if (self.protocol, &self.version) != (own.protocol, &own.version) {
            return Err(format!(
                "the program file is another version's ({}, this is {}): restart Candela",
                self.version, own.version
            ));
        }
        Ok(())
    }
}

/// The graphics card a request is for, as the service's NVAPI lists it. Its handle
/// means nothing in another process, so the card bus process finds the card again.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// NVAPI's index.
    pub index: usize,
    pub ids: Option<PciIds>,
    pub address: Option<PciAddress>,
}

impl Card {
    /// Whether `other`, a card of the process's own list, is this one: at the same
    /// PCI address (without one: with the same index) and with the same ids.
    pub fn is(&self, other: &Card) -> bool {
        self.ids == other.ids
            && match self.address {
                Some(_) => self.address == other.address,
                None => other.address.is_none() && self.index == other.index,
            }
    }

    /// For messages.
    pub fn place(&self) -> String {
        match self.address {
            Some(a) => format!("PCI {a}"),
            None => format!("NVAPI's card {}", self.index),
        }
    }
}

/// A whole sequence for one card's I²C port ([`crate::bus::Bus::execute_all`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// The answer repeats it.
    pub id: u64,
    pub card: Card,
    /// `NV_I2C_SPEED` of every transfer.
    pub speed: u32,
    pub ops: Vec<Op>,
}

/// What became of the request `id`: every reply, or why it stopped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub id: u64,
    pub result: Result<Vec<Reply>, Failure>,
}

/// A [`DeviceError`] on its way through the pipe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Failure {
    Io(String),
    Timeout,
    Protocol(String),
    Unsupported(String),
    /// With the reason, where NVAPI gave one ([`crate::bus::Bus::lost_because`]).
    Disconnected(Option<String>),
    NotAnswering(String),
}

impl Failure {
    /// `lost`: why the bus was lost, for [`DeviceError::Disconnected`].
    pub fn new(e: DeviceError, lost: Option<String>) -> Self {
        match e {
            DeviceError::Io(m) => Self::Io(m),
            DeviceError::Timeout => Self::Timeout,
            DeviceError::Protocol(m) => Self::Protocol(m),
            DeviceError::Unsupported(m) => Self::Unsupported(m),
            DeviceError::Disconnected => Self::Disconnected(lost),
            DeviceError::NotAnswering(m) => Self::NotAnswering(m),
        }
    }

    /// The error a driver gets.
    pub fn error(self) -> DeviceError {
        match self {
            Self::Io(m) => DeviceError::Io(m),
            Self::Timeout => DeviceError::Timeout,
            Self::Protocol(m) => DeviceError::Protocol(m),
            Self::Unsupported(m) => DeviceError::Unsupported(m),
            Self::Disconnected(_) => DeviceError::Disconnected,
            Self::NotAnswering(m) => DeviceError::NotAnswering(m),
        }
    }
}

/// `message` as its line. (Nothing in these types can fail to become JSON.)
pub fn line(message: &impl Serialize) -> Vec<u8> {
    let mut line = serde_json::to_vec(message).unwrap_or_default();
    line.push(b'\n');
    line
}
