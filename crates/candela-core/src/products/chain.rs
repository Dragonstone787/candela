//! Devices drawn from their components ([`super::component`]) in the order their
//! LEDs run: the devices on an iCUE LINK hub's chains, a Commander CORE's ports, the
//! fans and strips on a Lighting Node's channels.
//!
//! Each device is a zone. Runs of identical neighbours (a radiator's fans) make a
//! row, and when there is more than one row each row is a zone group, which starts
//! placed on its own on the canvas. Rows are stacked top to bottom in LED order.

use super::component::{ComponentDef, ComponentKind, FORMAT, LedGroup, Shape};
use super::drawing::{Model, ModelBuilder, PathRole, ProductModel, ZoneSpec};
use super::svg::Path;
use std::sync::Arc;

/// One device, with its layout.
#[derive(Clone, Debug)]
pub struct ChainDevice {
    /// Shown in zone and row names: `"QX140 RGB"`.
    pub name: String,
    /// Where it is: its place on a LINK chain (from 1, across the hub's ports), a
    /// Commander's port (0 the pump, 1–6 the fan ports), or its place on a lighting
    /// channel (from 1).
    pub position: usize,
    /// What it hangs on: the LINK port its chain starts at, or the lighting channel
    /// (from 1). A device on another port starts a new row.
    pub port: Option<u8>,
    /// Its LEDs and drawing.
    pub def: Arc<ComponentDef>,
    /// The zone's whole name, instead of one made from the name and the position (a
    /// lighting channel that is one plain strip keeps its name "Channel 1").
    pub label: Option<String>,
    /// The name of the lighting channel it is on, for [`Naming::Channels`]
    /// (`"ARGB_HEADER_1"`); `None`: `"Channel <port>"`.
    pub channel: Option<String>,
}

impl ChainDevice {
    pub fn new(name: impl Into<String>, position: usize, port: Option<u8>, def: Arc<ComponentDef>) -> Self {
        Self {
            name: name.into(),
            position,
            port,
            def,
            label: None,
            channel: None,
        }
    }

    /// On the lighting channel named `name` (see [`ChainDevice::channel`]).
    pub fn on_channel(mut self, name: impl Into<String>) -> Self {
        self.channel = Some(name.into());
        self
    }

    /// The name of its lighting channel.
    fn channel_name(&self) -> String {
        self.channel.clone().unwrap_or_else(|| format!("Channel {}", self.port.unwrap_or(1)))
    }

    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// How zones and rows are named, by controller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Naming {
    /// An iCUE LINK chain: zones `"4 · H150i pump head"`, rows `"QX120 RGB · 1–3"`.
    #[default]
    Chain,
    /// A Commander CORE's ports: position 0 is the pump (`"Pump · ELITE pump head"`),
    /// 1–6 the fan ports (`"Fan 2 · QL120 RGB"`); rows `"QL120 RGB · fans 1–3"`.
    Ports,
    /// Lighting channels, `port` the channel and `position` the place on it: zones
    /// `"Channel 1 · 2 · QL120 RGB"`, rows `"Channel 1 · QL120 RGB · 1–3"`.
    Channels,
}

/// Devices in LED order and how they are drawn.
#[derive(Clone, Debug)]
pub struct Chain {
    /// The catalogue id of the controller, which the drawing shows as its product.
    pub product: &'static str,
    pub naming: Naming,
    pub devices: Vec<ChainDevice>,
    /// The drawing's variant: what is lit (`"3 lit devices"`).
    pub variant: String,
}

/// Space between two rows in the drawing.
pub const ROW_GAP: f32 = 24.0;
/// The drawing's size when nothing is lit.
pub const EMPTY_SIZE: f32 = 60.0;

impl Chain {
    /// The chain of `devices` of `product`, its variant counting them.
    pub fn new(product: &'static str, naming: Naming, devices: Vec<ChainDevice>) -> Self {
        let variant = match (naming, devices.len()) {
            (Naming::Chain, 0) => "no lit devices on its chains".to_string(),
            (Naming::Ports, 0) => "nothing lit on its ports".to_string(),
            (Naming::Channels, 0) => "nothing set up on its channels".to_string(),
            (Naming::Channels, 1) => "1 device".to_string(),
            (Naming::Channels, n) => format!("{n} devices"),
            (_, 1) => "1 lit device".to_string(),
            (_, n) => format!("{n} lit devices"),
        };
        Self {
            product,
            naming,
            devices,
            variant,
        }
    }

    /// The rows: runs of consecutive devices with the same layout on the same port,
    /// at neighbouring positions. Labelled devices stand alone.
    pub fn rows(&self) -> Vec<std::ops::Range<usize>> {
        let mut rows: Vec<std::ops::Range<usize>> = Vec::new();
        for (i, d) in self.devices.iter().enumerate() {
            let joins = d.label.is_none()
                && rows.last().is_some_and(|r| {
                    let prev = &self.devices[r.end - 1];
                    r.end == i
                        && prev.label.is_none()
                        && prev.def.id == d.def.id
                        && prev.port == d.port
                        && prev.position + 1 == d.position
                        // A Commander's pump is never in a row with its fans.
                        && !(self.naming == Naming::Ports && prev.position == 0)
                });
            match rows.last_mut() {
                Some(r) if joins => r.end = i + 1,
                _ => rows.push(i..i + 1),
            }
        }
        rows
    }

    /// Zone name of device `i`: where it is and what it is.
    pub fn zone_name(&self, i: usize) -> String {
        let d = &self.devices[i];
        if let Some(label) = &d.label {
            return label.clone();
        }
        match self.naming {
            Naming::Chain => format!("{} · {}", d.position, d.name),
            Naming::Ports if d.position == 0 => format!("Pump · {}", d.name),
            Naming::Ports => format!("Fan {} · {}", d.position, d.name),
            Naming::Channels => format!("{} · {} · {}", d.channel_name(), d.position, d.name),
        }
    }

    /// Name of the row `row`, unique because it holds the positions; saved canvas
    /// placements follow it.
    pub fn row_name(&self, row: &std::ops::Range<usize>) -> String {
        let (first, last) = (&self.devices[row.start], &self.devices[row.end - 1]);
        if row.len() == 1
            && let Some(label) = &first.label
        {
            return label.clone();
        }
        let (a, b) = (first.position, last.position);
        match self.naming {
            Naming::Chain if row.len() == 1 => format!("{} · {a}", first.name),
            Naming::Chain => format!("{} · {a}–{b}", first.name),
            Naming::Ports if a == 0 => first.name.clone(),
            Naming::Ports if row.len() == 1 => format!("{} · fan {a}", first.name),
            Naming::Ports => format!("{} · fans {a}–{b}", first.name),
            Naming::Channels => {
                let ch = first.channel_name();
                if row.len() == 1 {
                    format!("{ch} · {} · {a}", first.name)
                } else {
                    format!("{ch} · {} · {a}–{b}", first.name)
                }
            }
        }
    }
}

/// Where a chain's devices go: see [`Chain::layout`].
#[derive(Clone, Debug)]
pub struct ChainLayout {
    /// The rows ([`Chain::rows`]).
    pub rows: Vec<std::ops::Range<usize>>,
    /// Whether each row is drawn (it has LEDs).
    pub drawn: Vec<bool>,
    /// The top-left corner of each device, in millimetres; for a device of a row
    /// that isn't drawn, `[0, y]` where the next row starts.
    pub at: Vec<[f32; 2]>,
    /// The size of what is drawn (at least [`EMPTY_SIZE`] each way).
    pub size: [f32; 2],
    /// Whether nothing is drawn.
    pub empty: bool,
}

impl Chain {
    /// The rows stacked top to bottom in LED order, each device of a row beside
    /// the one before it, centred in the row's height. Rows without LEDs (an empty
    /// channel) take no room.
    pub fn layout(&self) -> ChainLayout {
        let rows = self.rows();
        let lit = |r: &std::ops::Range<usize>| self.devices[r.clone()].iter().any(|d| d.def.led_count() > 0);
        let drawn: Vec<bool> = rows.iter().map(lit).collect();
        let width = |r: &std::ops::Range<usize>| -> f32 { self.devices[r.clone()].iter().map(|d| d.def.size_mm[0]).sum() };
        let height = |r: &std::ops::Range<usize>| -> f32 {
            self.devices[r.clone()].iter().map(|d| d.def.size_mm[1]).fold(0.0, f32::max)
        };
        let shown: Vec<&std::ops::Range<usize>> = rows.iter().zip(&drawn).filter(|(_, d)| **d).map(|(r, _)| r).collect();
        let w = shown.iter().map(|r| width(r)).fold(0.0, f32::max).max(EMPTY_SIZE);
        let h = if shown.is_empty() {
            EMPTY_SIZE
        } else {
            shown.iter().map(|r| height(r)).sum::<f32>() + ROW_GAP * (shown.len() - 1) as f32
        };
        let mut at = vec![[0.0, 0.0]; self.devices.len()];
        let mut y: f32 = 0.0;
        for (row, lit) in rows.iter().zip(&drawn) {
            if !lit {
                for i in row.clone() {
                    at[i] = [0.0, y.min(h)];
                }
                continue;
            }
            let row_h = height(row);
            let mut x = 0.0;
            for i in row.clone() {
                let def = &self.devices[i].def;
                at[i] = [x, y + (row_h - def.size_mm[1]) / 2.0];
                x += def.size_mm[0];
            }
            y += row_h + ROW_GAP;
        }
        ChainLayout {
            empty: shown.is_empty(),
            rows,
            drawn,
            at,
            size: [w, h],
        }
    }

    /// Adds device `i` as a zone of `b`, its box's top-left corner at `at`
    /// with its drawing when it has LEDs; returns the zone.
    pub fn add_device(&self, b: &mut ModelBuilder, i: usize, at: [f32; 2], drawn: bool) -> usize {
        let def = &self.devices[i].def;
        if !drawn {
            return b.zone(ZoneSpec::new(self.zone_name(i), [0.0, at[1], 0.0, 0.0], Vec::new()).product(&def.id));
        }
        let z = b.zone(def.zone(self.zone_name(i), at[0], at[1], false));
        def.draw(b, at[0], at[1], z, false);
        z
    }
}

impl ProductModel for Chain {
    fn model(&self) -> Model {
        let layout = self.layout();
        let [w, h] = layout.size;
        let mut b = ModelBuilder::new(self.product, [w, h]);
        b.variant(self.variant.clone());
        if layout.empty {
            b.path(PathRole::Outline, 1, Path::new().round_rect(0.0, 0.0, w, h, 6.0).build());
        }
        let several = layout.drawn.iter().filter(|d| **d).count() > 1;
        for (row, drawn) in layout.rows.iter().zip(&layout.drawn) {
            let first = b.zone_count();
            for i in row.clone() {
                self.add_device(&mut b, i, layout.at[i], *drawn);
            }
            if *drawn && several {
                b.group(self.row_name(row), first..first + row.len());
            }
        }
        b.build()
    }
}

/// Distance between the LEDs of a plain strip in a drawing: 60 LEDs per metre, the
/// common ARGB strip (and Corsair's LS100).
pub const PLAIN_PITCH_MM: f32 = 1000.0 / 60.0;
/// The longest plain strip drawn in one line; longer ones fold into rows.
const PLAIN_ROW_LEDS: u16 = 60;

/// A layout for `leds` LEDs nobody described: a plain strip at [`PLAIN_PITCH_MM`],
/// folded every 60 LEDs; with no LEDs, an empty one (a channel set to nothing). Not
/// a registered component: it only draws a channel set to a number of LEDs.
pub fn plain_strip(id: &str, name: &str, leds: u16) -> Arc<ComponentDef> {
    Arc::new(folded_strip(id, name, leds, leds.div_ceil(PLAIN_ROW_LEDS), PLAIN_ROW_LEDS, PLAIN_PITCH_MM))
}

/// A strip of `leds` LEDs, `length` mm long, folded into rows of at most a metre.
pub fn strip_of(id: &str, name: &str, leds: u16, length: f32) -> ComponentDef {
    let pitch = length / f32::from(leds.max(1));
    let rows = ((length / (f32::from(PLAIN_ROW_LEDS) * PLAIN_PITCH_MM)).ceil() as u16).clamp(1, leds.max(1));
    let per_row = leds.div_ceil(rows).max(1);
    // Few LEDs on a long strip: still no row of more than a metre.
    let pitch = pitch.min(f32::from(PLAIN_ROW_LEDS) * PLAIN_PITCH_MM / f32::from(per_row));
    folded_strip(id, name, leds, leds.div_ceil(per_row), per_row, pitch)
}

fn folded_strip(id: &str, name: &str, leds: u16, rows: u16, per_row: u16, pitch: f32) -> ComponentDef {
    let row_gap = 14.0;
    let w = (f32::from(leds.min(per_row)) * pitch).max(EMPTY_SIZE);
    let h = f32::from(rows.max(1)) * row_gap;
    let groups = (0..rows)
        .map(|r| {
            let count = (leds - r * per_row).min(per_row);
            let y = (f32::from(r) + 0.5) * row_gap;
            let x0 = pitch / 2.0;
            let x1 = x0 + f32::from(count.saturating_sub(1)) * pitch;
            LedGroup {
                name: if rows == 1 { "LED".to_string() } else { format!("Row {} LED", r + 1) },
                shape: Shape::Line {
                    count,
                    from: [round(x0), round(y)],
                    to: [round(x1), round(y)],
                },
                reverse: false,
                // Drawn 1.6 times as wide: LEDs close together stay apart.
                led_mm: (pitch * 0.5).clamp(1.0, 5.0),
            }
        })
        .collect();
    ComponentDef {
        format: FORMAT.to_string(),
        id: id.to_string(),
        name: name.to_string(),
        vendor: String::new(),
        kind: ComponentKind::Strip,
        size_mm: [round(w), round(h)],
        groups,
        fits: Vec::new(),
        description: String::new(),
        author: String::new(),
        version: 1,
        mount: None,
        copies: Vec::new(),
        upright: false,
    }
}

fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::testing::assert_consistent;

    fn def(id: &str, size: [f32; 2], leds: u16) -> Arc<ComponentDef> {
        let json = serde_json::json!({
            "id": id, "name": id, "vendor": "Corsair", "size_mm": size,
            "groups": [{ "name": "Ring", "shape": "ring", "count": leds,
                         "center": [size[0] / 2.0, size[1] / 2.0], "radius": size[0].min(size[1]) * 0.4 }]
        });
        Arc::new(ComponentDef::parse(&json.to_string()).unwrap())
    }

    fn chain(naming: Naming, list: &[(&Arc<ComponentDef>, usize, Option<u8>)]) -> Chain {
        let devices = list
            .iter()
            .map(|(d, position, port)| ChainDevice::new(d.name.to_uppercase(), *position, *port, Arc::clone(d)))
            .collect();
        Chain::new("test.product", naming, devices)
    }

    #[test]
    fn identical_neighbours_make_a_row() {
        let (pump, qx) = (def("test.pump", [70.0, 70.0], 20), def("test.qx", [140.0, 140.0], 34));
        let c = chain(Naming::Chain, &[(&pump, 1, Some(1)), (&qx, 2, Some(1)), (&qx, 3, Some(1)), (&qx, 4, Some(1)), (&qx, 5, Some(2))]);
        assert_eq!(c.rows(), [0..1, 1..4, 4..5], "a new port starts a new row");
        assert_eq!(c.row_name(&(1..4)), "TEST.QX · 2–4");
        assert_eq!(c.row_name(&(0..1)), "TEST.PUMP · 1");
        assert_eq!(c.zone_name(1), "2 · TEST.QX");
        let m = c.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 5);
        assert_eq!(m.zones.iter().map(|z| z.led_count).sum::<usize>(), 20 + 4 * 34);
        let groups: Vec<(&str, u16, u16)> = m.drawing.groups.iter().map(|g| (g.name.as_str(), g.zone, g.zones)).collect();
        assert_eq!(groups, [("TEST.PUMP · 1", 0, 1), ("TEST.QX · 2–4", 1, 3), ("TEST.QX · 5", 4, 1)]);
        // Three fans side by side make the widest row; rows stack with gaps.
        assert_eq!(m.drawing.size_mm, [420.0, 70.0 + 140.0 + 140.0 + 2.0 * ROW_GAP]);
        assert!(m.zones.iter().all(|z| z.product.is_some()));
        assert_eq!(m.drawing.product.id, "test.product");
    }

    #[test]
    fn a_gap_in_the_chain_splits_a_row_and_one_row_is_not_a_group() {
        let qx = def("test.qx", [120.0, 120.0], 34);
        let c = chain(Naming::Chain, &[(&qx, 1, None), (&qx, 3, None)]);
        assert_eq!(c.rows(), [0..1, 1..2], "position 2 isn't lit, so 1 and 3 aren't neighbours");
        let one = chain(Naming::Chain, &[(&qx, 1, None), (&qx, 2, None)]);
        let m = one.model();
        assert!(m.drawing.groups.is_empty(), "a single row needs no splitting");
        let empty = Chain::new("test.product", Naming::Chain, Vec::new()).model();
        assert!(empty.zones.is_empty());
        assert!(empty.drawing.paths.iter().any(|p| p.role == PathRole::Outline));
    }

    #[test]
    fn a_commanders_ports_and_a_nodes_channels_are_named_by_place() {
        let (pump, ql) = (def("test.pump", [60.0, 60.0], 29), def("test.ql", [120.0, 120.0], 34));
        let ports = chain(Naming::Ports, &[(&pump, 0, None), (&ql, 1, None), (&ql, 2, None), (&ql, 4, None)]);
        assert_eq!(ports.rows(), [0..1, 1..3, 3..4]);
        assert_eq!(ports.zone_name(0), "Pump · TEST.PUMP");
        assert_eq!(ports.zone_name(2), "Fan 2 · TEST.QL");
        assert_eq!(ports.row_name(&(0..1)), "TEST.PUMP");
        assert_eq!(ports.row_name(&(1..3)), "TEST.QL · fans 1–2");
        assert_eq!(ports.row_name(&(3..4)), "TEST.QL · fan 4");
        assert_eq!(ports.variant, "4 lit devices");
        assert_consistent(&ports.model());

        let strip = plain_strip("test.plain", "LED strip", 20);
        let mut devices = vec![
            ChainDevice::new("QL", 1, Some(1), Arc::clone(&ql)),
            ChainDevice::new("QL", 2, Some(1), Arc::clone(&ql)),
            ChainDevice::new("QL", 1, Some(2), Arc::clone(&ql)),
        ];
        devices.push(ChainDevice::new("LED strip", 2, Some(2), strip).labelled("Channel 2 strip"));
        let channels = Chain::new("test.product", Naming::Channels, devices);
        assert_eq!(channels.rows(), [0..2, 2..3, 3..4], "a new channel starts a new row; a labelled device stands alone");
        assert_eq!(channels.zone_name(1), "Channel 1 · 2 · QL");
        assert_eq!(channels.zone_name(3), "Channel 2 strip");
        assert_eq!(channels.row_name(&(0..2)), "Channel 1 · QL · 1–2");
        assert_eq!(channels.row_name(&(2..3)), "Channel 2 · QL · 1");
        assert_eq!(channels.row_name(&(3..4)), "Channel 2 strip");
        assert_eq!(channels.variant, "4 devices");
        assert_consistent(&channels.model());
    }

    #[test]
    fn plain_strips_fold_every_sixty_leds_and_an_empty_channel_takes_no_room() {
        let s = plain_strip("x.plain", "Strip", 130);
        s.validate().unwrap();
        assert_eq!(s.led_count(), 130);
        assert_eq!(s.groups.len(), 3);
        assert_eq!(s.groups[2].shape.count(), 10);
        let one = plain_strip("x.plain", "Strip", 1);
        one.validate().unwrap();
        assert_eq!(one.led_count(), 1);
        let none = plain_strip("x.plain", "Strip", 0);
        assert_eq!(none.led_count(), 0);

        let ql = def("test.ql", [120.0, 120.0], 34);
        let devices = vec![
            ChainDevice::new("Nothing", 1, Some(1), none).labelled("Channel 1"),
            ChainDevice::new("QL", 1, Some(2), Arc::clone(&ql)),
        ];
        let c = Chain::new("test.product", Naming::Channels, devices);
        let m = c.model();
        assert_consistent(&m);
        assert_eq!(m.zones.iter().map(|z| (z.name.as_str(), z.led_count)).collect::<Vec<_>>(), [("Channel 1", 0), ("Channel 2 · 1 · QL", 34)]);
        assert_eq!(m.drawing.size_mm, [120.0, 120.0], "the empty channel takes no room");
        assert!(m.drawing.groups.is_empty(), "one drawn row: no groups");
    }
}
