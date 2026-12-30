//! A device to practise on: it takes every message and answers from a list in the
//! package (`practice/<product>.json`), so a module can be written and shown before
//! there is a device, or without one at hand. Candela's demo and the kit use it; a real
//! device's package may leave the file out.
//!
//! `when` is how a sent message starts, with its report id (0 if the device has none).
//! `answer` is what the module gets, as from a real device: with the report id only if the
//! device has report ids.
//!
//! ```json
//! [ { "when": "00 81", "answer": "81 01 03 00" },
//!   { "feature": "05", "answer": "05 01 02 03" } ]
//! ```

use crate::messages::bytes;
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_util::HidIo;
use serde::Deserialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// The end of a practice device's id.
pub const ID: &str = ":practice";

/// The package's file with a product's answers.
pub fn file_name(product: &str) -> String {
    format!("practice/{product}.json")
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    /// How a message that is answered starts.
    #[serde(default)]
    when: Option<String>,
    /// Or the id of a feature report that is read.
    #[serde(default)]
    feature: Option<String>,
    answer: String,
}

/// The device.
#[derive(Clone, Debug, Default)]
pub struct Practice {
    /// Starts of messages and the input reports they are answered with.
    answers: Vec<(Vec<u8>, Vec<u8>)>,
    features: Vec<(u8, Vec<u8>)>,
    waiting: VecDeque<Vec<u8>>,
    /// The last messages it got, the newest last.
    pub got: Arc<Mutex<VecDeque<Vec<u8>>>>,
}

/// Messages kept in [`Practice::got`].
pub const KEPT: usize = 200;

impl Practice {
    /// Reads the answers; none without a file.
    pub fn new(json: Option<&[u8]>) -> Result<Self, String> {
        let list: Vec<Answer> = match json {
            Some(json) => serde_json::from_slice(json).map_err(|e| format!("practice: {e}"))?,
            None => Vec::new(),
        };
        let mut device = Self::default();
        for a in list {
            let answer = bytes(&a.answer).map_err(|e| format!("practice: {e}"))?;
            match (a.when, a.feature) {
                (Some(when), None) => device.answers.push((bytes(&when).map_err(|e| format!("practice: {e}"))?, answer)),
                (None, Some(id)) => match bytes(&id).as_deref() {
                    Ok([id]) => device.features.push((*id, answer)),
                    _ => return Err(format!("practice: feature {id:?} is one byte, the report id")),
                },
                _ => return Err("practice: each answer has either when or feature".into()),
            }
        }
        Ok(device)
    }

    fn take(&mut self, data: &[u8]) {
        if let Some((_, answer)) = self.answers.iter().find(|(when, _)| data.starts_with(when)) {
            self.waiting.push_back(answer.clone());
        }
        let mut got = self.got.lock().unwrap_or_else(|e| e.into_inner());
        if got.len() >= KEPT {
            got.pop_front();
        }
        got.push_back(data.to_vec());
    }
}

fn copy(from: &[u8], to: &mut [u8]) -> usize {
    let n = from.len().min(to.len());
    to[..n].copy_from_slice(&from[..n]);
    n
}

impl HidIo for Practice {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.take(data);
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _: i32) -> DeviceResult<usize> {
        self.waiting.pop_front().map(|a| copy(&a, buf)).ok_or(DeviceError::Timeout)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.take(data);
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let id = buf.first().copied().unwrap_or_default();
        self.features.iter().find(|(i, _)| *i == id).map(|(_, a)| copy(a, buf)).ok_or(DeviceError::Timeout)
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.read_timeout(buf, 0)
    }

    fn send_output_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.take(data);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_answers_from_its_list() {
        let json = br#"[{ "when": "00 81", "answer": "00 81 07" }, { "feature": "05", "answer": "05 09" }]"#;
        let mut d = Practice::new(Some(json)).unwrap();
        let mut buf = [0u8; 8];
        d.write(&[0, 0xA0]).unwrap();
        assert!(matches!(d.read_timeout(&mut buf, 10), Err(DeviceError::Timeout)));
        d.write(&[0, 0x81, 1]).unwrap();
        assert_eq!(d.read_timeout(&mut buf, 10).unwrap(), 3);
        assert_eq!(buf[..3], [0, 0x81, 7]);
        buf[0] = 5;
        assert_eq!(d.get_feature_report(&mut buf).unwrap(), 2);
        assert_eq!(d.got.lock().unwrap().len(), 2);
        assert!(Practice::new(Some(b"[{ \"answer\": \"00\" }]")).is_err());
        assert!(Practice::new(None).is_ok());
    }
}
