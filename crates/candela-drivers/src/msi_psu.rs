//! MSI's digital power supplies (MEG Ai and MPG Ai TS): readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in [`docs/protocols/msi-psu.md`](../../../docs/protocols/msi-psu.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: the voltages, currents, power, efficiency, temperature and fan
//! speed of the MEG Ai1000P, Ai1300P and Ai1600(T) and the MPG Ai1300TS and
//! Ai1600TS; of the TS models also the current of each pin of their two 12V-2x6
//! connectors, and a warning when the power supply finds one overloaded.
//!
//! The protocol in short: 64-byte HID reports without a report id. A hello
//! (`FA 51`, answered with the model's name), then one table of 16-bit numbers
//! (`51 E0`) and, on the TS models, the connectors' state (`51 C1`) once a second.
//!
//! The quirks:
//!
//! - **Nothing is set.** Fan mode, zero fan, protection and the buzzer are settings
//!   the known way saves. [`allowed`], asked right before the only write, knows the
//!   three requests above, letter for letter, and nothing that starts with `50`.
//! - The table's layout depends on the model and can't be told from the data, so the
//!   name has to fit the USB id.
//! - A refusal has `FE` as its first or second byte. Further on it is data: 11.96875 V
//!   is `FE D2`.
//! - MSI's programs share a lock for the request and its answer; Candela takes it.
//! - The mains voltage (`51 20`) isn't asked for: its number form isn't described
//!   (question 4).

use crate::corsair_guard::Guard;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::{refused, report_len};
use crate::read_only::{ReadOnly, Source, answer, describe, drain, report_descriptor, sensor};
use crate::{Opened, SupportedDevice, device_nodes};
use candela_core::{
    Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorKind, SensorReading, Weight,
};
use hidapi::HidApi;
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "msi_psu";
const VENDOR: &str = "MSI";
const VID: u16 = 0x0DB0;

/// A report without an id, and as written: the id 0 in front (section 3).
const REPORT: usize = 64;
const WRITTEN: usize = REPORT + 1;
/// Section 3.
const ANSWER: Duration = Duration::from_millis(250);
/// The lock MSI's programs hold around a request and its answer.
const LOCK: &str = "Global\\MSI_PSU_Mutex";
const LOCK_MS: u32 = 500;

const HELLO: [u8; 2] = [0xFA, 0x51];
const TABLE: [u8; 2] = [0x51, 0xE0];
const CONNECTORS: [u8; 2] = [0x51, 0xC1];
const REFUSED: u8 = 0xFE;
/// Where the state of the two connectors is (section 4.4).
const CONNECTOR_AT: [usize; 2] = [2, 23];

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: Some(0xFF00),
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Only these ids: another model's table may be laid out in another way.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0xE749, "MEG Ai1000P"),
    entry(0x56D4, "MEG Ai1300P"),
    entry(0xC9EB, "MEG Ai1600 / Ai1600T"),
    entry(0xAA6F, "MPG Ai1300TS"),
    entry(0x808C, "MPG Ai1600TS"),
];

/// How a model's table is laid out (section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Five 12 V rails.
    A,
    B,
    /// The pins of two 12V-2x6 connectors.
    C,
}

/// A model's table and what its name has to contain.
#[derive(Clone, Copy, Debug)]
struct Model {
    form: Form,
    name: &'static str,
}

fn model(pid: u16) -> Option<Model> {
    let (form, name) = match pid {
        0xE749 => (Form::A, "AI1000P"),
        0x56D4 => (Form::A, "AI1300P"),
        0xC9EB => (Form::B, "AI1600"),
        0xAA6F => (Form::C, "AI1300TS"),
        0x808C => (Form::C, "AI1600TS"),
        _ => return None,
    };
    Some(Model { form, name })
}

impl Model {
    /// Whether the power supply names itself as its USB id says.
    fn is_named(self, name: &str) -> bool {
        let plain: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        // "Ai1600TS" also contains "Ai1600".
        plain.contains(self.name) && (self.form == Form::C || !plain.contains("TS"))
    }
}

fn message(command: [u8; 2]) -> [u8; WRITTEN] {
    let mut m = [0; WRITTEN];
    m[1..3].copy_from_slice(&command);
    m
}

/// The allow-list: whole messages.
fn allowed(m: &[u8]) -> Result<(), String> {
    [HELLO, TABLE, CONNECTORS]
        .iter()
        .any(|&c| m == message(c))
        .then_some(())
        .ok_or_else(|| refused(m, "not one of the three questions"))
}

/// Section 4.3: five bits of exponent, eleven of value, both with a sign.
fn number(bytes: [u8; 2]) -> f64 {
    let raw = i16::from_le_bytes(bytes);
    let exponent = raw >> 11;
    let value = (raw << 5) >> 5;
    f64::from(value) * 2f64.powi(i32::from(exponent))
}

/// One value of the table: the word it is in, its key, kind and label.
type Row = (usize, String, SensorKind, String);

fn rows(form: Form) -> Vec<Row> {
    use SensorKind::{Current, Fan, Load, Power, Temperature, Voltage};
    let row =
        |w: usize, key: &str, kind, label: &str| (w, key.to_string(), kind, label.to_string());
    let rail = |w, key: &str, label: &str| {
        [
            row(w, &format!("{key}_volts"), Voltage, label),
            row(w + 1, &format!("{key}_amps"), Current, label),
        ]
    };
    let mut out = Vec::new();
    let whole = match form {
        Form::A => {
            for n in 0..5 {
                let (key, label) = (format!("12v_{}", n + 1), format!("12 V rail {}", n + 1));
                out.extend(rail(2 * n, &key, &label));
            }
            out.extend(rail(10, "12v", "12 V"));
            out.extend(rail(12, "5v", "5 V"));
            out.extend(rail(14, "3v3", "3.3 V"));
            16
        }
        Form::B => {
            out.extend(rail(0, "12v", "12 V"));
            out.extend(rail(2, "5v", "5 V"));
            out.extend(rail(4, "3v3", "3.3 V"));
            6
        }
        Form::C => {
            for (n, key, label) in [(0, "12v", "12 V"), (1, "5v", "5 V"), (2, "3v3", "3.3 V")] {
                out.push(row(n, &format!("{key}_amps"), Current, label));
                out.push(row(19 + n, &format!("{key}_volts"), Voltage, label));
            }
            for pin in 0..12 {
                let (plug, n) = (pin / 6 + 1, pin % 6 + 1);
                let label = format!("Connector {plug} pin {n}");
                out.push(row(3 + pin, &format!("plug{plug}_pin{n}"), Current, &label));
            }
            15
        }
    };
    out.push(row(whole, "power", Power, "Output"));
    out.push(row(whole + 1, "efficiency", Load, "Efficiency"));
    out.push(row(whole + 2, "temperature", Temperature, "Temperature"));
    out.push(row(whole + 3, "fan", Fan, "Fan"));
    out
}

/// The values of an answer to [`TABLE`] with their rows; `None` when they can't be
/// true (section 5).
fn table(form: Form, r: &[u8]) -> Option<Vec<(Row, f64)>> {
    let values: Vec<(Row, f64)> = rows(form)
        .into_iter()
        .map(|row| {
            let at = 2 + 2 * row.0;
            Some((row, number([*r.get(at)?, *r.get(at + 1)?])))
        })
        .collect::<Option<_>>()?;
    let of = |key: &str| values.iter().find(|(r, _)| r.1 == key).map(|v| v.1);
    let sane = (9.0..=15.0).contains(&of("12v_volts")?) && of("temperature")? <= 150.0;
    sane.then_some(values)
}

/// What the power supply says of a connector (section 4.4).
fn trouble(state: u8) -> Option<&'static str> {
    match state {
        1 => Some("one pin carries more than its limit"),
        2 => Some("its pins carry uneven currents"),
        3 => Some("it carries more than its limit"),
        _ => None,
    }
}

struct Supply<I> {
    io: I,
    guard: Guard,
    info: DeviceInfo,
    model: Model,
    /// It was greeted since it was opened, woken or last failed.
    greeted: bool,
    values: Vec<(Row, f64)>,
    connectors: [u8; 2],
    /// It refused the connectors' state twice: not asked again.
    no_connectors: bool,
}

impl<I: HidIo> Supply<I> {
    fn open(io: I, guard: Guard, model: Model, info: DeviceInfo) -> DeviceResult<Self> {
        let mut s = Self {
            io,
            guard,
            info,
            model,
            greeted: false,
            values: Vec::new(),
            connectors: [0; 2],
            no_connectors: model.form != Form::C,
        };
        s.read()?;
        Ok(s)
    }

    /// Sends a question and waits for its answer; `None`: refused.
    fn ask(&mut self, command: [u8; 2]) -> DeviceResult<Option<Vec<u8>>> {
        let _held = self.guard.lock(LOCK_MS).ok_or(DeviceError::Timeout)?;
        drain(&mut self.io)?;
        let m = message(command);
        allowed(&m).map_err(DeviceError::Protocol)?;
        self.io.write(&m)?;
        answer(&mut self.io, ANSWER, |r| {
            if r.starts_with(&command) {
                Some(Some(r.to_vec()))
            } else {
                // A refusal, not another program's answer.
                r.iter().take(2).any(|&b| b == REFUSED).then_some(None)
            }
        })
    }

    /// Says hello and checks that it is the model its USB id stands for.
    fn greet(&mut self) -> DeviceResult<()> {
        let reply = self
            .ask(HELLO)?
            .ok_or_else(|| DeviceError::Protocol("the power supply refuses the hello".into()))?;
        let name: String = reply[2..]
            .iter()
            .take_while(|b| b.is_ascii_graphic() || **b == b' ')
            .map(|&b| char::from(b))
            .collect();
        if !self.model.is_named(&name) {
            return Err(DeviceError::Unsupported(format!(
                "the power supply calls itself {name:?}, which doesn't fit its USB id; it isn't read"
            )));
        }
        self.greeted = true;
        Ok(())
    }

    /// A question, asked once more after a hello if it is refused (section 5).
    fn ask_twice(&mut self, command: [u8; 2]) -> DeviceResult<Option<Vec<u8>>> {
        if let Some(r) = self.ask(command)? {
            return Ok(Some(r));
        }
        self.greet()?;
        self.ask(command)
    }

    fn round(&mut self) -> DeviceResult<()> {
        if !self.greeted {
            self.greet()?;
        }
        let r = self.ask_twice(TABLE)?.ok_or_else(|| {
            DeviceError::Protocol("the power supply refuses its table of readings".into())
        })?;
        self.values = table(self.model.form, &r).unwrap_or_else(|| {
            tracing::debug!("{}: a table that can't be true", self.info.name);
            Vec::new()
        });
        if !self.no_connectors {
            match self.ask_twice(CONNECTORS)? {
                Some(r) => self.connectors = CONNECTOR_AT.map(|at| r.get(at).copied().unwrap_or(0)),
                None => {
                    tracing::info!("{}: it doesn't tell its connectors' state", self.info.name);
                    self.no_connectors = true;
                }
            }
        }
        Ok(())
    }
}

impl<I: HidIo> Source for Supply<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        vec!["Untested. Candela only reads the power supply; set it up in MSI Center.".into()]
    }

    fn wake(&mut self) -> DeviceResult<()> {
        self.greeted = false;
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        let done = self.round();
        if done.is_err() {
            // Section 7: a hello before the next question. Old states don't stay.
            self.greeted = false;
            self.connectors = [0; 2];
        }
        done
    }

    fn sensors(&self) -> Vec<SensorReading> {
        self.values
            .iter()
            .map(|((_, key, kind, label), v)| sensor(&self.info, key, *kind, label.clone(), *v))
            .collect()
    }

    fn warning(&self) -> Option<String> {
        let found: Vec<String> = (1..)
            .zip(self.connectors)
            .filter_map(|(n, state)| Some(format!("12V-2x6 connector {n}: {}.", trouble(state)?)))
            .collect();
        (!found.is_empty()).then(|| found.join(" "))
    }

    fn warning_weight(&self) -> Weight {
        // More than a pin's or the connector's limit; uneven currents are a hint.
        if self.connectors.iter().any(|&c| matches!(c, 1 | 3)) { Weight::Danger } else { Weight::Hint }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.connectors = [0; 2];
        Ok(())
    }
}

/// Opens a power supply whose reports and name fit its USB id.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let model = model(found.product_id())
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(found.product_id()))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    if let Some(why) = device_nodes::kernel_has_it(&found.path().to_string_lossy()) {
        return Err(why);
    }
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let id = hid_util::device_id(DRIVER, found);
    let mut info = describe(
        found,
        id,
        (VENDOR, entry.name),
        DeviceKind::PowerSupply,
        DRIVER,
    );
    // Section 4.4: its serial number isn't kept.
    info.serial = None;
    let supply = Supply::open(io, Guard::named(LOCK, VENDOR), model, info)
        .map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(supply)))
}

/// 64 bytes both ways without a report id (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, 0));
    if lens != [Some(WRITTEN); 2] {
        return Err(format!(
            "its reports ({lens:?}) aren't an MSI power supply's; Candela sends nothing to it"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, value, written};

    /// "MPG Ai1300TS".
    const NAME: &str = "FA 51 4D 50 47 20 41 69 31 33 30 30 54 53";
    /// Captured on an Ai1300TS.
    const FORM_C: &str = "51 E0 41 F0 63 E0 13 E0 00 E0 00 E0 00 E0 00 E0 00 E0 00 E0 00 E0 \
                          00 E0 00 E0 00 E0 00 E0 00 E0 73 08 C0 EA 34 00 00 10 06 D3 84 CA AA C9";

    fn supply<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send>(
        pid: u16,
        rule: F,
    ) -> DeviceResult<Supply<Answering<F>>> {
        let io = Answering {
            mock: MockIo::new(),
            rule,
        };
        Supply::open(io, Guard::none(), model(pid).unwrap(), test_info(DRIVER))
    }

    fn ts(m: &[u8], state: &str) -> Vec<Vec<u8>> {
        match &m[1..3] {
            [0xFA, 0x51] => vec![packet(NAME, 64)],
            [0x51, 0xE0] => vec![packet(FORM_C, 64)],
            [0x51, 0xC1] => vec![packet(state, 64)],
            _ => Vec::new(),
        }
    }

    #[test]
    fn numbers_match_the_examples() {
        for (hex, n) in [
            ([0xFE, 0xD2], 11.96875),
            ([0x41, 0xF0], 16.25),
            ([0x73, 0x08], 230.0),
            ([0x00, 0x10], 0.0),
            ([0xFF, 0x07], -1.0),
        ] {
            assert_eq!(number(hex), n, "{hex:02X?}");
        }
    }

    #[test]
    fn a_ts_model_is_opened_and_read_with_the_golden_packets() {
        let s = supply(0xAA6F, |m| ts(m, "51 C1")).unwrap();
        let mut d = ReadOnly::new(s);
        d.start().unwrap();
        let s = d.sensor_readings();
        for (key, v) in [
            ("12v_amps", 16.25),
            ("5v_amps", 6.1875),
            ("3v3_amps", 1.1875),
            ("plug1_pin1", 0.0),
            ("plug2_pin6", 0.0),
            ("power", 230.0),
            ("efficiency", 88.0),
            ("temperature", 52.0),
            ("fan", 0.0),
            ("12v_volts", 12.09375),
            ("5v_volts", 5.03125),
            ("3v3_volts", 3.328125),
        ] {
            assert_eq!(value(&s, key), Some(v), "{key}");
        }
        assert_eq!(s.len(), 22);
        assert_eq!(d.warning(), None);
        let (hello, table, plugs) = (
            written("FA 51", 64),
            written("51 E0", 64),
            written("51 C1", 64),
        );
        let round = [table.clone(), plugs.clone()];
        let mut want = vec![hello.clone()];
        want.extend(round.clone());
        want.extend(round);
        assert_eq!(d.source.io.mock.writes(), want);
        // Stopping sends nothing; after a sleep the hello comes first again.
        d.source.io.mock.clear();
        d.stop().unwrap();
        assert!(d.source.io.mock.writes().is_empty());
        d.start().unwrap();
        assert_eq!(d.source.io.mock.writes(), [hello, table, plugs]);
    }

    #[test]
    fn an_overloaded_connector_is_a_warning() {
        let mut state = packet("51 C1", 64);
        (state[2], state[23]) = (1, 3);
        let hex: String = state.iter().map(|b| format!("{b:02X} ")).collect();
        let s = supply(0xAA6F, |m| ts(m, &hex)).unwrap();
        let w = s.warning().unwrap();
        assert!(w.contains("connector 1: one pin") && w.contains("connector 2: it carries"));
        assert_eq!(s.warning_weight(), Weight::Danger);
        // Uneven currents alone are a hint.
        let mut state = packet("51 C1", 64);
        state[2] = 2;
        let hex: String = state.iter().map(|b| format!("{b:02X} ")).collect();
        let s = supply(0xAA6F, |m| ts(m, &hex)).unwrap();
        assert!(s.warning().is_some());
        assert_eq!(s.warning_weight(), Weight::Hint);
    }

    #[test]
    fn a_refusal_is_told_from_the_data() {
        // Rail 1 of an Ai1300P at 11.96875 V: FE is data there.
        let mut form_a = packet("51 E0 FE D2", 64);
        form_a[2 + 20..2 + 22].copy_from_slice(&[0x06, 0xD3]);
        let mut refusals = 0;
        let s = supply(0x56D4, |m| match &m[1..3] {
            [0xFA, 0x51] => vec![{
                let mut r = vec![0xFA, 0x51];
                r.extend(b"MEG Ai1300P");
                r.resize(64, 0);
                r
            }],
            // The first question is refused, as before a hello; the second isn't.
            [0x51, 0xE0] if refusals == 0 => {
                refusals += 1;
                vec![packet("51 FE", 64)]
            }
            [0x51, 0xE0] => vec![form_a.clone()],
            other => panic!("{other:02X?}"),
        })
        .unwrap();
        assert_eq!(value(&s.sensors(), "12v_1_volts"), Some(11.96875));
        assert_eq!(value(&s.sensors(), "12v_volts"), Some(12.09375));
        // The connectors' state isn't asked for on this model.
        let (hello, table) = (written("FA 51", 64), written("51 E0", 64));
        assert_eq!(
            s.io.mock.writes(),
            [hello.clone(), table.clone(), hello, table]
        );
    }

    #[test]
    fn a_register_it_refuses_twice_is_not_asked_again() {
        let mut s = supply(0xAA6F, |m| ts(m, "00 FE")).unwrap();
        assert!(s.no_connectors && !s.sensors().is_empty());
        s.io.mock.clear();
        s.read().unwrap();
        assert_eq!(s.io.mock.writes(), [written("51 E0", 64)]);
    }

    #[test]
    fn another_programs_answers_are_skipped() {
        let s = supply(0xAA6F, |m| {
            let mut r = vec![packet("51 10 4D", 64)];
            r.extend(ts(m, "51 C1"));
            r
        })
        .unwrap();
        assert_eq!(value(&s.sensors(), "power"), Some(230.0));
        // Only those: no answer.
        let none = supply(0xAA6F, |_| vec![packet("51 10 4D", 64)]);
        assert!(matches!(none, Err(DeviceError::Timeout)));
    }

    #[test]
    fn a_table_that_cannot_be_true_is_thrown_away() {
        let ok = packet(FORM_C, 64);
        assert!(table(Form::C, &ok).is_some());
        // 12 V at 230 V, and a temperature of 230 °C.
        for at in [2 + 2 * 19, 2 + 2 * 17] {
            let mut r = ok.clone();
            r[at..at + 2].copy_from_slice(&[0x73, 0x08]);
            assert!(table(Form::C, &r).is_none(), "{at}");
        }
        assert!(table(Form::C, &ok[..20]).is_none());
        // Every form fits into a report.
        for form in [Form::A, Form::B, Form::C] {
            assert!(rows(form).iter().all(|r| 2 + 2 * r.0 + 2 <= REPORT));
        }
    }

    #[test]
    fn a_name_that_does_not_fit_the_id_is_refused() {
        // An Ai1300TS under the Ai1300P's id: another table.
        let s = supply(0x56D4, |m| ts(m, "51 C1"));
        assert!(matches!(s, Err(DeviceError::Unsupported(_))));
        let named = |pid, name| model(pid).unwrap().is_named(name);
        assert!(named(0xE749, "MEG Ai1000P PCIE5") && named(0xC9EB, "MEG Ai1600T"));
        assert!(!named(0xC9EB, "MPG Ai1600TS") && named(0x808C, "MPG Ai1600TS"));
        assert!(model(0x0076).is_none(), "MSI's boards share the vendor id");
    }

    #[test]
    fn only_the_three_questions_can_go_out() {
        let good = [HELLO, TABLE, CONNECTORS];
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                assert_eq!(allowed(&message([a, b])).is_ok(), good.contains(&[a, b]));
            }
        }
        for c in good {
            for at in [0, 3, 64] {
                let mut m = message(c);
                m[at] = 1;
                assert!(allowed(&m).is_err(), "{at}");
            }
            assert!(allowed(&message(c)[..64]).is_err());
        }
        for hex in [
            "50 41 01 32",
            "50 43 01",
            "50 C0 01",
            "50 C2 01",
            "50 F1",
            "51 13",
            "51 E1",
        ] {
            assert!(allowed(&written(hex, 64)).is_err(), "{hex}");
        }
    }

    #[test]
    fn a_device_with_other_reports_is_left_alone() {
        use crate::laptop_usb::tests::descriptor;
        let mut both = descriptor(Kind::Output, None, 64);
        both.extend(descriptor(Kind::Input, None, 64));
        assert!(check_descriptor(&both).is_ok());
        assert!(check_descriptor(&descriptor(Kind::Input, None, 64)).is_err());
        assert!(check_descriptor(&[]).is_err());
    }
}
