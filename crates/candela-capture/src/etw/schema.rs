//! Reading an ETW event's payload by its manifest's description of the fields.
//!
//! An event's payload is its fields one after another, with no padding: numbers,
//! pointers (4 or 8 bytes, as the event's header says), strings ending in a NUL,
//! arrays whose length is fixed or given by an earlier field, and structures whose
//! members sit inline. A [`Schema`] lists the fields as TDH (`TdhGetEventInformation`)
//! describes them, top-level fields first, then the structures' members; on
//! Windows it is read from TDH's answer ([`Schema::from_trace_event_info`]), so a
//! newer Windows that adds fields is still read by name. [`builtin`] holds the
//! layouts of the events Candela reads as Windows 11 25H2's drivers describe them,
//! for when TDH can't answer, and to fall back on when TDH's description doesn't
//! fit an event ([`Layouts`]). Payloads are only ever borrowed: nothing here copies
//! the data of a transfer.
//!
//! A transfer's data is read as bytes however a manifest describes it: an array
//! of `UInt8` (`count=`), `UInt8` with a `length=` (or a hexBinary out-type),
//! `Binary` with a length or a count.

use super::{HUB3, UCX, ucx};
use std::collections::HashMap;
use std::sync::Arc;

/// TDH's in-types (`TDH_INTYPE`) this reader knows.
pub mod intype {
    pub const UNICODE_STRING: u16 = 1;
    pub const ANSI_STRING: u16 = 2;
    pub const INT8: u16 = 3;
    pub const UINT8: u16 = 4;
    pub const INT16: u16 = 5;
    pub const UINT16: u16 = 6;
    pub const INT32: u16 = 7;
    pub const UINT32: u16 = 8;
    pub const INT64: u16 = 9;
    pub const UINT64: u16 = 10;
    pub const FLOAT: u16 = 11;
    pub const DOUBLE: u16 = 12;
    pub const BOOLEAN: u16 = 13;
    pub const BINARY: u16 = 14;
    pub const GUID: u16 = 15;
    pub const POINTER: u16 = 16;
    pub const FILETIME: u16 = 17;
    pub const SYSTEMTIME: u16 = 18;
    pub const SID: u16 = 19;
    pub const HEXINT32: u16 = 20;
    pub const HEXINT64: u16 = 21;
    pub const COUNTED_STRING: u16 = 22;
    pub const COUNTED_ANSI_STRING: u16 = 23;
    pub const COUNTED_BINARY: u16 = 25;
    pub const SIZET: u16 = 308;
    pub const HEXDUMP: u16 = 309;
}

/// TDH's out-types (`TDH_OUTTYPE`) this reader looks at.
pub mod outtype {
    /// `xs:hexBinary`: bytes, whatever the in-type.
    pub const HEXBINARY: u16 = 15;
}

/// What a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A value of this in-type ([`intype`]).
    Simple(u16),
    /// A structure: the schema's fields `first .. first + members`.
    Struct { first: u16, members: u16 },
}

/// How many values a field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    One,
    /// An array of this many.
    Fixed(u16),
    /// An array as long as the value of the schema's field at this index.
    Field(u16),
}

/// The length of a string or binary field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// Its type's own: numbers by their size, strings up to their NUL.
    Natural,
    /// Characters of a string, bytes of binary data.
    Fixed(u16),
    /// Given by the value of the schema's field at this index.
    Field(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub kind: Kind,
    pub count: Count,
    pub length: Length,
    /// Its out-type ([`outtype`]; 0 when the manifest gives none).
    pub out: u16,
}

impl Field {
    fn simple(name: &str, intype: u16) -> Self {
        Self {
            name: name.into(),
            kind: Kind::Simple(intype),
            count: Count::One,
            length: Length::Natural,
            out: 0,
        }
    }

    fn array(name: &str, intype: u16, count: Count) -> Self {
        Self {
            count,
            ..Self::simple(name, intype)
        }
    }

    fn structure(name: &str, first: u16, members: u16) -> Self {
        Self {
            name: name.into(),
            kind: Kind::Struct { first, members },
            count: Count::One,
            length: Length::Natural,
            out: 0,
        }
    }
}

/// The fields of one kind of event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    /// Top-level fields, then structure members.
    pub fields: Vec<Field>,
    /// How many of `fields` are top-level.
    pub top: usize,
}

/// One decoded value. Byte arrays are borrowed from the payload.
#[derive(Clone, Debug, PartialEq)]
pub enum Value<'a> {
    /// A number (signed ones as their two's complement bits).
    Int(u64),
    /// An array of numbers other than bytes.
    Ints(Vec<u64>),
    /// An array of bytes, or binary data.
    Bytes(&'a [u8]),
    Text(String),
    /// Read past, not kept (GUIDs, times, SIDs, arrays of structures' places).
    Other,
}

impl Value<'_> {
    /// The number it holds: a number, or one to eight bytes (a byte field
    /// described as hexBinary) read little-endian.
    pub fn as_int(&self) -> Option<u64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Bytes(b) if (1..=8).contains(&b.len()) => Some(le(b)),
            _ => None,
        }
    }
}

/// An event's decoded fields, by their index in the schema.
#[derive(Debug)]
pub struct Decoded<'s, 'a> {
    schema: &'s Schema,
    values: Vec<(usize, Value<'a>)>,
    /// How many bytes of the payload the fields took.
    consumed: usize,
}

impl<'a> Decoded<'_, 'a> {
    pub fn get(&self, name: &str) -> Option<&Value<'a>> {
        self.values
            .iter()
            .find(|(i, _)| self.schema.fields[*i].name == name)
            .map(|(_, v)| v)
    }

    pub fn int(&self, name: &str) -> Option<u64> {
        self.get(name)?.as_int()
    }

    /// How many bytes of the payload the fields read took (all of it, when the
    /// layout fits the event and nothing follows its last field).
    pub fn consumed(&self) -> usize {
        self.consumed
    }

    pub fn ints(&self, name: &str) -> Option<&[u64]> {
        match self.get(name)? {
            Value::Ints(v) => Some(v),
            _ => None,
        }
    }

    pub fn bytes(&self, name: &str) -> Option<&'a [u8]> {
        match self.get(name)? {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// Structures inside structures, at most.
const MAX_DEPTH: usize = 4;

impl Schema {
    /// Every field of `payload`; `pointer` is 4 or 8.
    pub fn decode<'s, 'a>(
        &'s self,
        payload: &'a [u8],
        pointer: usize,
    ) -> Result<Decoded<'s, 'a>, String> {
        let mut values = Vec::new();
        let mut at = 0;
        self.walk(0..self.top, payload, pointer, &mut at, &mut values, None, 0)?;
        Ok(Decoded {
            schema: self,
            values,
            consumed: at,
        })
    }

    /// The fields of `payload` up to and including the top-level or member field
    /// `name`; the rest isn't read. `None` when there is no such field.
    pub fn decode_until<'s, 'a>(
        &'s self,
        payload: &'a [u8],
        pointer: usize,
        name: &str,
    ) -> Result<Option<Decoded<'s, 'a>>, String> {
        let Some(stop) = self.fields.iter().position(|f| f.name == name) else {
            return Ok(None);
        };
        let mut values = Vec::new();
        let mut at = 0;
        let found = self.walk(
            0..self.top,
            payload,
            pointer,
            &mut at,
            &mut values,
            Some(stop),
            0,
        )?;
        Ok(found.then_some(Decoded {
            schema: self,
            values,
            consumed: at,
        }))
    }

    /// Whether the schema has a field of that name.
    pub fn has(&self, name: &str) -> bool {
        self.fields.iter().any(|f| f.name == name)
    }

    /// Reads the fields `range` from `at` on; true once the field `stop` was read.
    #[allow(clippy::too_many_arguments)]
    fn walk<'a>(
        &self,
        range: std::ops::Range<usize>,
        data: &'a [u8],
        pointer: usize,
        at: &mut usize,
        out: &mut Vec<(usize, Value<'a>)>,
        stop: Option<usize>,
        depth: usize,
    ) -> Result<bool, String> {
        if depth > MAX_DEPTH {
            return Err("structures nested too deeply".into());
        }
        for i in range {
            let f = self
                .fields
                .get(i)
                .ok_or_else(|| format!("field {i} isn't in the schema"))?;
            let count = match f.count {
                Count::One => None,
                Count::Fixed(n) => Some(usize::from(n)),
                Count::Field(j) => Some(earlier(out, j, &f.name)?),
            };
            match f.kind {
                Kind::Struct { first, members } => {
                    let first = usize::from(first);
                    let end = first + usize::from(members);
                    if first < self.top || end > self.fields.len() || (first..end).contains(&i) {
                        return Err(format!("{}: its members are out of place", f.name));
                    }
                    for _ in 0..count.unwrap_or(1) {
                        if self.walk(first..end, data, pointer, at, out, stop, depth + 1)? {
                            return Ok(true);
                        }
                    }
                }
                Kind::Simple(t) => {
                    let v = read(f, t, count, data, pointer, at, out)?;
                    out.push((i, v));
                }
            }
            if stop == Some(i) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The number an earlier field holds (an array's count or a field's length).
fn earlier(out: &[(usize, Value)], index: u16, name: &str) -> Result<usize, String> {
    match out
        .iter()
        .rev()
        .find(|(i, _)| *i == usize::from(index))
        .and_then(|(_, v)| v.as_int())
    {
        Some(n) => usize::try_from(n).map_err(|_| format!("{name}: its count is too large")),
        None => Err(format!("{name}: the field giving its length wasn't read")),
    }
}

/// A field's length, when it has one other than its type's own.
fn length_of(f: &Field, out: &[(usize, Value)]) -> Result<Option<usize>, String> {
    Ok(match f.length {
        Length::Natural => None,
        Length::Fixed(n) => Some(usize::from(n)),
        Length::Field(j) => Some(earlier(out, j, &f.name)?),
    })
}

fn take<'a>(data: &'a [u8], at: &mut usize, n: usize, name: &str) -> Result<&'a [u8], String> {
    let end = at
        .checked_add(n)
        .filter(|&e| e <= data.len())
        .ok_or_else(|| format!("the event ends inside {name}"))?;
    let b = &data[*at..end];
    *at = end;
    Ok(b)
}

fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |n, &x| (n << 8) | u64::from(x))
}

/// The size of one value of a fixed-size in-type.
fn size_of_intype(t: u16, pointer: usize) -> Option<usize> {
    use intype::*;
    Some(match t {
        INT8 | UINT8 => 1,
        INT16 | UINT16 => 2,
        INT32 | UINT32 | HEXINT32 | FLOAT | BOOLEAN => 4,
        INT64 | UINT64 | HEXINT64 | DOUBLE | FILETIME => 8,
        GUID | SYSTEMTIME => 16,
        POINTER | SIZET => pointer,
        _ => return None,
    })
}

fn is_number(t: u16) -> bool {
    use intype::*;
    matches!(
        t,
        INT8 | UINT8
            | INT16
            | UINT16
            | INT32
            | UINT32
            | HEXINT32
            | BOOLEAN
            | INT64
            | UINT64
            | HEXINT64
            | POINTER
            | SIZET
    )
}

/// The byte types: with a count, a length or a hexBinary out-type they hold bytes.
fn is_byte(t: u16) -> bool {
    matches!(t, intype::UINT8 | intype::INT8)
}

fn read<'a>(
    f: &Field,
    t: u16,
    count: Option<usize>,
    data: &'a [u8],
    pointer: usize,
    at: &mut usize,
    out: &[(usize, Value<'a>)],
) -> Result<Value<'a>, String> {
    let name = f.name.as_str();
    // Bytes, however the manifest put it: an array of bytes (`count=`), bytes with
    // a `length=` (or a hexBinary out-type), binary data with a length or a count.
    let binary = matches!(t, intype::BINARY | intype::HEXDUMP);
    if binary || is_byte(t) {
        let length = length_of(f, out)?;
        if binary || count.is_some() || length.is_some() || f.out == outtype::HEXBINARY {
            if binary && count.is_none() && length.is_none() {
                return Err(format!("{name}: binary data without a length"));
            }
            let n = count
                .unwrap_or(1)
                .checked_mul(length.unwrap_or(1))
                .ok_or_else(|| format!("{name}: too large"))?;
            return Ok(Value::Bytes(take(data, at, n, name)?));
        }
    }
    if let Some(size) = size_of_intype(t, pointer) {
        let n = count.unwrap_or(1);
        let total = size
            .checked_mul(n)
            .ok_or_else(|| format!("{name}: too large"))?;
        let b = take(data, at, total, name)?;
        return Ok(match count {
            Some(_) if is_number(t) => Value::Ints(b.chunks(size).map(le).collect()),
            None if is_number(t) => Value::Int(le(b)),
            _ => Value::Other,
        });
    }
    // Variable-size types: arrays of them are read past one by one.
    let mut last = Value::Other;
    for _ in 0..count.unwrap_or(1) {
        last = read_one(f, t, data, at, out)?;
    }
    Ok(if count.is_some() { Value::Other } else { last })
}

fn read_one<'a>(
    f: &Field,
    t: u16,
    data: &'a [u8],
    at: &mut usize,
    out: &[(usize, Value<'a>)],
) -> Result<Value<'a>, String> {
    let name = f.name.as_str();
    let length = length_of(f, out)?;
    match t {
        intype::UNICODE_STRING => {
            let units = match length {
                Some(n) => take(data, at, n * 2, name)?,
                None => {
                    let rest = &data[(*at).min(data.len())..];
                    let end = rest
                        .chunks_exact(2)
                        .position(|c| c == [0, 0])
                        .ok_or_else(|| format!("{name}: the string doesn't end"))?;
                    let b = take(data, at, end * 2 + 2, name)?;
                    &b[..end * 2]
                }
            };
            let wide: Vec<u16> = units
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&c| c != 0)
                .collect();
            Ok(Value::Text(String::from_utf16_lossy(&wide)))
        }
        intype::ANSI_STRING => {
            let b = match length {
                Some(n) => take(data, at, n, name)?,
                None => {
                    let rest = &data[(*at).min(data.len())..];
                    let end = rest
                        .iter()
                        .position(|&c| c == 0)
                        .ok_or_else(|| format!("{name}: the string doesn't end"))?;
                    let b = take(data, at, end + 1, name)?;
                    &b[..end]
                }
            };
            let b: Vec<u8> = b.iter().copied().take_while(|&c| c != 0).collect();
            Ok(Value::Text(String::from_utf8_lossy(&b).into_owned()))
        }
        intype::COUNTED_STRING | intype::COUNTED_ANSI_STRING | intype::COUNTED_BINARY => {
            let n = le(take(data, at, 2, name)?) as usize;
            let b = take(data, at, n, name)?;
            Ok(if t == intype::COUNTED_BINARY {
                Value::Bytes(b)
            } else {
                Value::Other
            })
        }
        intype::SID => {
            // Revision, sub-authority count, a 6-byte authority, then the
            // sub-authorities.
            let head = take(data, at, 8, name)?;
            take(data, at, usize::from(head[1]) * 4, name)?;
            Ok(Value::Other)
        }
        _ => Err(format!("{name}: in-type {t} isn't known")),
    }
}

// ---------------------------------------------------------------------------
// TDH's description of an event
// ---------------------------------------------------------------------------

/// Where `TRACE_EVENT_INFO`'s fields sit (tdh.h; checked against the Windows
/// headers when building for Windows).
pub mod tei {
    pub const PROPERTY_COUNT: usize = 100;
    pub const TOP_LEVEL_PROPERTY_COUNT: usize = 104;
    pub const PROPERTIES: usize = 112;
    /// One `EVENT_PROPERTY_INFO`.
    pub const PROPERTY_SIZE: usize = 24;
    /// `PROPERTY_FLAGS`.
    pub const PROPERTY_STRUCT: u32 = 0x1;
    pub const PROPERTY_PARAM_LENGTH: u32 = 0x2;
    pub const PROPERTY_PARAM_COUNT: u32 = 0x4;
    pub const PROPERTY_PARAM_FIXED_LENGTH: u32 = 0x10;
    pub const PROPERTY_PARAM_FIXED_COUNT: u32 = 0x20;
}

/// Most fields an event may have.
const MAX_FIELDS: usize = 1024;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The NUL-terminated UTF-16 string at byte offset `at`.
fn wide_at(b: &[u8], at: usize) -> Option<String> {
    let rest = b.get(at..)?;
    let units: Vec<u16> = rest
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

impl Schema {
    /// The schema in a `TRACE_EVENT_INFO` buffer, as `TdhGetEventInformation`
    /// fills it (names are byte offsets into the same buffer).
    ///
    /// A property's `length` is its size in bytes for numbers (1 for a byte) and
    /// the number of characters or bytes of a string or binary data
    /// (`PropertyParamFixedLength`), or the index of the property holding it
    /// (`PropertyParamLength`). A byte property with a length larger than one, or
    /// one taken from another property, is a byte array, as it is with a count.
    pub fn from_trace_event_info(b: &[u8]) -> Result<Self, String> {
        let bad = || "TDH's description of the event is malformed".to_string();
        let count = u32_at(b, tei::PROPERTY_COUNT).ok_or_else(bad)? as usize;
        let top = u32_at(b, tei::TOP_LEVEL_PROPERTY_COUNT).ok_or_else(bad)? as usize;
        if count > MAX_FIELDS
            || top > count
            || tei::PROPERTIES + count * tei::PROPERTY_SIZE > b.len()
        {
            return Err(bad());
        }
        let mut fields = Vec::with_capacity(count);
        for i in 0..count {
            let o = tei::PROPERTIES + i * tei::PROPERTY_SIZE;
            let flags = u32_at(b, o).ok_or_else(bad)?;
            let name = wide_at(b, u32_at(b, o + 4).ok_or_else(bad)? as usize).ok_or_else(bad)?;
            // In-type and out-type, or a structure's first member and how many.
            let a = u16_at(b, o + 8).ok_or_else(bad)?;
            let a2 = u16_at(b, o + 10).ok_or_else(bad)?;
            let n = u16_at(b, o + 16).ok_or_else(bad)?;
            let len = u16_at(b, o + 18).ok_or_else(bad)?;
            let (kind, out) = if flags & tei::PROPERTY_STRUCT != 0 {
                (Kind::Struct { first: a, members: a2 }, 0)
            } else {
                (Kind::Simple(a), a2)
            };
            let count = if flags & tei::PROPERTY_PARAM_COUNT != 0 {
                Count::Field(n)
            } else if flags & tei::PROPERTY_PARAM_FIXED_COUNT != 0 || n > 1 {
                Count::Fixed(n)
            } else {
                Count::One
            };
            let variable = matches!(kind, Kind::Simple(t) if size_of_intype(t, 8).is_none());
            let bytes = matches!(kind, Kind::Simple(t) if is_byte(t));
            let length = if flags & tei::PROPERTY_PARAM_LENGTH != 0 {
                Length::Field(len)
            } else if (variable && len > 0) || (bytes && len > 1) {
                Length::Fixed(len)
            } else {
                Length::Natural
            };
            fields.push(Field {
                name,
                kind,
                count,
                length,
                out,
            });
        }
        Ok(Self { fields, top })
    }

    /// The fields' names and types, for a report: "fid_UcxController pointer, …,
    /// fid_URB_TransferDataLength uint16, fid_URB_TransferData
    /// uint8[fid_URB_TransferDataLength]". Nothing of any event's values.
    pub fn describe(&self) -> String {
        let n = self.top.min(self.fields.len());
        self.describe_fields(0..n, 0)
    }

    fn describe_fields(&self, range: std::ops::Range<usize>, depth: usize) -> String {
        let name_of = |i: u16| {
            self.fields
                .get(usize::from(i))
                .map_or_else(|| format!("field {i}"), |f| f.name.clone())
        };
        let mut out = Vec::new();
        for f in self.fields.get(range).unwrap_or_default() {
            let mut text = format!("{} ", f.name);
            match f.kind {
                Kind::Simple(t) => text.push_str(&intype_name(t)),
                Kind::Struct { first, members } => {
                    let from = usize::from(first);
                    let to = (from + usize::from(members)).min(self.fields.len());
                    // Members of members are listed once, not followed further.
                    let inner = if depth < 2 && from <= to {
                        self.describe_fields(from..to, depth + 1)
                    } else {
                        "…".into()
                    };
                    text.push_str(&format!("{{{inner}}}"));
                }
            }
            match f.count {
                Count::One => {}
                Count::Fixed(c) => text.push_str(&format!("[{c}]")),
                Count::Field(i) => text.push_str(&format!("[{}]", name_of(i))),
            }
            match f.length {
                Length::Natural => {}
                Length::Fixed(l) => text.push_str(&format!(" length {l}")),
                Length::Field(i) => text.push_str(&format!(" length {}", name_of(i))),
            }
            if f.out != 0 {
                text.push_str(&format!(" out {}", f.out));
            }
            out.push(text);
        }
        out.join(", ")
    }
}

/// An in-type's name, for [`Schema::describe`].
fn intype_name(t: u16) -> String {
    use intype::*;
    match t {
        UNICODE_STRING => "string",
        ANSI_STRING => "ansi string",
        INT8 => "int8",
        UINT8 => "uint8",
        INT16 => "int16",
        UINT16 => "uint16",
        INT32 => "int32",
        UINT32 => "uint32",
        INT64 => "int64",
        UINT64 => "uint64",
        FLOAT => "float",
        DOUBLE => "double",
        BOOLEAN => "bool",
        BINARY => "binary",
        GUID => "guid",
        POINTER => "pointer",
        FILETIME => "filetime",
        SYSTEMTIME => "systemtime",
        SID => "sid",
        HEXINT32 => "hexint32",
        HEXINT64 => "hexint64",
        COUNTED_STRING => "counted string",
        COUNTED_ANSI_STRING => "counted ansi string",
        COUNTED_BINARY => "counted binary",
        SIZET => "size_t",
        HEXDUMP => "hexdump",
        other => return format!("type {other}"),
    }
    .into()
}

// ---------------------------------------------------------------------------
// Built-in layouts
// ---------------------------------------------------------------------------

/// The layout of a UCX controller event (rundown 3, created 8, deleted 9).
fn ucx_controller() -> Schema {
    use intype::*;
    let fields = vec![
        Field::simple("fid_UcxController", POINTER),
        Field::simple("fid_ParentBusType", UINT32),
        Field::simple("fid_PciBus", UINT32),
        Field::simple("fid_PciDevice", UINT32),
        Field::simple("fid_PciFunction", UINT32),
        Field::simple("fid_PciVendorId", UINT32),
        Field::simple("fid_PciDeviceId", UINT32),
        Field::simple("fid_PciRevisionId", UINT32),
        Field::simple("fid_AcpiVendorId", ANSI_STRING),
        Field::simple("fid_AcpiDeviceId", ANSI_STRING),
        Field::simple("fid_AcpiRevisionId", ANSI_STRING),
        Field::simple("fid_DeviceInterfacePath", UNICODE_STRING),
    ];
    Schema { top: fields.len(), fields }
}

/// A UCX device event (rundown 5, created 14, deleted 15).
fn ucx_device() -> Schema {
    use intype::*;
    let fields = vec![
        Field::simple("fid_UcxController", POINTER),
        Field::simple("fid_HubDevice", POINTER),
        Field::simple("fid_UsbDevice", POINTER),
        Field::simple("DeviceSpeed", UINT32),
        Field::simple("PortPathDepth", UINT32),
        Field::array("PortPath", UINT32, Count::Fixed(6)),
    ];
    Schema { top: fields.len(), fields }
}

/// A UCX endpoint event (rundown 6, created 16, deleted 17).
fn ucx_endpoint() -> Schema {
    use intype::*;
    Schema {
        top: 4,
        fields: vec![
            Field::simple("fid_UsbDevice", POINTER),
            Field::simple("fid_Endpoint", POINTER),
            Field::simple("fid_PipeHandle", POINTER),
            Field::structure("fid_UCX_Endpoint_Descriptor", 4, 6),
            Field::simple("fid_bLength", UINT8),
            Field::simple("fid_bDescriptorType", UINT8),
            Field::simple("fid_bEndpointAddress", UINT8),
            Field::simple("fid_bmAttributes", UINT8),
            Field::simple("fid_wMaxPacketSize", UINT16),
            Field::simple("fid_bInterval", UINT8),
        ],
    }
}

/// Which URB structure a transfer event carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urb {
    /// `_URB_CONTROL_TRANSFER` (and the older control requests laid over it).
    Control,
    /// `_URB_CONTROL_TRANSFER_EX`: a timeout where the link pointer is.
    ControlEx,
    /// `_URB_BULK_OR_INTERRUPT_TRANSFER`.
    BulkOrInterrupt,
}

/// The URB's members, as the manifest lists them (pointer-sized where the C
/// structure has a 32-bit field and padding).
fn urb_members(urb: Urb) -> Vec<Field> {
    use intype::*;
    let mut m = vec![
        Field::simple("fid_URB_Hdr_Length", UINT16),
        Field::simple("fid_URB_Hdr_Function", UINT16),
        Field::simple("fid_URB_Hdr_Status", UINT32),
        Field::simple("fid_URB_Hdr_UsbdDeviceHandle", POINTER),
        Field::simple("fid_URB_Hdr_UsbdFlags", POINTER),
        Field::simple("fid_URB_PipeHandle", POINTER),
        Field::simple("fid_URB_TransferFlags", UINT32),
        Field::simple("fid_URB_TransferBufferLength", UINT32),
        Field::simple("fid_URB_TransferBuffer", POINTER),
        Field::simple("fid_URB_TransferBufferMDL", POINTER),
        Field::simple(
            if urb == Urb::ControlEx {
                "fid_URB_Timeout"
            } else {
                "fid_URB_ReservedMBZ"
            },
            POINTER,
        ),
        Field::array("fid_URB_ReservedHcd", POINTER, Count::Fixed(8)),
    ];
    if urb != Urb::BulkOrInterrupt {
        m.extend([
            Field::simple("fid_URB_Setup_bmRequestType", UINT8),
            Field::simple("fid_URB_Setup_bRequest", UINT8),
            Field::simple("fid_URB_Setup_wValue", UINT16),
            Field::simple("fid_URB_Setup_wIndex", UINT16),
            Field::simple("fid_URB_Setup_wLength", UINT16),
        ]);
    }
    m
}

/// What a UCX transfer event carries after its URB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tail {
    /// A request on its way (`Start`): the URB only.
    Start,
    /// A completion without data: the IRP's status.
    Stop,
    /// A completion with data: the status, then how many bytes were logged, then
    /// those bytes.
    StopWithData,
}

/// A UCX transfer event: the handles and pointers, the URB, then `tail`.
pub fn ucx_transfer(urb: Urb, tail: Tail) -> Schema {
    use intype::*;
    let mut top = vec![
        Field::simple("fid_UcxController", POINTER),
        Field::simple("fid_UsbDevice", POINTER),
        Field::simple("fid_PipeHandle", POINTER),
        Field::simple("fid_IRP_Ptr", POINTER),
        Field::simple("fid_URB_Ptr", POINTER),
    ];
    let name = match urb {
        Urb::Control => "fid_UCX_URB_CONTROL_TRANSFER",
        Urb::ControlEx => "fid_UCX_URB_CONTROL_TRANSFER_EX",
        Urb::BulkOrInterrupt => "fid_UCX_URB_BULK_OR_INTERRUPT_TRANSFER",
    };
    let members = urb_members(urb);
    let first = match tail {
        Tail::Start => 6,
        Tail::Stop => 7,
        Tail::StopWithData => 9,
    };
    top.push(Field::structure(name, first, members.len() as u16));
    if tail != Tail::Start {
        top.push(Field::simple("fid_IRP_NtStatus", UINT32));
    }
    if tail == Tail::StopWithData {
        top.push(Field::simple("fid_URB_TransferDataLength", UINT16));
        top.push(Field::array("fid_URB_TransferData", UINT8, Count::Field(7)));
    }
    let n = top.len();
    top.extend(members);
    Schema { fields: top, top: n }
}

/// A USBHUB3 device information event (rundown 6, ready 43), version 0; later
/// versions only add fields at the end.
fn hub_device() -> Schema {
    use intype::*;
    let top = vec![
        Field::simple("fid_HubDevice", POINTER),
        Field::simple("fid_UsbDevice", POINTER),
        Field::simple("fid_PortNumber", UINT32),
        Field::simple("fid_DeviceDescription", UNICODE_STRING),
        Field::simple("fid_DeviceInterfacePath", UNICODE_STRING),
        Field::structure("fid_DeviceDescriptor", 20, 14),
        Field::simple("fid_ConfigurationDescriptorLength", UINT16),
        Field::array("fid_ConfigurationDescriptor", UINT8, Count::Field(6)),
        Field::simple("fid_PdoName", UNICODE_STRING),
        Field::simple("fid_Suspended", UINT8),
        Field::simple("fid_PortPathDepth", UINT32),
        Field::array("fid_PortPath", UINT32, Count::Fixed(6)),
        Field::simple("fid_PciBus", UINT32),
        Field::simple("fid_PciDevice", UINT32),
        Field::simple("fid_PciFunction", UINT32),
        Field::simple("fid_PciVendorId", UINT32),
        Field::simple("fid_PciDeviceId", UINT32),
        Field::simple("fid_PciRevisionId", UINT32),
        Field::simple("fid_CurrentWdfPowerDeviceState", UINT32),
        Field::simple("fid_Usb20LpmStatus", UINT32),
    ];
    let members = vec![
        Field::simple("fid_bLength", UINT8),
        Field::simple("fid_bDescriptorType", UINT8),
        Field::simple("fid_bcdUSB", UINT16),
        Field::simple("fid_bDeviceClass", UINT8),
        Field::simple("fid_bDeviceSubClass", UINT8),
        Field::simple("fid_bDeviceProtocol", UINT8),
        Field::simple("fid_bMaxPacketSize0", UINT8),
        Field::simple("fid_idVendor", UINT16),
        Field::simple("fid_idProduct", UINT16),
        Field::simple("fid_bcdDevice", UINT16),
        Field::simple("fid_iManufacturer", UINT8),
        Field::simple("fid_iProduct", UINT8),
        Field::simple("fid_iSerialNumber", UINT8),
        Field::simple("fid_bNumConfigurations", UINT8),
    ];
    let n = top.len();
    let mut fields = top;
    fields.extend(members);
    Schema { fields, top: n }
}

/// The built-in layout of an event Candela reads, if it has one.
pub fn builtin(provider: u128, id: u16) -> Option<Schema> {
    match (provider, id) {
        (UCX, ucx::CONTROLLER_RUNDOWN | ucx::CONTROLLER_CREATE | ucx::CONTROLLER_DELETE) => {
            Some(ucx_controller())
        }
        (UCX, ucx::DEVICE_RUNDOWN | ucx::DEVICE_CREATE | ucx::DEVICE_DELETE) => Some(ucx_device()),
        (UCX, ucx::ENDPOINT_RUNDOWN | ucx::ENDPOINT_CREATE | ucx::ENDPOINT_DELETE) => {
            Some(ucx_endpoint())
        }
        (UCX, id) => {
            let (urb, tail) = ucx::transfer_layout(id)?;
            Some(ucx_transfer(urb, tail))
        }
        (HUB3, super::hub3::DEVICE_RUNDOWN | super::hub3::DEVICE_READY) => Some(hub_device()),
        _ => None,
    }
}

/// Where an event's layout came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// Windows' own description (TDH, from the installed driver's manifest).
    Tdh,
    /// Candela's built-in layout (Windows 11 25H2's drivers).
    Builtin,
    /// Neither: such events are only counted.
    #[default]
    None,
}

impl Source {
    /// As the capture file and the probe's JSON name it.
    pub fn code(self) -> &'static str {
        match self {
            Self::Tdh => "tdh",
            Self::Builtin => "builtin",
            Self::None => "none",
        }
    }

    /// For people.
    pub fn text(self) -> &'static str {
        match self {
            Self::Tdh => "Windows (TDH)",
            Self::Builtin => "built in",
            Self::None => "unknown",
        }
    }
}

/// An event's layouts: Windows' own (TDH) where it described the event, and the
/// built-in one where Candela has one. Events are read with Windows' first; a
/// transfer event it can't read, or whose data it misses, is read again with the
/// built-in one (see [`super::track`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Layouts<'s> {
    pub tdh: Option<&'s Schema>,
    pub builtin: Option<&'s Schema>,
}

impl<'s> Layouts<'s> {
    /// Only the built-in layout (tests, and events TDH doesn't know).
    pub fn builtin(s: Option<&'s Schema>) -> Self {
        Self {
            tdh: None,
            builtin: s,
        }
    }

    /// The layout an event is read with first: Windows', else the built-in one.
    pub fn first(&self) -> Option<&'s Schema> {
        self.tdh.or(self.builtin)
    }

    /// The built-in layout, when Windows' is the one read first.
    pub fn fallback(&self) -> Option<&'s Schema> {
        self.tdh.and(self.builtin)
    }

    pub fn source(&self) -> Source {
        match (self.tdh, self.builtin) {
            (Some(_), _) => Source::Tdh,
            (None, Some(_)) => Source::Builtin,
            (None, None) => Source::None,
        }
    }
}

/// An event's layouts, kept.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub tdh: Option<Arc<Schema>>,
    pub builtin: Option<Arc<Schema>>,
}

impl Entry {
    pub fn layouts(&self) -> Layouts<'_> {
        Layouts {
            tdh: self.tdh.as_deref(),
            builtin: self.builtin.as_deref(),
        }
    }
}

/// Layouts by provider, event id and version: TDH's where it answered, and the
/// built-in ones; events with neither are only counted.
#[derive(Debug, Default)]
pub struct Cache {
    map: HashMap<(u128, u16, u8), Entry>,
}

impl Cache {
    /// Windows' own layouts of the events `which` picks (by provider and id), by
    /// provider, id and version.
    pub fn tdh_layouts(&self, which: impl Fn(u128, u16) -> bool) -> Vec<((u128, u16, u8), Arc<Schema>)> {
        let mut out: Vec<_> = self
            .map
            .iter()
            .filter(|((p, id, _), _)| which(*p, *id))
            .filter_map(|(k, e)| e.tdh.clone().map(|t| (*k, t)))
            .collect();
        out.sort_by_key(|(k, _)| *k);
        out
    }

    /// The layouts of an event, asking `tdh` the first time.
    pub fn get(
        &mut self,
        provider: u128,
        id: u16,
        version: u8,
        tdh: impl FnOnce() -> Option<Schema>,
    ) -> Entry {
        self.map
            .entry((provider, id, version))
            .or_insert_with(|| Entry {
                tdh: tdh().map(Arc::new),
                builtin: builtin(provider, id).map(Arc::new),
            })
            .clone()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds payloads field by field, as a driver writes them.
    #[derive(Default)]
    pub struct Payload {
        pub bytes: Vec<u8>,
        pub pointer: usize,
    }

    impl Payload {
        pub fn new(pointer: usize) -> Self {
            Self {
                bytes: Vec::new(),
                pointer,
            }
        }
        pub fn u8(mut self, v: u8) -> Self {
            self.bytes.push(v);
            self
        }
        pub fn u16(mut self, v: u16) -> Self {
            self.bytes.extend(v.to_le_bytes());
            self
        }
        pub fn u32(mut self, v: u32) -> Self {
            self.bytes.extend(v.to_le_bytes());
            self
        }
        pub fn ptr(mut self, v: u64) -> Self {
            self.bytes.extend(&v.to_le_bytes()[..self.pointer]);
            self
        }
        pub fn raw(mut self, b: &[u8]) -> Self {
            self.bytes.extend_from_slice(b);
            self
        }
        pub fn wide(mut self, s: &str) -> Self {
            for u in s.encode_utf16().chain([0]) {
                self.bytes.extend(u.to_le_bytes());
            }
            self
        }
        pub fn ansi(mut self, s: &str) -> Self {
            self.bytes.extend(s.as_bytes());
            self.bytes.push(0);
            self
        }
    }

    #[test]
    fn a_completion_with_data_is_read_by_name() {
        let s = ucx_transfer(Urb::Control, Tail::StopWithData);
        assert_eq!(s.top, 9);
        assert_eq!(s.fields.len(), 9 + 17);
        let p = Payload::new(8)
            .ptr(0xC0)
            .ptr(0xD0)
            .ptr(0xE0)
            .ptr(0x1000)
            .ptr(0x2000)
            // The URB: header, pipe, flags, length, buffer, MDL, link, HCD area.
            .u16(136)
            .u16(0x08)
            .u32(0)
            .ptr(0xD1)
            .ptr(0)
            .ptr(0xE1)
            .u32(1)
            .u32(4)
            .ptr(0xAAAA)
            .ptr(0)
            .ptr(0)
            .raw(&[0; 64])
            // The setup packet: GET_DESCRIPTOR (string 0), 4 bytes.
            .raw(&[0x80, 0x06, 0x00, 0x03, 0x00, 0x00, 0x04, 0x00])
            .u32(0)
            .u16(4)
            .raw(&[4, 3, 9, 4]);
        let d = s.decode(&p.bytes, 8).unwrap();
        assert_eq!(d.int("fid_UsbDevice"), Some(0xD0));
        assert_eq!(d.int("fid_URB_Ptr"), Some(0x2000));
        assert_eq!(d.int("fid_URB_Hdr_Function"), Some(0x08));
        assert_eq!(d.int("fid_URB_TransferFlags"), Some(1));
        assert_eq!(d.int("fid_URB_TransferBufferLength"), Some(4));
        assert_eq!(d.int("fid_URB_Setup_bmRequestType"), Some(0x80));
        assert_eq!(d.int("fid_URB_Setup_wValue"), Some(0x0300));
        assert_eq!(d.int("fid_URB_Setup_wLength"), Some(4));
        assert_eq!(d.int("fid_IRP_NtStatus"), Some(0));
        assert_eq!(d.bytes("fid_URB_TransferData"), Some(&[4u8, 3, 9, 4][..]));
        assert_eq!(d.ints("fid_URB_ReservedHcd").map(<[u64]>::len), Some(8));
        // 32-bit Windows: the same with 4-byte pointers.
        let p32 = Payload::new(4)
            .ptr(1)
            .ptr(2)
            .ptr(3)
            .ptr(4)
            .ptr(5)
            .u16(0)
            .u16(0x1B)
            .u32(0)
            .ptr(0)
            .ptr(0)
            .ptr(0)
            .u32(0)
            .u32(2)
            .ptr(0)
            .ptr(0)
            .ptr(0)
            .raw(&[0; 32])
            .raw(&[0x21, 0x09, 0x00, 0x03, 0x00, 0x00, 0x02, 0x00])
            .u32(0)
            .u16(2)
            .raw(&[7, 8]);
        let d = s.decode(&p32.bytes, 4).unwrap();
        assert_eq!(d.int("fid_UsbDevice"), Some(2));
        assert_eq!(d.int("fid_URB_Hdr_Function"), Some(0x1B));
        assert_eq!(d.bytes("fid_URB_TransferData"), Some(&[7u8, 8][..]));
    }

    #[test]
    fn reading_stops_at_the_field_asked_for() {
        let s = ucx_transfer(Urb::BulkOrInterrupt, Tail::StopWithData);
        // Only the first two pointers exist: enough to find the device.
        let p = Payload::new(8).ptr(0xC0).ptr(0xD0);
        let d = s.decode_until(&p.bytes, 8, "fid_UsbDevice").unwrap().unwrap();
        assert_eq!(d.int("fid_UsbDevice"), Some(0xD0));
        assert!(d.get("fid_URB_TransferData").is_none());
        assert!(s.decode(&p.bytes, 8).is_err(), "the whole event is longer");
        assert!(s.decode_until(&p.bytes, 8, "no such field").unwrap().is_none());
        assert!(s.has("fid_URB_TransferData") && !s.has("fid_URB_Setup_bRequest"));
    }

    #[test]
    fn short_or_malformed_payloads_are_refused() {
        let s = ucx_transfer(Urb::Control, Tail::StopWithData);
        let mut p = Payload::new(8)
            .ptr(0)
            .ptr(0)
            .ptr(0)
            .ptr(0)
            .ptr(0)
            .raw(&[0; 136])
            .u32(0)
            .u16(10)
            .raw(&[1, 2, 3]);
        assert!(s.decode(&p.bytes, 8).unwrap_err().contains("fid_URB_TransferData"));
        p.bytes.truncate(20);
        assert!(s.decode(&p.bytes, 8).is_err());
        // A structure pointing at itself or past the list.
        let bad = Schema {
            top: 1,
            fields: vec![Field::structure("s", 0, 1)],
        };
        assert!(bad.decode(&[0; 8], 8).is_err());
        let unknown = Schema {
            top: 1,
            fields: vec![Field::simple("x", 999)],
        };
        assert!(unknown.decode(&[0; 8], 8).unwrap_err().contains("999"));
    }

    #[test]
    fn hub_device_information_reads_ids_strings_and_descriptors() {
        let s = hub_device();
        let config = [9u8, 2, 9, 0, 1, 1, 0, 0x80, 50];
        let p = Payload::new(8)
            .ptr(0x10)
            .ptr(0x20)
            .u32(3)
            .wide("USB Input Device")
            .wide(r"\??\USB#VID_0CF2&PID_A102#x")
            .raw(&[18, 1, 0x00, 0x02, 0, 0, 0, 64, 0xF2, 0x0C, 0x02, 0xA1, 0x00, 0x01, 1, 2, 3, 1])
            .u16(config.len() as u16)
            .raw(&config)
            .wide(r"\Device\USBPDO-7")
            .u8(0)
            .u32(2)
            .raw(&[3, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
            .u32(0)
            .u32(0x14)
            .u32(0)
            .u32(0x8086)
            .u32(0x7AE0)
            .u32(0x11)
            .u32(1)
            .u32(0)
            // Version 2 adds fields after these: they are left unread.
            .u32(5)
            .ansi("")
            .raw(&[0; 12]);
        let d = s.decode(&p.bytes, 8).unwrap();
        assert_eq!(d.int("fid_idVendor"), Some(0x0CF2));
        assert_eq!(d.int("fid_idProduct"), Some(0xA102));
        assert_eq!(d.text("fid_DeviceDescription"), Some("USB Input Device"));
        assert_eq!(d.bytes("fid_ConfigurationDescriptor"), Some(&config[..]));
        assert_eq!(d.int("fid_PortPathDepth"), Some(2));
        assert_eq!(d.ints("fid_PortPath").map(|p| p[..2].to_vec()), Some(vec![3, 2]));
        assert_eq!(d.int("fid_PciDevice"), Some(0x14));
    }

    /// A `TRACE_EVENT_INFO` buffer for `fields`, laid out as TDH fills it.
    pub fn trace_event_info(top: usize, fields: &[(&str, u32, u16, u16, u16, u16)]) -> Vec<u8> {
        let mut b = vec![0u8; tei::PROPERTIES + fields.len() * tei::PROPERTY_SIZE];
        b[tei::PROPERTY_COUNT..tei::PROPERTY_COUNT + 4]
            .copy_from_slice(&(fields.len() as u32).to_le_bytes());
        b[tei::TOP_LEVEL_PROPERTY_COUNT..tei::TOP_LEVEL_PROPERTY_COUNT + 4]
            .copy_from_slice(&(top as u32).to_le_bytes());
        for (i, (name, flags, a, members, count, length)) in fields.iter().enumerate() {
            let at = b.len() as u32;
            for u in name.encode_utf16().chain([0]) {
                b.extend(u.to_le_bytes());
            }
            let o = tei::PROPERTIES + i * tei::PROPERTY_SIZE;
            b[o..o + 4].copy_from_slice(&flags.to_le_bytes());
            b[o + 4..o + 8].copy_from_slice(&at.to_le_bytes());
            b[o + 8..o + 10].copy_from_slice(&a.to_le_bytes());
            b[o + 10..o + 12].copy_from_slice(&members.to_le_bytes());
            b[o + 16..o + 18].copy_from_slice(&count.to_le_bytes());
            b[o + 18..o + 20].copy_from_slice(&length.to_le_bytes());
        }
        b
    }

    /// `TRACE_EVENT_INFO` as TDH describes `s`: numbers with their size as their
    /// length, flags for counts and lengths.
    pub fn tei_of(s: &Schema) -> Vec<u8> {
        let rows: Vec<(String, u32, u16, u16, u16, u16)> = s
            .fields
            .iter()
            .map(|f| {
                let mut flags = 0;
                let (a, a2) = match f.kind {
                    Kind::Struct { first, members } => {
                        flags |= tei::PROPERTY_STRUCT;
                        (first, members)
                    }
                    Kind::Simple(t) => (t, f.out),
                };
                let count = match f.count {
                    Count::One => 1,
                    Count::Fixed(n) => {
                        flags |= tei::PROPERTY_PARAM_FIXED_COUNT;
                        n
                    }
                    Count::Field(j) => {
                        flags |= tei::PROPERTY_PARAM_COUNT;
                        j
                    }
                };
                let length = match (f.length, f.kind) {
                    (Length::Natural, Kind::Simple(t)) => size_of_intype(t, 8).unwrap_or(0) as u16,
                    (Length::Natural, Kind::Struct { .. }) => 0,
                    (Length::Fixed(n), _) => {
                        flags |= tei::PROPERTY_PARAM_FIXED_LENGTH;
                        n
                    }
                    (Length::Field(j), _) => {
                        flags |= tei::PROPERTY_PARAM_LENGTH;
                        j
                    }
                };
                (f.name.clone(), flags, a, a2, count, length)
            })
            .collect();
        let rows: Vec<(&str, u32, u16, u16, u16, u16)> = rows
            .iter()
            .map(|(n, f, a, a2, c, l)| (n.as_str(), *f, *a, *a2, *c, *l))
            .collect();
        trace_event_info(s.top, &rows)
    }

    /// A control transfer's completion with `data`, as event 22 carries it.
    fn control_completion(data: &[u8]) -> Vec<u8> {
        let mut setup = [0x21, 0x09, 0xE0, 0x03, 0x01, 0x00, 0, 0];
        setup[6..].copy_from_slice(&(data.len() as u16).to_le_bytes());
        Payload::new(8)
            .ptr(0xC0)
            .ptr(0xD0)
            .ptr(0)
            .ptr(0x1000)
            .ptr(0x2000)
            .u16(136)
            .u16(0x08)
            .u32(0)
            .ptr(0xD1)
            .ptr(0)
            .ptr(0)
            .u32(0)
            .u32(data.len() as u32)
            .ptr(0xAAAA)
            .ptr(0)
            .ptr(0)
            .raw(&[0; 64])
            .raw(&setup)
            .u32(0)
            .u16(data.len() as u16)
            .raw(data)
            .bytes
    }

    #[test]
    fn every_built_in_layout_reads_back_from_tdh_s_description() {
        for (provider, id) in [(UCX, 3), (UCX, 5), (UCX, 6), (UCX, 20), (UCX, 22), (UCX, 25), (UCX, 29), (UCX, 53), (HUB3, 6)] {
            let s = builtin(provider, id).unwrap();
            assert_eq!(Schema::from_trace_event_info(&tei_of(&s)).unwrap(), s, "event {id}");
        }
    }

    /// The ways a manifest can describe a completion's data, as TDH hands them
    /// over: each one reads the same bytes. (Before, a byte field with a length
    /// read as a single number, and the capture kept no data.)
    #[test]
    fn transfer_data_reads_as_bytes_however_tdh_describes_it() {
        use intype::*;
        let base = ucx_transfer(Urb::Control, Tail::StopWithData);
        let at = |name: &str| base.fields.iter().position(|f| f.name == name).unwrap();
        let (data_at, len) = (at("fid_URB_TransferData"), at("fid_URB_TransferDataLength") as u16);
        let data = [0xE0, 0x20, 0x00, 0x32, 0x11, 0x22, 0x33];
        let payload = control_completion(&data);
        let hex = outtype::HEXBINARY;
        let variants = [
            ("UInt8, count from a field", UINT8, Count::Field(len), Length::Natural, 0),
            ("UInt8, length from a field", UINT8, Count::One, Length::Field(len), 0),
            ("UInt8 as hexBinary, length from a field", UINT8, Count::One, Length::Field(len), hex),
            ("UInt8 as hexBinary, count from a field", UINT8, Count::Field(len), Length::Natural, hex),
            ("Int8, length from a field", INT8, Count::One, Length::Field(len), 0),
            ("UInt8, a fixed length", UINT8, Count::One, Length::Fixed(7), 0),
            ("Binary, length from a field", BINARY, Count::One, Length::Field(len), hex),
            ("Binary, count from a field", BINARY, Count::Field(len), Length::Natural, hex),
            ("Binary, a fixed length", BINARY, Count::One, Length::Fixed(7), 0),
            ("HexDump, length from a field", HEXDUMP, Count::One, Length::Field(len), 0),
        ];
        for (what, t, count, length, out) in variants {
            let mut s = base.clone();
            s.fields[data_at] = Field {
                name: "fid_URB_TransferData".into(),
                kind: Kind::Simple(t),
                count,
                length,
                out,
            };
            let tdh = Schema::from_trace_event_info(&tei_of(&s)).unwrap();
            assert_eq!(tdh, s, "{what}: TDH's description reads back");
            let d = tdh.decode(&payload, 8).unwrap();
            assert_eq!(d.bytes("fid_URB_TransferData"), Some(&data[..]), "{what}");
            assert_eq!(d.consumed(), payload.len(), "{what}: the whole event");
            assert_eq!(d.int("fid_URB_Setup_wLength"), Some(7), "{what}");
        }
        // An empty transfer: no bytes, and nothing read past the event.
        let empty = control_completion(&[]);
        let d = base.decode(&empty, 8).unwrap();
        assert_eq!(d.bytes("fid_URB_TransferData"), Some(&[][..]));
        assert_eq!(d.consumed(), empty.len());
        // A lone byte stays a number; one described as hexBinary is both.
        let one = |out| Schema {
            top: 1,
            fields: vec![Field {
                out,
                ..Field::simple("b", UINT8)
            }],
        };
        let (plain, as_hex) = (one(0), one(hex));
        let d = plain.decode(&[0x81], 8).unwrap();
        assert_eq!((d.int("b"), d.bytes("b")), (Some(0x81), None));
        let d = as_hex.decode(&[0x81], 8).unwrap();
        assert_eq!((d.int("b"), d.bytes("b")), (Some(0x81), Some(&[0x81u8][..])));
        // Binary data needs a length or a count.
        let blob = Schema {
            top: 1,
            fields: vec![Field::simple("x", BINARY)],
        };
        assert!(blob.decode(&[1, 2], 8).unwrap_err().contains("without a length"));
    }

    #[test]
    fn tdh_descriptions_become_schemas() {
        use intype::*;
        // The endpoint event as TDH describes it: three pointers, then a
        // structure whose members follow the top-level fields.
        let b = trace_event_info(
            4,
            &[
                ("fid_UsbDevice", 0, POINTER, 0, 1, 8),
                ("fid_Endpoint", 0, POINTER, 0, 1, 8),
                ("fid_PipeHandle", 0, POINTER, 0, 1, 8),
                ("fid_UCX_Endpoint_Descriptor", tei::PROPERTY_STRUCT, 4, 6, 1, 0),
                ("fid_bLength", 0, UINT8, 0, 1, 1),
                ("fid_bDescriptorType", 0, UINT8, 0, 1, 1),
                ("fid_bEndpointAddress", 0, UINT8, 0, 1, 1),
                ("fid_bmAttributes", 0, UINT8, 0, 1, 1),
                ("fid_wMaxPacketSize", 0, UINT16, 0, 1, 2),
                ("fid_bInterval", 0, UINT8, 0, 1, 1),
            ],
        );
        let s = Schema::from_trace_event_info(&b).unwrap();
        assert_eq!(s, ucx_endpoint());
        // Arrays: a fixed count, and one given by another field.
        let b = trace_event_info(
            3,
            &[
                ("PortPath", tei::PROPERTY_PARAM_FIXED_COUNT, UINT32, 0, 6, 4),
                ("Length", 0, UINT16, 0, 1, 2),
                ("Data", tei::PROPERTY_PARAM_COUNT, UINT8, 0, 1, 1),
            ],
        );
        let s = Schema::from_trace_event_info(&b).unwrap();
        assert_eq!(s.fields[0].count, Count::Fixed(6));
        assert_eq!(s.fields[1].count, Count::One);
        assert_eq!(s.fields[2].count, Count::Field(1));
        assert_eq!(s.fields[0].length, Length::Natural, "numbers keep their size");
        // Truncated or absurd buffers are refused.
        assert!(Schema::from_trace_event_info(&b[..120]).is_err());
        let mut absurd = b.clone();
        absurd[tei::TOP_LEVEL_PROPERTY_COUNT] = 9;
        assert!(Schema::from_trace_event_info(&absurd).is_err());
    }

    #[test]
    fn every_transfer_event_has_a_built_in_layout() {
        for id in [20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 34, 53, 62] {
            let s = builtin(UCX, id).unwrap_or_else(|| panic!("event {id}"));
            assert!(s.has("fid_UsbDevice") && s.has("fid_URB_Hdr_Function"), "{id}");
        }
        assert!(builtin(UCX, 22).unwrap().has("fid_URB_TransferData"));
        assert!(builtin(UCX, 25).unwrap().has("fid_URB_Timeout"));
        assert!(!builtin(UCX, 29).unwrap().has("fid_URB_Setup_bRequest"));
        assert!(builtin(UCX, 30).is_none(), "isochronous transfers aren't read");
        assert!(builtin(HUB3, 43).unwrap().has("fid_idVendor"));
        assert!(builtin(0x1234, 43).is_none());
    }

    #[test]
    fn the_cache_asks_tdh_once_and_keeps_the_built_in_layouts() {
        let mut c = Cache::default();
        let mut asked = 0;
        let e = c.get(UCX, 5, 0, || {
            asked += 1;
            None
        });
        assert_eq!(e.layouts().source(), Source::Builtin);
        assert!(e.layouts().first().is_some() && e.layouts().fallback().is_none());
        let again = c.get(UCX, 5, 0, || unreachable!());
        assert!(again.builtin.is_some());
        assert_eq!(asked, 1);
        let unknown = c.get(UCX, 999, 0, || None);
        assert_eq!(unknown.layouts().source(), Source::None);
        assert!(unknown.layouts().first().is_none());
        // Windows' layout is read first; the built-in one stays to fall back on.
        let both = c.get(UCX, 22, 1, || Some(Schema::default()));
        let l = both.layouts();
        assert_eq!(l.source(), Source::Tdh);
        assert!(l.first().unwrap().fields.is_empty());
        assert!(l.fallback().unwrap().has("fid_URB_TransferData"));
        assert_eq!((Source::Tdh.code(), Source::Builtin.text()), ("tdh", "built in"));
        // Windows' layouts of the events asked for, by provider, id and version.
        let picked = c.tdh_layouts(|p, id| p == UCX && ucx::WITH_DATA.contains(&id));
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].0, (UCX, 22, 1));
    }

    #[test]
    fn layouts_describe_their_fields_by_name_and_type_only() {
        let s = builtin(UCX, ucx::BULK_STOP_DATA).unwrap();
        let text = s.describe();
        assert!(text.starts_with("fid_UcxController pointer, fid_UsbDevice pointer, fid_PipeHandle pointer, "), "{text}");
        assert!(
            text.contains("fid_UCX_URB_BULK_OR_INTERRUPT_TRANSFER {fid_URB_Hdr_Length uint16, fid_URB_Hdr_Function uint16, ")
                && text.contains("fid_URB_ReservedHcd pointer[8]}, "),
            "{text}"
        );
        assert!(
            text.ends_with("fid_IRP_NtStatus uint32, fid_URB_TransferDataLength uint16, fid_URB_TransferData uint8[fid_URB_TransferDataLength]"),
            "{text}"
        );
        // As TDH may give the data: binary with its length in another field, shown
        // as hexBinary.
        let mut b = s.clone();
        let f = b.fields.iter_mut().find(|f| f.name == "fid_URB_TransferData").unwrap();
        f.kind = Kind::Simple(intype::BINARY);
        f.count = Count::One;
        f.length = Length::Field(7);
        f.out = outtype::HEXBINARY;
        let back = Schema::from_trace_event_info(&tei_of(&b)).unwrap();
        assert!(
            back.describe().ends_with("fid_URB_TransferData binary length fid_URB_TransferDataLength out 15"),
            "{}",
            back.describe()
        );
        assert_eq!(Schema::default().describe(), "");
    }
}
