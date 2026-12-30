//! Product drawings: what `GET /api/devices/{id}/drawing` serves, and the builder
//! that makes a device's zones and its drawing from one geometry.

use crate::device::{DeviceOption, DeviceResult, Setup, ZoneInfo, ZoneLayout};
use crate::fan::FanChannel;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

/// Serialises millimetres rounded to 0.01 mm, as plain decimals (an `f32` widened
/// to `f64` would show its binary noise: 366.29998779296875).
pub(crate) mod mm_json {
    use super::*;
    use serde::ser::SerializeSeq;

    fn round(v: f32) -> f64 {
        (f64::from(v) * 100.0).round() / 100.0
    }

    pub fn one<S: Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(round(*v))
    }

    pub fn many<S: Serializer>(v: &[f32], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(v.len()))?;
        for x in v {
            seq.serialize_element(&round(*x))?;
        }
        seq.end()
    }

    pub fn pair<S: Serializer>(v: &[f32; 2], s: S) -> Result<S::Ok, S::Error> {
        many(v, s)
    }

    pub fn points<S: Serializer>(v: &[[f32; 2]], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(v.len()))?;
        for p in v {
            seq.serialize_element(&[round(p[0]), round(p[1])])?;
        }
        seq.end()
    }
}

/// Which product a drawing shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProductRef {
    /// Catalogue id (`"lianli.galahad2_lcd"`), or `"generic.<kind>"` for a generic
    /// drawing.
    pub id: String,
    pub name: String,
    /// `None` for generic drawings.
    pub vendor: Option<String>,
    /// The configuration drawn, e.g. `"360 · stock fans"`.
    pub variant: Option<String>,
}

/// What a path is, which decides how the UI draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathRole {
    /// The filled silhouette (with the outline stroke).
    Body,
    /// Lines inside the silhouette: hub, blades, keycaps, fins.
    Detail,
    /// An opening one looks into, darker than the body: a cooler's fins between the
    /// shroud and the backplate, a vent.
    Recess,
    /// A trim of another material on the body, lighter than it: a metal strip, a
    /// bracket.
    Trim,
    /// An LCD's picture area.
    Screen,
    /// A light guide or diffuser that glows with its zone's LEDs.
    Diffuser,
    /// A thin outline that isn't part of the product's body (a zone's area in a
    /// generic drawing, the edge of a part that is not fitted).
    Outline,
}

/// One path of a drawing, in millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawPath {
    pub role: PathRole,
    /// SVG path data in millimetres, origin at the top-left of the drawing.
    pub d: String,
    /// Level of detail: 1 silhouette, 2 main details, 3 fine details.
    pub lod: u8,
    /// The zone this path belongs to (a diffuser), for highlighting.
    pub zone: Option<u16>,
}

/// How to draw a lit LED.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedShape {
    /// A circle `w` across.
    Dot,
    /// A rounded rectangle (strip SMDs, light-bar segments).
    Rect,
    /// A keycap face (per-key keyboards).
    Key,
}

/// One addressable LED of a drawing, in output order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LedSpot {
    /// Centre, in millimetres.
    #[serde(serialize_with = "mm_json::one")]
    pub x: f32,
    #[serde(serialize_with = "mm_json::one")]
    pub y: f32,
    /// Size of the drawn LED, in millimetres.
    #[serde(serialize_with = "mm_json::one")]
    pub w: f32,
    #[serde(serialize_with = "mm_json::one")]
    pub h: f32,
    pub shape: LedShape,
    /// Zone index.
    pub zone: u16,
    /// Further places showing the same colour (SL-INF frame LEDs lit on the top and
    /// the bottom strip): drawn, but not addressable on their own.
    #[serde(serialize_with = "mm_json::points")]
    pub copies: Vec<[f32; 2]>,
}

/// A zone of a drawing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawingZone {
    pub name: String,
    /// Index of the zone's first LED in `leds`.
    pub start: usize,
    pub count: usize,
    /// Catalogue id of the component, if the zone is one.
    pub product: Option<String>,
    /// The zone's area, `[x, y, w, h]` in millimetres.
    #[serde(serialize_with = "mm_json::many")]
    pub rect_mm: [f32; 4],
    /// The kind of slot on another product the zone sits on, as [`SlotSpot::kind`]
    /// names it: `"cpu"` for a pump head or CPU block, which the layout puts on a
    /// motherboard's CPU socket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<String>,
}

/// Where the live picture of an LCD built into the product goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScreenSpot {
    /// The LCD's id (`GET /api/lcds`), when known.
    pub lcd: Option<String>,
    /// The picture area, `[x, y, w, h]` in millimetres.
    #[serde(serialize_with = "mm_json::many")]
    pub rect_mm: [f32; 4],
    /// When `lcd` is unknown or not present: an LCD id prefix the service looks for
    /// among the running screens (`"lianli_hid_lcd:0416:7391:"`).
    #[serde(skip)]
    pub lcd_match: Option<String>,
    /// When the screen is a USB device of its own beside the device's controller,
    /// and neither names the other (an ELITE LCD cap on a COMMANDER CORE's pump
    /// head): the LCD id prefixes it may have (`"corsair_lcd:1b1c:0c33:"`). The
    /// service pairs one such screen with the device: the one the user picked, else
    /// the only one when there is one such device too, else the one on the same USB
    /// hub (`docs/protocols/corsair-commander-core-lcd.md`, section 7.5).
    #[serde(skip)]
    pub pairs_with: Vec<String>,
}

/// A place on a product where another device goes, such as a memory slot or the
/// CPU socket of a motherboard: the layout offers to put a device of that kind (or
/// a zone that [mounts](DrawingZone::mount) there) right there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlotSpot {
    /// What goes in it: a kind of device, as `DeviceKind` names it (`"memory"`), or
    /// `"cpu"` for a CPU socket, where a pump head or CPU block sits.
    pub kind: String,
    /// The slot's name on the product (`"DIMM_A1"`, `"AM5"`, `"CPU1"`).
    pub name: String,
    /// The slot's area, `[x, y, w, h]` in millimetres. A device put in it lies along
    /// the slot's long side, centred on it.
    #[serde(serialize_with = "mm_json::many")]
    pub rect_mm: [f32; 4],
}

/// A front-view line drawing of a product with every LED placed on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// Width and height of the product in millimetres: what its placement on the
    /// layout is the rectangle of. An LED at `(x, y)` sits at `(x / w, y / h)` in
    /// that rectangle.
    #[serde(serialize_with = "mm_json::many")]
    pub size_mm: [f32; 2],
    /// Width and height of the whole drawing where it is larger than the product:
    /// a motherboard with what is plugged into its headers hanging below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_mm: Option<[f32; 2]>,
    pub product: ProductRef,
    /// `false` for a generic drawing made from the zones (unknown products).
    pub exact: bool,
    /// A photo of the whole product under the paths and LEDs: an address on this service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    pub paths: Vec<DrawPath>,
    /// One entry per LED in output order (all zones concatenated).
    pub leds: Vec<LedSpot>,
    pub zones: Vec<DrawingZone>,
    pub screen: Option<ScreenSpot>,
    /// Zones that sit together and are moved as one piece, such as the fans chained
    /// on one port of a hub (a row). Placing a device splits it into these by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<ZoneGroup>,
    /// What is plugged into a motherboard's addressable headers, those with LEDs
    /// only: each is an item of its own on the layout by default, while the board
    /// keeps its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HeaderItem>,
    /// The drawing's size up to 0.2.0-beta.1, when a motherboard's header chains
    /// (also those without LEDs) were inside its box: what a placement saved then,
    /// without its drawing's size, was made for. `None` where nothing changed.
    #[serde(skip)]
    pub old_mm: Option<[f32; 2]>,
    /// Places where other devices go (a motherboard's memory slots and CPU
    /// sockets).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<SlotSpot>,
}

/// Something on a motherboard's header (see [`Drawing::headers`]): a strip, or a
/// row of the same fans.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderItem {
    /// Its name, unique on the board: the header's, or for parts set up on it the
    /// row's (`"ADD_GEN2_3 · QL120 RGB · 1–3"`). Saved parts are found by it.
    pub name: String,
    /// The header's name.
    pub header: String,
    /// What is on it, where the setup says so (`"QL120 RGB"`); else the header.
    pub label: String,
    /// The first zone.
    pub zone: u16,
    /// How many zones, from `zone`.
    pub zones: u16,
}

impl Drawing {
    /// The size of all that is drawn: [`Drawing::full_mm`], or the product's.
    pub fn whole_mm(&self) -> [f32; 2] {
        self.full_mm.unwrap_or(self.size_mm)
    }

    /// Whether zone `zone` hangs below the product (on a motherboard's header).
    pub fn hangs(&self, zone: usize) -> bool {
        self.zones.get(zone).is_some_and(|z| below(z.rect_mm, self.size_mm))
    }

    /// Whether it is a motherboard: it has a CPU socket.
    pub fn is_board(&self) -> bool {
        self.slots.iter().any(|s| s.kind == crate::layout::sockets::CPU)
    }

    /// Sets [`Drawing::full_mm`] from the zones with LEDs.
    pub(crate) fn measure(&mut self) {
        let [w, h] = self.size_mm;
        let full = self
            .zones
            .iter()
            .filter(|z| z.count > 0 && below(z.rect_mm, self.size_mm))
            .fold([w, h], |[fw, fh], z| [fw.max(z.rect_mm[0] + z.rect_mm[2]), fh.max(z.rect_mm[1] + z.rect_mm[3])]);
        self.full_mm = (full != [w, h]).then(|| full.map(mm));
    }
}

/// Whether a zone's area starts below a product `size` big.
fn below(rect: [f32; 4], size: [f32; 2]) -> bool {
    rect[1] >= size[1]
}

/// Consecutive zones that belong together physically (see [`Drawing::groups`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneGroup {
    pub name: String,
    /// The first zone.
    pub zone: u16,
    /// How many zones, from `zone`.
    pub zones: u16,
}

/// A product's zones and drawing, made from one geometry so they always agree.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub zones: Vec<ZoneInfo>,
    pub drawing: Drawing,
}

/// One LED for [`ModelBuilder`], in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct LedSpec {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub shape: LedShape,
    pub copies: Vec<[f32; 2]>,
}

impl LedSpec {
    /// A round LED `d` across.
    pub fn dot(x: f32, y: f32, d: f32) -> Self {
        Self {
            x,
            y,
            w: d,
            h: d,
            shape: LedShape::Dot,
            copies: Vec::new(),
        }
    }

    /// A rectangular LED (strip SMD).
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            shape: LedShape::Rect,
            w,
            h,
            ..Self::dot(x, y, w)
        }
    }

    /// A keycap.
    pub fn key(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            shape: LedShape::Key,
            w,
            h,
            ..Self::dot(x, y, w)
        }
    }

    /// Adds a place showing the same colour.
    pub fn with_copy(mut self, x: f32, y: f32) -> Self {
        self.copies.push([x, y]);
        self
    }
}

/// One zone for [`ModelBuilder`].
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneSpec {
    pub name: String,
    pub product: Option<String>,
    /// The zone's area in millimetres; grown to hold every LED if needed.
    pub rect_mm: [f32; 4],
    pub leds: Vec<LedSpec>,
    /// Per-LED names (keys); empty when there are none.
    pub names: Vec<String>,
    pub resizable: Option<[usize; 2]>,
    /// See [`DrawingZone::mount`].
    pub mount: Option<String>,
}

impl ZoneSpec {
    pub fn new(name: impl Into<String>, rect_mm: [f32; 4], leds: Vec<LedSpec>) -> Self {
        Self {
            name: name.into(),
            product: None,
            rect_mm,
            leds,
            names: Vec::new(),
            resizable: None,
            mount: None,
        }
    }

    pub fn product(mut self, id: &str) -> Self {
        self.product = Some(id.to_string());
        self
    }

    pub fn resizable(mut self, min: usize, max: usize) -> Self {
        self.resizable = Some([min, max]);
        self
    }

    pub fn names(mut self, names: Vec<String>) -> Self {
        self.names = names;
        self
    }

    /// The zone sits on a slot of kind `kind` of another product (see
    /// [`DrawingZone::mount`]).
    pub fn mount(mut self, kind: Option<&str>) -> Self {
        self.mount = kind.map(str::to_string);
        self
    }
}

/// Rounds a millimetre value to 0.01 mm, the precision drawings are served with.
fn mm(v: f32) -> f32 {
    ((f64::from(v) * 100.0).round() / 100.0) as f32
}

/// Builds a [`Model`]: paths and zones in millimetres in, [`ZoneInfo`]s (with
/// `Points` layouts and `rect`s in the unit box) and the [`Drawing`] out. An LED at
/// `(x, y)` mm becomes the point `((x - rx) / rw, (y - ry) / rh)` of a zone whose
/// rect is `[rx / W, ry / H, rw / W, rh / H]`, so the engine places it at
/// `(x / W, y / H)` in device space, exactly where the drawing has it.
#[derive(Clone, Debug)]
pub struct ModelBuilder {
    size_mm: [f32; 2],
    product: ProductRef,
    paths: Vec<DrawPath>,
    zones: Vec<ZoneSpec>,
    screen: Option<ScreenSpot>,
    exact: bool,
    picture: Option<String>,
    groups: Vec<ZoneGroup>,
    headers: Vec<HeaderItem>,
    old_mm: Option<[f32; 2]>,
    slots: Vec<SlotSpot>,
}

impl ModelBuilder {
    /// A drawing of catalogue product `id` (name and vendor come from the
    /// catalogue), `size_mm` wide and high.
    pub fn new(id: &str, size_mm: [f32; 2]) -> Self {
        let entry = super::catalog::find(id);
        Self {
            size_mm: [mm(size_mm[0].max(1.0)), mm(size_mm[1].max(1.0))],
            product: ProductRef {
                id: id.to_string(),
                name: entry.map_or_else(|| id.to_string(), |e| e.name.to_string()),
                vendor: entry.map(|e| e.vendor.to_string()),
                variant: None,
            },
            paths: Vec::new(),
            zones: Vec::new(),
            screen: None,
            exact: true,
            picture: None,
            groups: Vec::new(),
            headers: Vec::new(),
            old_mm: None,
            slots: Vec::new(),
        }
    }

    /// A generic drawing (`exact: false`) with its own name.
    pub fn generic(id: &str, name: &str, size_mm: [f32; 2]) -> Self {
        let mut b = Self::new(id, size_mm);
        b.product.name = name.to_string();
        b.product.vendor = None;
        b.exact = false;
        b
    }

    /// Shows `product` (as another drawing has it), exact or generic.
    pub fn product_ref(&mut self, product: ProductRef, exact: bool) -> &mut Self {
        self.product = product;
        self.exact = exact;
        self
    }

    /// See [`Drawing::picture`].
    pub fn picture(&mut self, address: Option<String>) -> &mut Self {
        self.picture = address;
        self
    }

    pub fn variant(&mut self, variant: impl Into<String>) -> &mut Self {
        self.product.variant = Some(variant.into());
        self
    }

    pub fn size_mm(&self) -> [f32; 2] {
        self.size_mm
    }

    /// Adds a path that belongs to no zone. Empty paths are skipped.
    pub fn path(&mut self, role: PathRole, lod: u8, d: String) -> &mut Self {
        if !d.is_empty() {
            self.paths.push(DrawPath {
                role,
                d,
                lod: lod.clamp(1, 3),
                zone: None,
            });
        }
        self
    }

    /// Adds a path tied to zone `zone` (a diffuser). Empty paths are skipped.
    pub fn zone_path(&mut self, zone: usize, role: PathRole, lod: u8, d: String) -> &mut Self {
        if !d.is_empty() {
            self.paths.push(DrawPath {
                role,
                d,
                lod: lod.clamp(1, 3),
                zone: u16::try_from(zone).ok(),
            });
        }
        self
    }

    /// Adds a zone; returns its index.
    pub fn zone(&mut self, zone: ZoneSpec) -> usize {
        self.zones.push(zone);
        self.zones.len() - 1
    }

    /// Number of zones added so far (the index the next one gets).
    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    pub fn screen(&mut self, spot: ScreenSpot) -> &mut Self {
        self.screen = Some(spot);
        self
    }

    /// A place where a device of `kind` goes (see [`SlotSpot`]).
    pub fn slot(&mut self, kind: &str, name: impl Into<String>, rect_mm: [f32; 4]) -> &mut Self {
        self.slots.push(SlotSpot {
            kind: kind.to_string(),
            name: name.into(),
            rect_mm: rect_mm.map(mm),
        });
        self
    }

    /// Marks zones `zones` (added already) as one piece, such as a row of fans.
    pub fn group(&mut self, name: impl Into<String>, zones: std::ops::Range<usize>) -> &mut Self {
        if let (Ok(zone), Ok(n)) = (u16::try_from(zones.start), u16::try_from(zones.len()))
            && n > 0
            && zones.end <= self.zones.len()
        {
            self.groups.push(ZoneGroup {
                name: name.into(),
                zone,
                zones: n,
            });
        }
        self
    }

    /// Something on a motherboard's header (see [`Drawing::headers`]).
    pub fn header(&mut self, item: HeaderItem) -> &mut Self {
        self.headers.push(item);
        self
    }

    /// See [`Drawing::old_mm`].
    pub fn old_mm(&mut self, size: Option<[f32; 2]>) -> &mut Self {
        self.old_mm = size;
        self
    }

    pub fn build(self) -> Model {
        let [w, h] = self.size_mm;
        let mut zones = Vec::with_capacity(self.zones.len());
        let mut dzones = Vec::with_capacity(self.zones.len());
        let mut leds = Vec::new();
        for (zi, spec) in self.zones.into_iter().enumerate() {
            // What hangs below the product isn't kept in its box.
            let hangs = below(spec.rect_mm, self.size_mm);
            let [w_max, h_max] = if hangs { [f32::MAX, f32::MAX] } else { [w, h] };
            let specs: Vec<LedSpec> = spec
                .leds
                .into_iter()
                .map(|l| LedSpec {
                    x: mm(l.x.clamp(0.0, w_max)),
                    y: mm(l.y.clamp(0.0, h_max)),
                    w: mm(l.w),
                    h: mm(l.h),
                    copies: l.copies.iter().map(|c| [mm(c[0]), mm(c[1])]).collect(),
                    ..l
                })
                .collect();
            // The zone's area, grown to hold every LED centre and kept in the box.
            let [mut rx, mut ry, mut rw, mut rh] = spec.rect_mm;
            for l in &specs {
                if l.x < rx {
                    rw += rx - l.x;
                    rx = l.x;
                }
                if l.y < ry {
                    rh += ry - l.y;
                    ry = l.y;
                }
                rw = rw.max(l.x - rx);
                rh = rh.max(l.y - ry);
            }
            let (rx, ry) = (mm(rx.clamp(0.0, w_max)), mm(ry.clamp(0.0, h_max)));
            let (rw, rh) = (mm(rw.clamp(0.0, w_max - rx)), mm(rh.clamp(0.0, h_max - ry)));
            let local = |v: f32, origin: f32, extent: f32| {
                if extent > 1e-4 {
                    ((v - origin) / extent).clamp(0.0, 1.0)
                } else {
                    0.5
                }
            };
            let points: Vec<[f32; 2]> = specs
                .iter()
                .map(|l| [local(l.x, rx, rw), local(l.y, ry, rh)])
                .collect();
            let mut info = ZoneInfo::new(spec.name.clone(), specs.len(), ZoneLayout::Points { points })
                .with_rect([rx / w, ry / h, rw / w, rh / h]);
            info.resizable = spec.resizable;
            info.product = spec.product.clone();
            if spec.names.len() == specs.len() {
                info.led_names = spec.names;
            }
            dzones.push(DrawingZone {
                name: spec.name,
                start: leds.len(),
                count: specs.len(),
                product: spec.product,
                rect_mm: [rx, ry, rw, rh],
                mount: spec.mount,
            });
            leds.extend(specs.into_iter().map(|l| LedSpot {
                x: l.x,
                y: l.y,
                w: l.w,
                h: l.h,
                shape: l.shape,
                zone: zi as u16,
                copies: l.copies,
            }));
            zones.push(info);
        }
        let screen = self.screen.map(|s| ScreenSpot {
            rect_mm: s.rect_mm.map(mm),
            ..s
        });
        let mut drawing = Drawing {
            size_mm: self.size_mm,
            full_mm: None,
            product: self.product,
            exact: self.exact,
            picture: self.picture,
            paths: self.paths,
            leds,
            zones: dzones,
            screen,
            groups: self.groups,
            headers: self.headers,
            old_mm: self.old_mm,
            slots: self.slots,
        };
        drawing.measure();
        Model { zones, drawing }
    }
}

/// A product's geometry with the settings that shape it: what a driver or a virtual
/// device asks for its zones and drawing, and where the physical-setup options
/// ([`crate::OPTION_GROUP_LAYOUT`]) and the structured setup live, so a driver and
/// its virtual twin offer the same choices.
pub trait ProductModel: Send {
    /// Zones and drawing for the current settings.
    fn model(&self) -> Model;

    /// The product's physical-setup options.
    fn options(&self) -> Vec<DeviceOption> {
        Vec::new()
    }

    /// Changes one of [`ProductModel::options`]; `Unsupported` for other keys.
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let _ = value;
        Err(crate::DeviceError::Unsupported(format!("no option {key}")))
    }

    /// Resizes a resizable zone.
    fn resize(&mut self, zone: usize, leds: usize) -> DeviceResult<()> {
        let _ = (zone, leds);
        Err(crate::DeviceError::Unsupported("zone is not resizable".into()))
    }

    /// The structured setup, if the product has one.
    fn setup(&self) -> Option<Setup> {
        None
    }

    /// Changes the structured setup.
    fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
        let _ = value;
        Err(crate::DeviceError::Unsupported("this device has no setup".into()))
    }

    /// Whether `key` is one of [`ProductModel::options`].
    fn has_option(&self, key: &str) -> bool {
        self.options().iter().any(|o| o.key == key)
    }

    /// The product's fan and pump channels for its current settings (see
    /// [`crate::fan`]), so a driver and its virtual twin offer the same ones.
    /// Default: none.
    fn fan_channels(&self) -> Vec<FanChannel> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::device_space_points;

    #[test]
    fn built_zones_put_leds_where_the_drawing_has_them() {
        let mut b = ModelBuilder::new("test.thing", [200.0, 100.0]);
        b.path(PathRole::Body, 1, "M 0 0 L 200 0 L 200 100 Z".into());
        b.path(PathRole::Detail, 2, String::new());
        let z = b.zone(ZoneSpec::new(
            "A",
            [10.0, 10.0, 80.0, 40.0],
            vec![LedSpec::dot(20.0, 20.0, 4.0), LedSpec::dot(85.0, 45.0, 4.0).with_copy(85.0, 95.0)],
        ));
        b.zone_path(z, PathRole::Diffuser, 1, "M 10 10 L 90 10".into());
        // An LED outside its rect grows the rect.
        b.zone(ZoneSpec::new("B", [150.0, 50.0, 10.0, 10.0], vec![LedSpec::rect(190.0, 90.0, 5.0, 2.0)]).product("x.y"));
        let m = b.build();
        assert_eq!(m.drawing.paths.len(), 2, "empty paths are skipped");
        assert_eq!(m.drawing.paths[1].zone, Some(0));
        assert_eq!(m.zones.len(), 2);
        assert_eq!(m.zones[1].product.as_deref(), Some("x.y"));
        assert_eq!(m.drawing.zones[1].rect_mm, [150.0, 50.0, 40.0, 40.0]);
        assert_eq!((m.drawing.zones[1].start, m.drawing.zones[1].count), (2, 1));
        assert_eq!(m.drawing.leds[1].copies, vec![[85.0, 95.0]]);
        let local = device_space_points(0, &m.zones);
        assert_eq!(local.len(), m.drawing.leds.len());
        for (p, l) in local.iter().zip(&m.drawing.leds) {
            assert!((p.x - l.x / 200.0).abs() < 1e-5 && (p.y - l.y / 100.0).abs() < 1e-5, "{p:?} {l:?}");
        }
    }

    #[test]
    fn drawings_serialise_as_the_api_documents() {
        let mut b = ModelBuilder::new("corsair.dominator_titanium", [133.35, 56.0]);
        b.variant("light bar");
        b.zone(ZoneSpec::new("Light bar", [0.0, 0.0, 133.35, 15.0], vec![LedSpec::dot(10.0, 7.5, 5.0)]));
        let v = serde_json::to_value(b.build().drawing).unwrap();
        assert_eq!(v["product"]["id"], "corsair.dominator_titanium");
        assert_eq!(v["product"]["vendor"], "Corsair");
        assert_eq!(v["product"]["variant"], "light bar");
        assert_eq!(v["exact"], true);
        assert_eq!(v["leds"][0]["shape"], "dot");
        assert_eq!(v["leds"][0]["copies"], serde_json::json!([]));
        assert_eq!(v["size_mm"], serde_json::json!([133.35, 56.0]), "no binary noise");
        assert_eq!(v["zones"][0]["product"], Value::Null);
        assert_eq!(v["screen"], Value::Null);
    }
}
