//! Tests only: a configuration with a text of the test's own in every place the
//! configuration type has a text for. It is read from the type itself (a
//! `Deserializer` that answers whatever a field asks for), so a field added
//! anywhere in the configuration is found without anybody listing it.

use crate::config::Config;
use serde::{Deserialize, forward_to_deserialize_any};
use serde::de::value::Error;
use serde::de::{DeserializeSeed, Deserializer, EnumAccess, Error as _, Expected, IntoDeserializer, MapAccess, SeqAccess, VariantAccess, Visitor};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// What every planted text begins with; its place in the configuration follows.
pub const MARK: &str = "planted";

/// Texts tried in turn where a field takes only some (a colour, a number as text).
const OTHERS: [&str; 6] = ["#ff8800", "127.0.0.1:7733", "1", "true", "cpu.temp", "#ff8800ff"];

/// The configurations made, and the places of the texts in them.
#[derive(Default)]
pub struct Planted {
    pub configs: Vec<Config>,
    /// Places with a text: map keys and list indexes as `*`.
    pub texts: BTreeSet<String>,
    /// Maps whose keys are texts of their own (`…/*`).
    pub keys: BTreeSet<String>,
    /// Places with one of an enum's names.
    pub choices: BTreeSet<String>,
    /// Places the type can't say anything about (any JSON, an enum tagged inside).
    pub unknown: BTreeSet<String>,
}

#[derive(Default)]
struct Notes {
    texts: BTreeSet<String>,
    keys: BTreeSet<String>,
    choices: BTreeSet<String>,
    unknown: BTreeSet<String>,
    /// Which text a place gets, where the first wasn't taken.
    tries: BTreeMap<String, usize>,
    /// The place asked for last: the one at fault when reading fails.
    last: String,
    /// Places left out, as nothing that can be given there is taken.
    skip: BTreeSet<String>,
    /// The last of them.
    left_out: String,
    /// Which variant enums get in this round, and the most any has.
    variant: usize,
    variants: usize,
}

/// Every configuration it takes to have each variant of each enum once.
pub fn plant() -> Planted {
    let notes = RefCell::new(Notes::default());
    let mut out = Planted::default();
    let mut round = 0;
    loop {
        notes.borrow_mut().variant = round;
        let mut failures = 0;
        let config = loop {
            match Config::deserialize(Plant { path: String::new(), notes: &notes }) {
                Ok(c) => break c,
                Err(e) => {
                    failures += 1;
                    let e = e.to_string();
                    let mut n = notes.borrow_mut();
                    assert!(failures < 5000, "{} {e}", n.last);
                    let last = n.last.clone();
                    let tries = n.tries.entry(last.clone()).or_default();
                    *tries += 1;
                    // Something is missing that was left out before, not wrong here.
                    let missing = e.contains("missing field") || e.contains("invalid length");
                    if *tries <= OTHERS.len() && !missing && !e.starts_with("no sample") {
                        continue;
                    }
                    // Left out, or when it must be there, what it is a part of.
                    let mut at = if missing { n.left_out.as_str() } else { last.as_str() };
                    while n.skip.contains(at) {
                        at = at.rsplit_once('/').expect("the whole configuration can't be left out").0;
                    }
                    let at = at.to_string();
                    if !missing {
                        n.unknown.insert(at.clone());
                    }
                    n.left_out.clone_from(&at);
                    n.skip.insert(at);
                }
            }
        };
        out.configs.push(config);
        round += 1;
        if round >= notes.borrow().variants {
            break;
        }
    }
    let n = notes.into_inner();
    (out.texts, out.keys, out.choices, out.unknown) = (n.texts, n.keys, n.choices, n.unknown);
    out
}

struct Plant<'a> {
    path: String,
    notes: &'a RefCell<Notes>,
}

impl<'a> Plant<'a> {
    fn at(&self, step: &str) -> Plant<'a> {
        Plant { path: format!("{}/{step}", self.path), notes: self.notes }
    }

    fn place(&self) -> &Plant<'a> {
        self
    }

    fn set_last(&self) {
        self.notes.borrow_mut().last.clone_from(&self.path);
    }

    fn skipped(&self) -> bool {
        self.notes.borrow().skip.contains(&self.path)
    }

    fn text(&self) -> String {
        let mut n = self.notes.borrow_mut();
        n.texts.insert(self.path.clone());
        n.last.clone_from(&self.path);
        match n.tries.get(&self.path) {
            None | Some(0) => format!("{MARK} {}", self.path),
            Some(i) => OTHERS[i - 1].to_string(),
        }
    }
}

macro_rules! numbers {
    ($($method:ident => $visit:ident($value:expr)),* $(,)?) => {
        $(fn $method<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
            self.place().set_last();
            v.$visit($value)
        })*
    };
}

impl<'de> Deserializer<'de> for Plant<'_> {
    type Error = Error;

    /// Serde asks for "anything" where a type takes several shapes (an enum tagged
    /// inside, any JSON): the type can't say what, so such a place is left out and
    /// noted.
    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        self.set_last();
        Err(Error::custom(format!("no sample for {}", &v as &dyn Expected)))
    }

    numbers! {
        deserialize_bool => visit_bool(true),
        deserialize_i8 => visit_i8(1),
        deserialize_i16 => visit_i16(1),
        deserialize_i32 => visit_i32(1),
        deserialize_i64 => visit_i64(1),
        deserialize_u8 => visit_u8(1),
        deserialize_u16 => visit_u16(1),
        deserialize_u32 => visit_u32(1),
        deserialize_u64 => visit_u64(1),
        deserialize_f32 => visit_f32(1.0),
        deserialize_f64 => visit_f64(1.0),
    }

    fn deserialize_char<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_char('x')
    }
    fn deserialize_str<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_string(self.text())
    }
    fn deserialize_string<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_string(self.text())
    }
    fn deserialize_bytes<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_string(self.text())
    }
    fn deserialize_byte_buf<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_string(self.text())
    }
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        if self.skipped() {
            return v.visit_none();
        }
        v.visit_some(self)
    }
    fn deserialize_unit<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn deserialize_unit_struct<V: Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, Error> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_seq<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_seq(Items { plant: self, left: 1 })
    }
    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        v.visit_seq(Items { plant: self, left: len })
    }
    fn deserialize_tuple_struct<V: Visitor<'de>>(self, _: &'static str, len: usize, v: V) -> Result<V::Value, Error> {
        v.visit_seq(Items { plant: self, left: len })
    }
    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_map(Entry { plant: self, left: true })
    }
    fn deserialize_struct<V: Visitor<'de>>(self, _: &'static str, fields: &'static [&'static str], v: V) -> Result<V::Value, Error> {
        v.visit_map(Fields { plant: self, fields, next: 0 })
    }
    fn deserialize_enum<V: Visitor<'de>>(self, _: &'static str, variants: &'static [&'static str], v: V) -> Result<V::Value, Error> {
        let mut n = self.notes.borrow_mut();
        n.variants = n.variants.max(variants.len());
        n.choices.insert(self.path.clone());
        n.last.clone_from(&self.path);
        let chosen = variants[n.variant.min(variants.len() - 1)];
        drop(n);
        v.visit_enum(Variant { plant: self, chosen })
    }
    fn deserialize_identifier<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_string(self.text())
    }
    fn deserialize_ignored_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit_unit()
    }
}

struct Items<'a> {
    plant: Plant<'a>,
    left: usize,
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = Error;
    fn next_element_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<Option<T::Value>, Error> {
        let item = self.plant.at("*");
        if self.left == 0 || item.skipped() {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(item).map(Some)
    }
}

/// One entry of a map with keys of its own.
struct Entry<'a> {
    plant: Plant<'a>,
    left: bool,
}

impl<'de> MapAccess<'de> for Entry<'_> {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        let at = self.plant.at("*");
        if !std::mem::take(&mut self.left) || at.skipped() {
            return Ok(None);
        }
        seed.deserialize(Key(at)).map(Some)
    }
    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.plant.at("*"))
    }
}

/// The key of such an entry: a text, a number or one of an enum's names.
struct Key<'a>(Plant<'a>);

impl<'a> Key<'a> {
    fn place(&self) -> &Plant<'a> {
        &self.0
    }
}

impl<'de> Deserializer<'de> for Key<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        self.0.notes.borrow_mut().keys.insert(self.0.path.clone());
        v.visit_string(format!("{MARK} {}", self.0.path))
    }

    numbers! {
        deserialize_u8 => visit_u8(1),
        deserialize_u16 => visit_u16(1),
        deserialize_u32 => visit_u32(1),
        deserialize_u64 => visit_u64(1),
        deserialize_i32 => visit_i32(1),
        deserialize_i64 => visit_i64(1),
    }

    fn deserialize_enum<V: Visitor<'de>>(self, name: &'static str, variants: &'static [&'static str], v: V) -> Result<V::Value, Error> {
        self.0.deserialize_enum(name, variants, v)
    }

    forward_to_deserialize_any! {
        bool i8 i16 f32 f64 char str string bytes byte_buf option unit unit_struct newtype_struct seq
        tuple tuple_struct map struct identifier ignored_any
    }
}

struct Fields<'a> {
    plant: Plant<'a>,
    fields: &'static [&'static str],
    next: usize,
}

impl<'de> MapAccess<'de> for Fields<'_> {
    type Error = Error;
    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Error> {
        while self.fields.get(self.next).is_some_and(|f| self.plant.at(f).skipped()) {
            self.next += 1;
        }
        let Some(name) = self.fields.get(self.next) else {
            return Ok(None);
        };
        seed.deserialize(IntoDeserializer::<Error>::into_deserializer(*name)).map(Some)
    }
    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Error> {
        let name = self.fields[self.next];
        self.next += 1;
        seed.deserialize(self.plant.at(name))
    }
}

struct Variant<'a> {
    plant: Plant<'a>,
    chosen: &'static str,
}

impl<'de, 'a> EnumAccess<'de> for Variant<'a> {
    type Error = Error;
    type Variant = Variant<'a>;
    fn variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<(T::Value, Self::Variant), Error> {
        let name = seed.deserialize(IntoDeserializer::<Error>::into_deserializer(self.chosen))?;
        Ok((name, self))
    }
}

impl<'de> VariantAccess<'de> for Variant<'_> {
    type Error = Error;
    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self.plant.at(self.chosen))
    }
    fn tuple_variant<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        self.plant.at(self.chosen).deserialize_tuple(len, v)
    }
    fn struct_variant<V: Visitor<'de>>(self, fields: &'static [&'static str], v: V) -> Result<V::Value, Error> {
        self.plant.at(self.chosen).deserialize_struct("", fields, v)
    }
}
