//! An AIO's pump head on a motherboard's CPU socket, and a graphics card in a
//! PCIe x16 slot.
//!
//! Board drawings name their CPU sockets (slots of kind [`CPU`]); a cooler's
//! drawing marks the zone that sits on one (its pump head, or a CPU block) with
//! [`DrawingZone::mount`](crate::products::DrawingZone::mount). On the layout
//! that zone becomes a part of its own, centred on the socket at the board's
//! scale (its real size: never stretched) and turned like the board, while the
//! radiator and its fans stay where they are. The part is linked with the board
//! (see [`Part::link`]), so moving the board takes the pump head along.
//!
//! Board drawings name their PCIe x16 slots too (slots of kind [`GPU`]). A
//! graphics card goes into one whole: the card's drawing (its edge, seen through
//! the side panel) lies along the slot at the board's scale, its bracket end at
//! the board's rear edge, and the card is linked with the board like RAM sticks
//! are (the device's own link), so it moves with the board; the slot it is in is
//! kept with the device, so it follows the board when the board changes shape.

use super::{CANVAS_H, CANVAS_W, Part, Placement, keep_on_canvas, zones_placement};
use crate::device::ZoneInfo;
use crate::products::Drawing;

/// The slot kind of a CPU socket, and the mount of a zone that sits on one.
pub const CPU: &str = "cpu";
/// The slot kind of a PCIe x16 slot, where a graphics card goes.
pub const GPU: &str = crate::products::asus::board::PCIE_X16;
/// How far above a PCIe slot's top a card's drawing starts, millimetres: the card's
/// edge sits just above the slot, its cooler hanging below.
const CARD_ABOVE_SLOT: f32 = 4.0;
/// How far from its place in a slot a card still counts as in it, millimetres at
/// the board's scale.
const CARD_REACH: f32 = 30.0;

/// A motherboard on the layout.
#[derive(Clone, Copy, Debug)]
pub struct Board<'a> {
    pub placement: Placement,
    pub drawing: &'a Drawing,
}

/// One CPU socket on the layout.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    /// Index of its board in the list given to [`sockets`].
    pub board: usize,
    /// Its name on the board (`"AM5"`, `"CPU1"`).
    pub name: String,
    /// Its centre on the canvas.
    pub centre: [f32; 2],
    /// The board's scale, canvas units per millimetre.
    pub scale: f32,
    /// The board's rotation, degrees.
    pub rotation: f32,
    /// How far from the centre something still counts as on the socket: half the
    /// socket's shorter side, in canvas units.
    pub reach: f32,
}

impl Board<'_> {
    /// Canvas units per millimetre of the drawing, across and down; `None` for an
    /// empty board or drawing.
    fn scale(&self) -> Option<(f32, f32)> {
        let [mw, mh] = self.drawing.size_mm;
        let p = &self.placement;
        (mw > 0.0 && mh > 0.0 && p.w > 0.0 && p.h > 0.0).then(|| (p.w / mw, p.h / mh))
    }

    /// Where point `[x, y]` of the drawing (millimetres) is on the canvas: the
    /// board mirrored and turned as it lies.
    pub fn to_canvas(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let p = &self.placement;
        let (kx, ky) = self.scale().unwrap_or((0.0, 0.0));
        let (sin, cos) = p.rotation.to_radians().sin_cos();
        let lx = x * kx - p.w / 2.0;
        let lx = if p.mirror { -lx } else { lx };
        let ly = y * ky - p.h / 2.0;
        [p.x + p.w / 2.0 + lx * cos - ly * sin, p.y + p.h / 2.0 + lx * sin + ly * cos]
    }
}

/// Every slot of kind `kind` of `boards`, board by board in the drawings' order,
/// as [`Socket`]s: each one's centre, the board's scale and rotation, and how far
/// from the centre something still counts as in it.
pub fn slots_of(boards: &[Board], kind: &str) -> Vec<Socket> {
    let mut out = Vec::new();
    for (bi, b) in boards.iter().enumerate() {
        let Some((kx, ky)) = b.scale() else {
            continue;
        };
        let scale = (kx + ky) / 2.0;
        for slot in b.drawing.slots.iter().filter(|s| s.kind == kind) {
            let [sx, sy, sw, sh] = slot.rect_mm;
            let (centre, reach) = if kind == GPU {
                (b.to_canvas(card_centre_mm(slot.rect_mm, [0.0, 0.0])), CARD_REACH * scale)
            } else {
                (b.to_canvas([sx + sw / 2.0, sy + sh / 2.0]), sw.min(sh) * scale / 2.0)
            };
            out.push(Socket {
                board: bi,
                name: slot.name.clone(),
                centre,
                scale,
                rotation: b.placement.rotation,
                reach,
            });
        }
    }
    out
}

/// Every CPU socket of `boards`, board by board in the drawings' order.
pub fn sockets(boards: &[Board]) -> Vec<Socket> {
    slots_of(boards, CPU)
}

/// Every PCIe x16 slot of `boards`, board by board in the drawings' order. A
/// slot's centre is where the top left corner of a card in it is (the bracket
/// end of its edge): cards differ in size, the corner doesn't.
pub fn pcie_slots(boards: &[Board]) -> Vec<Socket> {
    slots_of(boards, GPU)
}

/// The centre of a card drawn `size_mm` big in the PCIe slot at `slot_mm`, in the
/// board drawing's millimetres: its left (bracket) end at the board's rear edge,
/// its top just above the slot. With size 0, the card's top left corner.
fn card_centre_mm(slot_mm: [f32; 4], size_mm: [f32; 2]) -> [f32; 2] {
    [size_mm[0] / 2.0, slot_mm[1] - CARD_ABOVE_SLOT + size_mm[1] / 2.0]
}

/// Where a graphics card drawn `size_mm` big goes in PCIe slot `slot` (named in
/// `board`'s drawing): along the slot at the board's scale, its bracket end at the
/// board's rear edge, turned (and mirrored) like the board, kept on the canvas.
/// `None` when the board has no such slot.
pub fn in_slot(board: &Board, slot: &str, size_mm: [f32; 2]) -> Option<Placement> {
    let spot = board.drawing.slots.iter().find(|s| s.kind == GPU && s.name == slot)?;
    let (kx, ky) = board.scale()?;
    let scale = (kx + ky) / 2.0;
    let w = (size_mm[0] * scale).clamp(super::MIN_SIZE, CANVAS_W);
    let h = (size_mm[1] * scale).clamp(super::MIN_SIZE, CANVAS_H);
    let [cx, cy] = board.to_canvas(card_centre_mm(spot.rect_mm, [w / scale, h / scale]));
    let rotation = board.placement.rotation.rem_euclid(360.0);
    let (x, y) = keep_on_canvas(cx - w / 2.0, cy - h / 2.0, w, h, rotation);
    Some(Placement {
        x,
        y,
        w,
        h,
        rotation,
        mirror: board.placement.mirror,
    })
}

/// The PCIe slot a card placed at `p` is in or near: its top left corner (as the
/// board lies) within reach of a slot's. `taken[i]` slots are skipped.
pub fn card_slot_at(slots: &[Socket], taken: &[bool], p: &Placement) -> Option<usize> {
    let (sin, cos) = p.rotation.to_radians().sin_cos();
    let (hw, hh) = (p.w / 2.0, p.h / 2.0);
    // The corner that is the card's top left as drawn (mirrored: its top right).
    let lx = if p.mirror { hw } else { -hw };
    let c = centre(p);
    let corner = [c[0] + lx * cos + hh * sin, c[1] + lx * sin - hh * cos];
    slots
        .iter()
        .enumerate()
        .filter(|(i, s)| !taken.get(*i).copied().unwrap_or(false) && distance(s.centre, corner) <= s.reach)
        .min_by(|(_, a), (_, b)| distance(a.centre, corner).total_cmp(&distance(b.centre, corner)))
        .map(|(i, _)| i)
}

/// The zones of a drawing that sit on a CPU socket (pump heads, CPU blocks).
pub fn mounted_zones(drawing: &Drawing) -> Vec<usize> {
    drawing
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| z.mount.as_deref() == Some(CPU))
        .map(|(i, _)| i)
        .collect()
}

/// Where a zone drawn `size_mm` big goes on `socket`: centred on it at the
/// board's scale, turned like the board, kept on the canvas.
pub fn on_socket(socket: &Socket, size_mm: [f32; 2]) -> Placement {
    let w = (size_mm[0] * socket.scale).clamp(super::MIN_SIZE, CANVAS_W);
    let h = (size_mm[1] * socket.scale).clamp(super::MIN_SIZE, CANVAS_H);
    let rotation = socket.rotation.rem_euclid(360.0);
    let [cx, cy] = socket.centre;
    let (x, y) = keep_on_canvas(cx - w / 2.0, cy - h / 2.0, w, h, rotation);
    Placement {
        x,
        y,
        w,
        h,
        rotation,
        mirror: false,
    }
}

fn centre(p: &Placement) -> [f32; 2] {
    [p.x + p.w / 2.0, p.y + p.h / 2.0]
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The socket a rectangle sits on (its centre within the socket's reach).
pub fn socket_at(sockets: &[Socket], p: &Placement) -> Option<usize> {
    let c = centre(p);
    sockets.iter().position(|s| distance(s.centre, c) <= s.reach)
}

/// The free socket (`taken[i]` false) nearest to `at`.
pub fn nearest_free(sockets: &[Socket], taken: &[bool], at: [f32; 2]) -> Option<usize> {
    sockets
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken.get(*i).copied().unwrap_or(false))
        .min_by(|(_, a), (_, b)| distance(a.centre, at).total_cmp(&distance(b.centre, at)))
        .map(|(i, _)| i)
}

/// A device with a zone that sits on a CPU socket (an AIO, a hub with a pump on
/// it), as the layout has it.
#[derive(Clone, Copy, Debug)]
pub struct Cooler<'a> {
    pub placement: Placement,
    pub zones: &'a [ZoneInfo],
    pub drawing: &'a Drawing,
    /// Its parts, resolved (see [`Part::resolved`]).
    pub parts: &'a [Part],
}

impl Cooler<'_> {
    /// Its zones that sit on a socket and that the device has now.
    pub fn pumps(&self) -> Vec<usize> {
        mounted_zones(self.drawing)
            .into_iter()
            .filter(|z| *z < self.zones.len() && self.drawing.zones[*z].rect_mm[2] > 0.0)
            .collect()
    }

    /// The part holding zone `zone` (or some of its LEDs), if it is placed on its
    /// own.
    pub fn part_of(&self, zone: usize) -> Option<usize> {
        self.parts
            .iter()
            .position(|p| p.covers(self.zones).is_some_and(|c| c.iter().any(|(z, _)| *z == zone)))
    }

    /// Where zone `zone` is on the canvas now: its part, or its place in the
    /// device.
    pub fn zone_at(&self, zone: usize) -> Placement {
        match self.part_of(zone) {
            Some(k) => self.parts[k].placement,
            None => zones_placement(self.zones, zone..zone + 1, &self.placement),
        }
    }

    /// The size of zone `zone` in the drawing, millimetres.
    pub fn zone_mm(&self, zone: usize) -> [f32; 2] {
        let r = self.drawing.zones[zone].rect_mm;
        [r[2], r[3]]
    }
}

/// The sockets that something sits on already: a pump head (a part of a zone that
/// mounts on a CPU) of any of `coolers` centred on it.
pub fn taken(sockets: &[Socket], coolers: &[Cooler]) -> Vec<bool> {
    let mut taken = vec![false; sockets.len()];
    for c in coolers {
        for z in c.pumps() {
            if let Some(k) = c.part_of(z)
                && let Some(s) = socket_at(sockets, &c.parts[k].placement)
            {
                taken[s] = true;
            }
        }
    }
    taken
}

/// What to do about one cooler's pump head (see [`plan`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Nothing: no pump head, or no free socket.
    Nothing,
    /// A pump head is placed on its own already (by hand, or earlier): left alone.
    Placed,
    /// Put these zones on these sockets: `(zone, socket, placement)`.
    Seat(Vec<(usize, usize, Placement)>),
}

/// Where the pump heads of `coolers` go: each one not placed on its own yet
/// (`Plan::Placed` otherwise) goes on the free socket nearest to where it is, a
/// second cooler taking the next socket; `skip[i]` leaves cooler `i` out.
pub fn plan(sockets: &[Socket], coolers: &[Cooler], skip: &[bool]) -> Vec<Plan> {
    let mut taken = taken(sockets, coolers);
    coolers
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let pumps = c.pumps();
            if skip.get(ci).copied().unwrap_or(false) || pumps.is_empty() {
                return Plan::Nothing;
            }
            if pumps.iter().any(|z| c.part_of(*z).is_some()) {
                return Plan::Placed;
            }
            let mut seats = Vec::new();
            for z in pumps {
                let Some(s) = nearest_free(sockets, &taken, centre(&c.zone_at(z))) else {
                    break;
                };
                taken[s] = true;
                seats.push((z, s, on_socket(&sockets[s], c.zone_mm(z))));
            }
            if seats.is_empty() { Plan::Nothing } else { Plan::Seat(seats) }
        })
        .collect()
}

/// The part that holds zone `zone` on a socket, linked with `link`.
pub fn pump_part(zone: usize, placement: Placement, link: &str) -> Part {
    Part {
        link: Some(link.to_string()),
        ..Part::of_zones(zone..zone + 1, "", placement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::ProductModel;
    use crate::products::asus::board::{AuraBoard, find};
    use crate::products::lianli::galahad_ii::GalahadIi;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        distance(a, b) < 1e-3
    }

    fn at(x: f32, y: f32, w: f32, h: f32) -> Placement {
        Placement {
            x,
            y,
            w,
            h,
            rotation: 0.0,
            mirror: false,
        }
    }

    /// A board drawing with two sockets (a dual-socket workstation board).
    fn dual() -> Drawing {
        let mut d = AuraBoard::new(None, 0, 0, 0).model().drawing;
        d.slots = vec![
            crate::products::SlotSpot { kind: CPU.into(), name: "CPU1".into(), rect_mm: [40.0, 50.0, 60.0, 60.0] },
            crate::products::SlotSpot { kind: CPU.into(), name: "CPU2".into(), rect_mm: [200.0, 50.0, 60.0, 60.0] },
        ];
        d
    }

    #[test]
    fn a_socket_is_found_where_the_board_has_it_however_the_board_lies() {
        let board = AuraBoard::new(find("ROG CROSSHAIR X870E EXTREME"), 0, 0, 4).model().drawing;
        let [mw, mh] = board.size_mm;
        let [sx, sy, sw, sh] = board.slots[0].rect_mm;
        // At 16 mm per unit (true size), from (10, 20).
        let p = at(10.0, 20.0, mw / 16.0, mh / 16.0);
        let s = sockets(&[Board { placement: p, drawing: &board }]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "AM5");
        assert!(close(s[0].centre, [10.0 + (sx + sw / 2.0) / 16.0, 20.0 + (sy + sh / 2.0) / 16.0]));
        assert!((s[0].scale - 1.0 / 16.0).abs() < 1e-6);
        // Turned half round, the socket is as far from the centre the other way.
        let turned = Placement { rotation: 180.0, ..p };
        let t = sockets(&[Board { placement: turned, drawing: &board }]);
        let c = centre(&p);
        assert!(close([2.0 * c[0] - s[0].centre[0], 2.0 * c[1] - s[0].centre[1]], t[0].centre));
        assert_eq!(t[0].rotation, 180.0);
    }

    /// The Galahad II LCD's pump head goes on the socket at its real size, centred,
    /// while the fans stay in the AIO; it is linked with the board.
    #[test]
    fn the_pump_head_goes_on_the_socket_at_its_real_size() {
        let board = AuraBoard::new(find("ROG CROSSHAIR X870E HERO"), 0, 0, 4).model().drawing;
        let aio = GalahadIi::default().model();
        let bp = at(30.0, 20.0, board.size_mm[0] / 16.0, board.size_mm[1] / 16.0);
        let ap = at(30.0, 3.0, aio.drawing.size_mm[0] / 16.0, aio.drawing.size_mm[1] / 16.0);
        let s = sockets(&[Board { placement: bp, drawing: &board }]);
        let cooler = Cooler { placement: ap, zones: &aio.zones, drawing: &aio.drawing, parts: &[] };
        assert_eq!(cooler.pumps(), [0], "the pump head is zone 0; the fans don't mount");
        let plans = plan(&s, &[cooler], &[]);
        let Plan::Seat(seats) = &plans[0] else { panic!("{plans:?}") };
        let (zone, socket, p) = seats[0];
        assert_eq!((zone, socket), (0, 0));
        assert!(close(centre(&p), s[0].centre));
        let real = [galahad_ii_pump()[0] / 16.0, galahad_ii_pump()[1] / 16.0];
        assert!((p.w - real[0]).abs() < 1e-3 && (p.h - real[1]).abs() < 1e-3, "{p:?}");
        let part = pump_part(zone, p, "link-1");
        assert_eq!((part.zone, part.zones, part.link.as_deref()), (0, None, Some("link-1")));
        assert_eq!(part.leds(&aio.zones), Some(0..12), "the whole pump zone");
    }

    /// A graphics card goes into a PCIe slot along it at the board's scale, its
    /// bracket end at the board's rear edge, and follows the board as it lies.
    #[test]
    fn a_card_lies_along_its_pcie_slot_however_the_board_lies() {
        let board = AuraBoard::new(find("ROG CROSSHAIR X870E HERO"), 0, 0, 3).model().drawing;
        let [mw, mh] = board.size_mm;
        let card = [357.6, 76.0];
        let p = at(20.0, 10.0, mw / 16.0, mh / 16.0);
        let b = Board { placement: p, drawing: &board };
        let slots = pcie_slots(&[b]);
        assert_eq!(slots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["PCIEX16_1", "PCIEX16_2"]);
        let first = board.slots.iter().find(|s| s.name == "PCIEX16_1").unwrap().rect_mm;
        let c = in_slot(&b, "PCIEX16_1", card).unwrap();
        // True size (16 mm per unit), from the board's left edge, just above the slot.
        assert!((c.w - card[0] / 16.0).abs() < 1e-4 && (c.h - card[1] / 16.0).abs() < 1e-4, "{c:?}");
        assert!((c.x - 20.0).abs() < 1e-4, "{c:?}");
        assert!((c.y - (10.0 + (first[1] - 4.0) / 16.0)).abs() < 1e-4, "{c:?}");
        assert_eq!((c.rotation, c.mirror), (0.0, false));
        // Its corner is the slot's centre, so it is found in the slot.
        assert_eq!(card_slot_at(&slots, &[], &c), Some(0));
        assert_eq!(card_slot_at(&slots, &[true, false], &c), None, "taken");
        let away = Placement { x: c.x + 6.0, ..c };
        assert_eq!(card_slot_at(&slots, &[], &away), None);
        let near = Placement { x: c.x + 1.0, y: c.y + 1.0, ..c };
        assert_eq!(card_slot_at(&slots, &[], &near), Some(0), "within 30 mm");
        let lower = in_slot(&b, "PCIEX16_2", card).unwrap();
        assert!(lower.y > c.y + 3.0);
        assert_eq!(card_slot_at(&slots, &[], &lower), Some(1));
        assert!(in_slot(&b, "PCIEX16_9", card).is_none());
        // The board moved and turned a quarter round: the card turns with it, its
        // corner still on the slot's.
        let turned = Board { placement: Placement { x: 40.0, rotation: 90.0, ..p }, drawing: &board };
        let t = in_slot(&turned, "PCIEX16_1", card).unwrap();
        assert_eq!(t.rotation, 90.0);
        let ts = pcie_slots(&[turned]);
        assert_eq!(card_slot_at(&ts, &[], &t), Some(0));
        // Mirrored: the card's bracket end is on the right, at the board's rear edge.
        let flipped = Board { placement: Placement { mirror: true, ..p }, drawing: &board };
        let f = in_slot(&flipped, "PCIEX16_1", card).unwrap();
        assert!(f.mirror && (f.x + f.w - (p.x + p.w)).abs() < 1e-3, "{f:?}");
        assert_eq!(card_slot_at(&pcie_slots(&[flipped]), &[], &f), Some(0));
    }

    fn galahad_ii_pump() -> [f32; 2] {
        use crate::products::lianli::galahad_ii::{PUMP_H, PUMP_W};
        [PUMP_W, PUMP_H]
    }

    /// A pump head the user placed on its own is left where it is, on a socket or
    /// not.
    #[test]
    fn a_pump_head_placed_by_hand_is_left_alone() {
        let board = AuraBoard::new(find("ROG CROSSHAIR X870E HERO"), 0, 0, 4).model().drawing;
        let aio = GalahadIi::default().model();
        let s = sockets(&[Board { placement: at(30.0, 20.0, 19.0, 19.0), drawing: &board }]);
        let by_hand = [Part::of_zones(0..1, "", at(70.0, 70.0, 4.5, 4.5))];
        let cooler = Cooler {
            placement: at(30.0, 3.0, 22.0, 13.0),
            zones: &aio.zones,
            drawing: &aio.drawing,
            parts: &by_hand,
        };
        assert_eq!(plan(&s, &[cooler], &[]), [Plan::Placed]);
        // Its socket stays free for another AIO.
        assert_eq!(taken(&s, &[cooler]), [false]);
        // Skipped (done once already): nothing.
        let fresh = Cooler { parts: &[], ..cooler };
        assert_eq!(plan(&s, &[fresh], &[true]), [Plan::Nothing]);
        // No board, no socket: nothing.
        assert_eq!(plan(&[], &[fresh], &[]), [Plan::Nothing]);
    }

    /// With two sockets, each pump head takes the free one nearest to it; a pump
    /// on a socket already keeps it taken.
    #[test]
    fn two_sockets_take_the_nearest_free_one_each() {
        let board = dual();
        let aio = GalahadIi::default().model();
        let s = sockets(&[Board { placement: at(10.0, 30.0, 19.0, 15.0), drawing: &board }]);
        assert_eq!(s.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["CPU1", "CPU2"]);
        // An AIO above the right-hand socket, another on the left: each takes its
        // nearest.
        let right = Cooler { placement: at(16.0, 3.0, 22.0, 13.0), zones: &aio.zones, drawing: &aio.drawing, parts: &[] };
        let left = Cooler { placement: at(0.0, 3.0, 22.0, 13.0), ..right };
        assert!(centre(&right.zone_at(0))[0] > s[0].centre[0], "nearer CPU2");
        let plans = plan(&s, &[right, left], &[]);
        let socket_of = |p: &Plan| match p {
            Plan::Seat(v) => v[0].1,
            other => panic!("{other:?}"),
        };
        assert_eq!((socket_of(&plans[0]), socket_of(&plans[1])), (1, 0));
        // Both nearer CPU1: the first takes it, the second the next one.
        let plans = plan(&s, &[left, left], &[]);
        assert_eq!((socket_of(&plans[0]), socket_of(&plans[1])), (0, 1));
        // A pump on CPU1 already: a new AIO takes CPU2, however near CPU1 it is.
        let seated = [pump_part(0, on_socket(&s[0], left.zone_mm(0)), "l")];
        let on = Cooler { parts: &seated, ..left };
        assert_eq!(taken(&s, &[on]), [true, false]);
        let plans = plan(&s, &[on, left], &[]);
        assert_eq!(plans[0], Plan::Placed);
        assert_eq!(socket_of(&plans[1]), 1);
        // A third finds no socket.
        assert_eq!(plan(&s, &[on, left, left], &[])[2], Plan::Nothing);
    }
}
