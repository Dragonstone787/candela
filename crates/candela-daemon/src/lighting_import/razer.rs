//! Razer Synapse 3's Chroma Studio exports (description 3.6, 4.7, 5.6, 6.6):
//! a ZIP holding one XML per effect project, read in memory only.
//!
//! The archive is untrusted (5.7, 11): at most [`MAX_ENTRIES`] entries, none
//! larger than [`MAX_ENTRY`] unpacked; entries with links, absolute paths or
//! `..` in their names are skipped; nothing is unpacked to disk. A file that
//! starts like JSON is Synapse 4's form, whose layout isn't known (14.10).
//!
//! Each project is a profile; each device a layer's cells name (by its USB
//! ids, decimal) gets that layer on those cells: on a keyboard by key, through
//! Razer's own 6 × 22 grid as Candela's key table knows it; on other devices
//! on the whole device, marked approximate.

use super::model::{Dev, Hint, Look, Piece, Place, Prof, skip};
use super::xml::Node;
use candela_core::color::Rgb;
use candela_core::device::DeviceKind;
use candela_core::effects::WaveShape;
use std::io::Read;

/// Most entries in an archive (5.7, the reader's choice).
const MAX_ENTRIES: usize = 64;
/// Largest entry, unpacked (5.7).
const MAX_ENTRY: u64 = 8 * 1024 * 1024;

/// What a `.ChromaEffects` file is, by its first bytes (3.6).
pub(super) fn sniff(bytes: &[u8]) -> Result<(), String> {
    let b = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if b.starts_with(b"PK\x03\x04") {
        return Ok(());
    }
    if b.first().is_some_and(|c| *c == b'{' || *c == b'[') {
        return Err("Synapse 4 / Chroma Studio’s JSON form, whose layout isn’t known yet".into());
    }
    Err("not a Chroma Studio export (not a ZIP archive)".into())
}

/// The projects of an archive (entry name and XML), and the entries skipped.
type Projects = (Vec<(String, Node)>, Vec<String>);

/// The XML files of the archive, each parsed; `Err` for the whole file.
pub(super) fn projects(bytes: &[u8]) -> Result<Projects, String> {
    sniff(bytes)?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("the archive can’t be opened: {e}"))?;
    if zip.len() > MAX_ENTRIES {
        return Err(format!("the archive holds {} entries, more than {MAX_ENTRIES}", zip.len()));
    }
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| format!("an entry can’t be read: {e}"))?;
        let name = f.name().map(|n| n.to_string()).unwrap_or_default();
        if f.is_dir() {
            continue;
        }
        if f.is_symlink() || f.enclosed_name().is_none() || name.contains("..") {
            skipped.push(format!("{name}: a link or a path outside the archive, skipped"));
            continue;
        }
        if !name.to_ascii_lowercase().ends_with(".xml") {
            skipped.push(format!("{name}: not an XML file, skipped"));
            continue;
        }
        if f.size() > MAX_ENTRY {
            return Err(format!("{name} is larger than 8 MiB unpacked"));
        }
        let mut data = Vec::new();
        (&mut f).take(MAX_ENTRY + 1).read_to_end(&mut data).map_err(|e| format!("{name} can’t be unpacked: {e}"))?;
        if data.len() as u64 > MAX_ENTRY {
            return Err(format!("{name} is larger than 8 MiB unpacked"));
        }
        let root = super::xml::parse(&data).map_err(|e| format!("{name}: {e}"))?;
        if root.name != "LightingEffects" {
            return Err(format!("{name} isn’t a Chroma Studio project (its root isn’t LightingEffects)"));
        }
        out.push((name, root));
    }
    if out.is_empty() {
        return Err("the archive holds no Chroma Studio project".into());
    }
    Ok((out, skipped))
}

fn int(n: &Node, k: &str) -> Option<i64> {
    n.child(k).and_then(|c| c.text.trim().parse().ok())
}

/// A device element's USB ids (decimal, 4.7).
fn usb(d: &Node) -> Option<(u16, u16)> {
    let v = u16::try_from(int(d, "Vendor_ID")?).ok()?;
    let p = u16::try_from(int(d, "Product_ID")?).ok()?;
    Some((v, p))
}

/// An `RzColor` (4.7): missing channels are 0; `IsBlank` true is no colour.
fn rz_color(n: &Node) -> Result<Option<Rgb>, String> {
    if n.text_at(&["IsBlank"]).is_some_and(|b| b.eq_ignore_ascii_case("true")) {
        return Ok(None);
    }
    let ch = |k: &str| -> Result<u8, String> {
        match int(n, k) {
            None => Ok(0),
            Some(v) => u8::try_from(v).map_err(|_| format!("a colour’s {k} of {v} is outside 0 to 255")),
        }
    };
    Ok(Some(Rgb::new(ch("Red")?, ch("Green")?, ch("Blue")?)))
}

/// Every colour of a region, outside its cells.
fn region_colors(region: &Node) -> Result<Vec<Rgb>, String> {
    let mut out = Vec::new();
    let mut stack: Vec<&Node> = region.children.iter().filter(|c| c.name != "Cells").collect();
    let mut found = Vec::new();
    while let Some(n) = stack.pop() {
        if n.name == "RzColor" {
            found.push(n);
        } else {
            stack.extend(n.children.iter());
        }
    }
    // Back in document order.
    found.reverse();
    for n in found {
        if let Some(c) = rz_color(n)? {
            out.push(c);
        }
    }
    Ok(out)
}

/// One layer's look (6.6), or why not.
fn look(effect: &str, region: &Node) -> Result<Option<(Look, Option<&'static str>)>, String> {
    let colors = region_colors(region)?;
    Ok(Some(match effect {
        "static" => (Look::Solid(*colors.first().ok_or("no colour")?), None),
        "breathing" => {
            if colors.is_empty() {
                return Err("no colours".into());
            }
            let period = match region.text_at(&["Duration"]).map(str::trim) {
                Some("short") => 2.0,
                Some("long") => 6.0,
                _ => 4.0,
            };
            (Look::Breathing { colors, period, min: 0.0 }, Some("the time of Razer’s short, medium and long is the reader’s choice"))
        }
        "spectrum" => (Look::Cycle { speed: 0.1, saturation: 1.0 }, Some("Razer’s speed has no known unit: 0.1 turns per second")),
        "wave" => {
            let angle = region.text_at(&["Angle"]).and_then(|a| a.trim().parse::<f32>().ok()).unwrap_or(90.0);
            (
                Look::Wave { speed: 0.2, scale: 1.0, per_led: None, angle, shape: WaveShape::Straight },
                Some("Razer’s zero direction and speed unit aren’t known: its angle is used as Candela’s, 0.2 per second"),
            )
        }
        _ => return Ok(None),
    }))
}

/// The profiles of a Chroma Studio archive.
pub(super) fn read(bytes: &[u8]) -> Result<Vec<Prof>, String> {
    let (list, skipped) = projects(bytes)?;
    let mut out = Vec::new();
    for (file, root) in list {
        let mut prof = Prof { key: format!("project:{file}"), name: root.text_at(&["Name"]).filter(|n| !n.is_empty()).unwrap_or(&file).to_string(), ..Prof::default() };
        if let Some(v) = root.text_at(&["Version"]).map(str::trim).filter(|v| *v != "3") {
            prof.notes.push(format!("Project version {v}: only version 3 was seen; read as far as it is understood."));
        }
        for s in &skipped {
            prof.notes.push(s.clone());
        }
        let mut devs: Vec<Dev> = Vec::new();
        let mut keyboards: Vec<(u16, u16)> = Vec::new();
        for d in root.child("Devices").map(|d| d.all("Device").collect::<Vec<_>>()).unwrap_or_default() {
            let Some(ids) = usb(d) else { continue };
            if int(d, "Type") == Some(2) {
                keyboards.push(ids);
            }
            if devs.iter().any(|x| x.hint.usb == Some(ids)) {
                continue;
            }
            let name = d.text_at(&["Name"]).unwrap_or("Razer device").to_string();
            devs.push(Dev {
                key: format!("{:04x}:{:04x}", ids.0, ids.1),
                hint: Hint { name, vendor: Some("Razer".into()), usb: Some(ids), kind: (int(d, "Type") == Some(2)).then_some(DeviceKind::Keyboard), ..Hint::default() },
                ..Dev::default()
            });
        }
        for (li, layer) in root.child("EffectLayers").map(|l| l.all("EffectLayer").collect::<Vec<_>>()).unwrap_or_default().into_iter().enumerate() {
            let effect = layer.text_at(&["Effect"]).unwrap_or_default().trim().to_lowercase();
            let label = layer.text_at(&["Name"]).filter(|n| !n.is_empty()).map_or_else(|| format!("Layer {} ({effect})", li + 1), |n| format!("{n} ({effect})"));
            if layer.text_at(&["Visible"]).is_some_and(|v| v.eq_ignore_ascii_case("false")) || effect == "none" {
                continue;
            }
            let alpha = layer.text_at(&["Alpha"]).and_then(|a| a.trim().parse::<f32>().ok()).unwrap_or(100.0) / 100.0;
            for region in layer.child("Regions").map(|r| r.all("EffectRegion").collect::<Vec<_>>()).unwrap_or_default() {
                let items: Vec<&Node> = region.child("Cells").map(|c| c.all("Item").collect()).unwrap_or_default();
                for item in items {
                    let Some(ids) = item.at(&["Key", "Device"]).and_then(usb) else { continue };
                    let cells: Vec<(u8, u8)> = item
                        .child("Value")
                        .map(|v| {
                            let mut all = Vec::new();
                            v.walk(&mut all);
                            all.into_iter()
                                .filter(|n| n.name == "DeviceCell")
                                .filter_map(|c| Some((u8::try_from(int(c, "Row")?).ok()?, u8::try_from(int(c, "Col")?).ok()?)))
                                .collect()
                        })
                        .unwrap_or_default();
                    let i = match devs.iter().position(|x| x.hint.usb == Some(ids)) {
                        Some(i) => i,
                        None => {
                            let name = item.at(&["Key", "Device"]).and_then(|d| d.text_at(&["Name"])).unwrap_or("Razer device").to_string();
                            devs.push(Dev { key: format!("{:04x}:{:04x}", ids.0, ids.1), hint: Hint { name, vendor: Some("Razer".into()), usb: Some(ids), ..Hint::default() }, ..Dev::default() });
                            devs.len() - 1
                        }
                    };
                    let dev = &mut devs[i];
                    let keyboard = keyboards.contains(&ids);
                    let place = if keyboard && !cells.is_empty() { Place::Cells(cells) } else { Place::Device };
                    match look(&effect, region) {
                        Ok(Some((l, approx))) => {
                            let mut p = Piece::new(&label, l, place).opacity(alpha);
                            if let Some(a) = approx {
                                p = p.approx(a);
                            }
                            if !keyboard {
                                p = p.approx("on the whole device: only a keyboard’s cells are placed key by key");
                            }
                            dev.pieces.push(p);
                        }
                        Ok(None) => dev.left_out.push(skip(&label, "an effect Candela has no counterpart for (reactive, audio, screen …)")),
                        Err(why) => dev.left_out.push(skip(&label, why)),
                    }
                }
            }
        }
        prof.devices = devs.into_iter().filter(|d| !d.pieces.is_empty() || !d.left_out.is_empty()).collect();
        out.push(prof);
    }
    Ok(out)
}
