//! Finding numbers that aren't finite (infinity, NaN) anywhere in a value.
//!
//! JSON can't hold them: `serde_json` writes them as `null`, which then doesn't load
//! as a number, so a configuration saved with one fails to load next time. They get
//! in easily: `1e39` in a request parses to infinity in an `f32` field. The check
//! walks a value the way serde serialises it, so it covers every type, including
//! fields added later, and names the path to the number it found.

use serde::Serialize;
use serde::ser::{self, Impossible};
use std::fmt;

/// The path to the first number in `value` that isn't finite, such as
/// `effect.palette[2].pos` (`""` when `value` itself is that number); `None` when
/// every number is finite.
pub fn non_finite<T: Serialize + ?Sized>(value: &T) -> Option<String> {
    match value.serialize(Finder) {
        Err(Found::At(path)) => Some(path),
        _ => None,
    }
}

/// How the walk ends early.
#[derive(Debug)]
enum Found {
    /// A number that isn't finite, at this path (built from the inside out).
    At(String),
    /// The value failed to serialise for another reason: not this check's business.
    Other,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Found::At(path) => write!(f, "{path} is not a finite number"),
            Found::Other => f.write_str("not serialisable"),
        }
    }
}

impl std::error::Error for Found {}

impl ser::Error for Found {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Found::Other
    }
}

/// One step of a path.
enum Step {
    Field(&'static str),
    Index(usize),
    Key(String),
}

impl Found {
    /// The same finding seen from one level further out, from `step`.
    fn within(self, step: Step) -> Self {
        let Found::At(inner) = self else {
            return self;
        };
        let head = match step {
            Step::Field(name) => name.to_string(),
            Step::Index(i) => format!("[{i}]"),
            Step::Key(key) => format!("[{key:?}]"),
        };
        Found::At(match inner.chars().next() {
            None => head,
            Some('[') => head + &inner,
            Some(_) => format!("{head}.{inner}"),
        })
    }
}

fn check(finite: bool) -> Result<(), Found> {
    if finite {
        Ok(())
    } else {
        Err(Found::At(String::new()))
    }
}

/// A serializer that writes nothing and stops at the first number that isn't finite.
struct Finder;

impl ser::Serializer for Finder {
    type Ok = ();
    type Error = Found;
    type SerializeSeq = Elements;
    type SerializeTuple = Elements;
    type SerializeTupleStruct = Elements;
    type SerializeTupleVariant = Elements;
    type SerializeMap = Entries;
    type SerializeStruct = Fields;
    type SerializeStructVariant = Fields;

    fn serialize_f32(self, v: f32) -> Result<(), Found> {
        check(v.is_finite())
    }
    fn serialize_f64(self, v: f64) -> Result<(), Found> {
        check(v.is_finite())
    }
    fn serialize_bool(self, _: bool) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_i8(self, _: i8) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_i16(self, _: i16) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_i32(self, _: i32) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_i64(self, _: i64) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_i128(self, _: i128) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_u8(self, _: u8) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_u16(self, _: u16) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_u32(self, _: u32) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_u64(self, _: u64) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_u128(self, _: u128) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_char(self, _: char) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_str(self, _: &str) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Found> {
        value.serialize(Finder)
    }
    fn serialize_unit(self) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, _: &'static str) -> Result<(), Found> {
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Found> {
        value.serialize(Finder)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Found> {
        value
            .serialize(Finder)
            .map_err(|e| e.within(Step::Field(variant)))
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Elements, Found> {
        Ok(Elements(0))
    }
    fn serialize_tuple(self, _: usize) -> Result<Elements, Found> {
        Ok(Elements(0))
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Elements, Found> {
        Ok(Elements(0))
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Elements, Found> {
        Ok(Elements(0))
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Entries, Found> {
        Ok(Entries(None))
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Fields, Found> {
        Ok(Fields)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Fields, Found> {
        Ok(Fields)
    }
}

/// The elements of a list or tuple, counted for the path.
struct Elements(usize);

impl Elements {
    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Found> {
        let i = self.0;
        self.0 += 1;
        value
            .serialize(Finder)
            .map_err(|e| e.within(Step::Index(i)))
    }
}

impl ser::SerializeSeq for Elements {
    type Ok = ();
    type Error = Found;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Found> {
        self.element(value)
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

impl ser::SerializeTuple for Elements {
    type Ok = ();
    type Error = Found;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Found> {
        self.element(value)
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

impl ser::SerializeTupleStruct for Elements {
    type Ok = ();
    type Error = Found;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Found> {
        self.element(value)
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

impl ser::SerializeTupleVariant for Elements {
    type Ok = ();
    type Error = Found;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Found> {
        self.element(value)
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

/// A map's entries, each named by its key (as JSON would show it).
struct Entries(Option<String>);

impl ser::SerializeMap for Entries {
    type Ok = ();
    type Error = Found;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Found> {
        self.0 = Some(key.serialize(KeyText).unwrap_or_default());
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Found> {
        let key = self.0.take().unwrap_or_default();
        value
            .serialize(Finder)
            .map_err(|e| e.within(Step::Key(key)))
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

/// A struct's fields.
struct Fields;

impl ser::SerializeStruct for Fields {
    type Ok = ();
    type Error = Found;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Found> {
        value
            .serialize(Finder)
            .map_err(|e| e.within(Step::Field(key)))
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

impl ser::SerializeStructVariant for Fields {
    type Ok = ();
    type Error = Found;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Found> {
        value
            .serialize(Finder)
            .map_err(|e| e.within(Step::Field(key)))
    }
    fn end(self) -> Result<(), Found> {
        Ok(())
    }
}

/// A map key as text: strings, numbers, booleans and characters. Anything else
/// gives no text (the path then shows `[""]`).
struct KeyText;

impl ser::Serializer for KeyText {
    type Ok = String;
    type Error = Found;
    type SerializeSeq = Impossible<String, Found>;
    type SerializeTuple = Impossible<String, Found>;
    type SerializeTupleStruct = Impossible<String, Found>;
    type SerializeTupleVariant = Impossible<String, Found>;
    type SerializeMap = Impossible<String, Found>;
    type SerializeStruct = Impossible<String, Found>;
    type SerializeStructVariant = Impossible<String, Found>;

    fn serialize_str(self, v: &str) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_char(self, v: char) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_bool(self, v: bool) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_i8(self, v: i8) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_i16(self, v: i16) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_i32(self, v: i32) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_i64(self, v: i64) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_u8(self, v: u8) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_u16(self, v: u16) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_u32(self, v: u32) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_u64(self, v: u64) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_f32(self, v: f32) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_f64(self, v: f64) -> Result<String, Found> {
        Ok(v.to_string())
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<String, Found> {
        Err(Found::Other)
    }
    fn serialize_none(self) -> Result<String, Found> {
        Err(Found::Other)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<String, Found> {
        value.serialize(KeyText)
    }
    fn serialize_unit(self) -> Result<String, Found> {
        Err(Found::Other)
    }
    fn serialize_unit_struct(self, name: &'static str) -> Result<String, Found> {
        Ok(name.to_string())
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<String, Found> {
        Ok(variant.to_string())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<String, Found> {
        value.serialize(KeyText)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<String, Found> {
        Err(Found::Other)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Found> {
        Err(Found::Other)
    }
    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Found> {
        Err(Found::Other)
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, Found> {
        Err(Found::Other)
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, Found> {
        Err(Found::Other)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Found> {
        Err(Found::Other)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeStruct, Found> {
        Err(Found::Other)
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, Found> {
        Err(Found::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::EffectSpec;
    use crate::scene::LayerSpec;
    use std::collections::BTreeMap;

    #[test]
    fn finds_and_names_numbers_that_are_not_finite() {
        assert_eq!(non_finite(&1.5f32), None);
        assert_eq!(non_finite(&f32::NAN).as_deref(), Some(""));
        let layer: LayerSpec = serde_json::from_value(serde_json::json!({
            "effect": { "type": "gradient", "angle": 1e39,
                        "palette": [ { "pos": 0, "color": "#000000" }, { "pos": 1, "color": "#ffffff" } ] }
        }))
        .unwrap();
        assert_eq!(
            non_finite(&layer).as_deref(),
            Some("effect.angle"),
            "1e39 is infinity in an f32"
        );
        let mut layer = LayerSpec::new(
            "x",
            EffectSpec::Solid {
                color: crate::Rgb::WHITE,
            },
        );
        assert_eq!(non_finite(&layer), None);
        layer.opacity =
            serde_json::from_value(serde_json::json!({ "signal": "gpu.temp", "input": [30, 90] }))
                .unwrap();
        if let crate::Param::Bound(b) = &mut layer.opacity {
            b.input[1] = f32::INFINITY;
        }
        assert_eq!(non_finite(&layer).as_deref(), Some("opacity.input[1]"));
        // Lists, map keys and options.
        let palette = serde_json::json!([ { "pos": 0, "color": "#000000" }, { "pos": 0.5, "color": "#ffffff" } ]);
        let mut spec: crate::palette::PaletteSpec = serde_json::from_value(palette).unwrap();
        if let crate::palette::PaletteSpec::Stops(s) = &mut spec {
            s[1].pos = f32::NEG_INFINITY;
        }
        assert_eq!(non_finite(&spec).as_deref(), Some("[1].pos"));
        let map: BTreeMap<String, Option<f64>> = [
            ("a".to_string(), Some(1.0)),
            ("lianli:x".to_string(), Some(f64::NAN)),
        ]
        .into();
        assert_eq!(non_finite(&map).as_deref(), Some("[\"lianli:x\"]"));
    }
}
