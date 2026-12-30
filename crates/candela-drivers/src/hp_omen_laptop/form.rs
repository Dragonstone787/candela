//! The call's form in WMI (section 3.2): where the method is, which of the class's
//! methods is called, and the input object's properties, by name and value. One pure
//! function builds it from a call the gate let through ([`form`]), and the WMI code
//! (`wmi.rs`, Windows only) does no more than hand it over as it is, so the tests here
//! see exactly what goes to WMI.

// Handed over on Windows only; elsewhere it is built and checked in the tests.
#![cfg_attr(not(windows), allow(dead_code))]

use super::gate::Call;

/// Where the method is: HP's names, written as the description does (WMI doesn't
/// tell upper and lower case apart).
pub(super) const NAMESPACE: &str = "root\\wmi";
pub(super) const CLASS: &str = "hpqbintm";
/// The class's one instance, by its path: its name, `ACPI\PNP0C14\0_0`, with the
/// backslashes written doubled, as WMI's paths want them.
pub(super) const INSTANCE: &str = "hpqbintm.instancename='ACPI\\\\PNP0C14\\\\0_0'";
/// The input parameter and its class, the output parameter and its two properties.
pub(super) const INPUT: &str = "indata";
pub(super) const INPUT_CLASS: &str = "hpqbdatain";
pub(super) const OUTPUT: &str = "outdata";
pub(super) const CODE: &str = "rwreturncode";
pub(super) const DATA: &str = "data";

/// The input's fixed key, the letters S, E, C, U.
pub(super) const SIGN: [u8; 4] = [0x53, 0x45, 0x43, 0x55];

/// A property's value: an array of bytes, or a 32-bit integer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Value {
    Bytes(Vec<u8>),
    Int(u32),
}

/// One call as WMI gets it. Made only by [`form`], from a call the gate let through;
/// everyone else may only read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Form {
    /// The class's method called on [`INSTANCE`].
    method: &'static str,
    /// The bytes its answer has (0: it may have no `data` at all, question 7).
    answer_len: usize,
    /// The properties of the [`INPUT_CLASS`] object, in the order they are set.
    properties: Vec<(&'static str, Value)>,
}

impl Form {
    pub(super) fn method(&self) -> &'static str {
        self.method
    }

    pub(super) fn answer_len(&self) -> usize {
        self.answer_len
    }

    pub(super) fn properties(&self) -> &[(&'static str, Value)] {
        &self.properties
    }
}

/// The form of `call`: the signature, the command, the query type as `commandtype`,
/// the number of data bytes as `size`, and the data as `hpqbdata`, left out when there
/// is none (section 3.2).
pub(super) fn form(call: &Call) -> Result<Form, String> {
    let size = u32::try_from(call.data().len()).map_err(|_| "too much data".to_string())?;
    let mut properties = vec![
        ("sign", Value::Bytes(SIGN.to_vec())),
        ("command", Value::Int(call.command())),
        ("commandtype", Value::Int(call.query())),
        ("size", Value::Int(size)),
    ];
    if size > 0 {
        properties.push(("hpqbdata", Value::Bytes(call.data().to_vec())));
    }
    Ok(Form { method: call.method().name(), answer_len: call.method().answer_len(), properties })
}

#[cfg(test)]
mod tests {
    use super::super::gate::tests::{FakeClock, golden_table};
    use super::super::gate::{Answer, Ask, Bios, Gated, Pass};
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A stand-in for the BIOS that keeps the form of each call it gets.
    #[derive(Clone, Default)]
    struct Forms(Arc<Mutex<Vec<Form>>>);

    impl Bios for Forms {
        fn call(&mut self, pass: Pass) -> Result<Answer, String> {
            let form = form(pass.call())?;
            let mut data = vec![0u8; form.answer_len()];
            if form.answer_len() == 128 {
                data.copy_from_slice(&golden_table());
            }
            self.0.lock().unwrap().push(form);
            Ok(Answer { code: 0, data })
        }
    }

    /// Section 3.2's names and golden packet 5, as WMI gets them through the gate: the
    /// read by `hpqbiosint128` with the signature, command 131081, type 2 and size 0,
    /// no data; the write by `hpqbiosint0` with command 131081, type 3, size 128 and
    /// the table read with bytes 25–27 changed to FF 00 00. And the reads of 2.2.
    #[test]
    fn golden_packet_5_in_wmis_form() {
        assert_eq!((NAMESPACE, CLASS, INPUT, INPUT_CLASS, OUTPUT, CODE, DATA), (
            r"root\wmi", "hpqbintm", "indata", "hpqbdatain", "outdata", "rwreturncode", "data"
        ));
        assert_eq!(INSTANCE.replace(r"\\", r"\"), r"hpqbintm.instancename='ACPI\PNP0C14\0_0'");
        assert_eq!(SIGN, *b"SECU");
        let forms = Forms::default();
        let mut g = Gated::new(forms.clone(), FakeClock::new(), Arc::default());
        g.ask(Ask::Support).unwrap();
        g.ask(Ask::KeyboardType).unwrap();
        g.ask(Ask::ReadTable).unwrap();
        let mut table = golden_table();
        table[25..28].copy_from_slice(&[0xFF, 0x00, 0x00]);
        g.ask(Ask::WriteTable(Box::new(table))).unwrap();
        let sign = ("sign", Value::Bytes(vec![0x53, 0x45, 0x43, 0x55]));
        let read = |method, answer_len, command, query| Form {
            method,
            answer_len,
            properties: vec![
                sign.clone(),
                ("command", Value::Int(command)),
                ("commandtype", Value::Int(query)),
                ("size", Value::Int(0)),
            ],
        };
        let write = Form {
            method: "hpqbiosint0",
            answer_len: 0,
            properties: vec![
                sign.clone(),
                ("command", Value::Int(131081)),
                ("commandtype", Value::Int(3)),
                ("size", Value::Int(128)),
                ("hpqbdata", Value::Bytes(table.to_vec())),
            ],
        };
        assert_eq!(*forms.0.lock().unwrap(), [
            read("hpqbiosint4", 4, 131081, 1),
            read("hpqbiosint4", 4, 131080, 0x2B),
            read("hpqbiosint128", 128, 131081, 2),
            write,
        ]);
    }
}
