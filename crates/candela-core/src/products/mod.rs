//! Real products: front-view drawings and every LED's position, in millimetres.
//!
//! One source of truth: a product model ([`ProductModel`]) makes both the zones a
//! driver or virtual device reports and the drawing `GET /api/devices/{id}/drawing`
//! serves, through [`ModelBuilder`]. An LED drawn at `(x, y)` mm in a drawing of
//! `size_mm` `[w, h]` is at `(x / w, y / h)` in the device's own space, exactly where
//! the engine renders it, so previews, the canvas and per-device effects agree.
//!
//! Drawings are "spec drawings": orthographic front views from published
//! dimensions (no photos traced, no logos or trademarks), as paths with a role
//! (`body`, `detail`, `screen`, `diffuser`, `outline`) and a level of detail. The
//! facts behind each product, with their sources and what is a guess, are in the
//! module docs. Products without a model get a generic drawing for their kind made
//! from their zones ([`generic`]).

pub mod asus;
pub mod catalog;
pub mod chain;
pub mod channels;
pub mod component;
pub mod corsair;
pub mod corsair_rgb;
mod drawing;
pub mod generic;
pub mod icue_link;
pub mod keychron;
pub mod lianli;
pub mod parts;
pub mod svg;

pub use drawing::{
    DrawPath, Drawing, DrawingZone, HeaderItem, LedShape, LedSpec, LedSpot, Model, ModelBuilder, PathRole,
    ProductModel, ProductRef, ScreenSpot, SlotSpot, ZoneGroup, ZoneSpec,
};
/// Kept at its old path: the Galahad II LCD's geometry.
pub use lianli::galahad_ii;

/// Millimetres per canvas unit for a device's default size on the canvas: the
/// 100 × 100 canvas is 1.6 m square, so devices start at true relative size.
pub const MM_PER_CANVAS_UNIT: f32 = 16.0;

/// Checks a structured setup of `kind` without its device (one that isn't running)
/// and returns it normalised, as the device would take it. `limits` are the ones the
/// device gave with its setup when it last ran ([`crate::Setup::limits`]), when
/// known: a channel setup is checked against them; without them only what doesn't
/// depend on the device is (it is checked again when the device opens).
pub fn check_setup(kind: &str, value: &serde_json::Value, limits: Option<&serde_json::Value>) -> Result<serde_json::Value, String> {
    match kind {
        corsair::ls100::SETUP_KIND => corsair::ls100::Ls100Setup::parse(value).map(|s| s.to_value()),
        k if channels::is_kind(k) => {
            use channels::{ChannelsSetup, Limits, MAX_CHANNELS, MAX_ENTRIES};
            let limits = match limits.and_then(Limits::from_value) {
                Some(l) => l,
                None => {
                    // Not known: as many channels as the value has, each as long as
                    // a channel can be described.
                    let n = value.get("channels").and_then(serde_json::Value::as_array).map_or(0, Vec::len);
                    if n > MAX_CHANNELS {
                        return Err(format!("{n} channels: at most {MAX_CHANNELS}"));
                    }
                    Limits::new(n, MAX_ENTRIES * usize::from(channels::MAX_COUNT) * component::MAX_LEDS)
                }
            };
            ChannelsSetup::parse(value, &limits, &component::registry()).map(|s| s.to_value())
        }
        corsair::memory::SETUP_KIND => corsair::memory::check(value),
        other => Err(format!("unknown setup kind {other}")),
    }
}

/// Test helpers shared by the product modules.
#[cfg(test)]
pub(crate) mod testing {
    use super::Model;
    use crate::layout::device_space_points;

    /// Every LED of a model sits where the engine places it, and the drawing's zones
    /// match the model's.
    pub(crate) fn assert_consistent(m: &Model) {
        // Device space is the box round the whole drawing.
        let [w, h] = m.drawing.whole_mm();
        let local = device_space_points(0, &m.zones);
        assert_eq!(local.len(), m.drawing.leds.len());
        for (p, l) in local.iter().zip(&m.drawing.leds) {
            assert!(
                (p.x * w - l.x).abs() < 0.05 && (p.y * h - l.y).abs() < 0.05,
                "engine ({}, {}) vs drawing ({}, {})",
                p.x * w,
                p.y * h,
                l.x,
                l.y
            );
            assert!((0.0..=w).contains(&l.x) && (0.0..=h).contains(&l.y), "{l:?} outside {w} x {h}");
        }
        assert_eq!(m.zones.len(), m.drawing.zones.len());
        let mut start = 0;
        for (z, dz) in m.zones.iter().zip(&m.drawing.zones) {
            assert_eq!(z.led_count, dz.count);
            assert_eq!(dz.start, start);
            assert_eq!(z.name, dz.name);
            assert_eq!(z.product, dz.product);
            start += dz.count;
        }
        for l in &m.drawing.leds {
            assert!(usize::from(l.zone) < m.zones.len());
        }
    }
}
