//! The checks for a product's page (`page` in `maker.json`) and for what its module draws
//! ([`candela_core::page`]).

use crate::manifest::{check_id, check_link, check_text};
use candela_core::page::{Item, Page, Section, Shape};

const MAX_SECTIONS: usize = 24;
const MAX_ITEMS: usize = 48;
/// The largest drawing area, in its own units.
const MAX_AREA: u16 = 1200;
/// Pictures a second of a drawing area.
const MAX_FPS: u8 = 30;
/// Shapes in one picture, and points of all of them.
const MAX_SHAPES: usize = 2000;
const MAX_POINTS: usize = 20_000;

/// Checks a page as `maker.json` has it.
pub fn check(page: &[Section]) -> Result<(), String> {
    if page.len() > MAX_SECTIONS {
        return Err(format!("page: at most {MAX_SECTIONS} sections"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for s in page {
        check_text("a section's title", &s.title, 60, true)?;
        let at = |e: String| format!("page, {:?}: {e}", s.title);
        check_text("its help", &s.help, 400, false).map_err(at)?;
        if s.items.is_empty() || s.items.len() > MAX_ITEMS {
            return Err(at(format!("1 to {MAX_ITEMS} items")));
        }
        for i in &s.items {
            item(i).map_err(at)?;
            if let Item::Button { key: id, .. } | Item::Area { id, .. } = i
                && !ids.insert(id)
            {
                return Err(at(format!("{id:?} is there twice")));
            }
        }
    }
    Ok(())
}

fn item(i: &Item) -> Result<(), String> {
    match i {
        Item::Option { key } => check_id("option", key),
        Item::Fan { id } => check_id("fan", id),
        Item::Reading { of, look: _, min, max } => {
            check_id("reading", of)?;
            let fits = [min, max].iter().all(|v| v.is_none_or(f32::is_finite)) && min.unwrap_or(0.0) < max.unwrap_or(f32::MAX);
            if fits { Ok(()) } else { Err(format!("reading {of}: min has to be below max")) }
        }
        Item::Button { key, label, help, confirm } => {
            check_id("button", key)?;
            check_text("a button's label", label, 40, true)?;
            check_text("its help", help, 400, false)?;
            check_text("its confirm", confirm, 400, false)
        }
        Item::Picture { file, label } => {
            if !crate::pictures::is_name(file) {
                return Err(format!("picture {file:?}: a .png or .webp file"));
            }
            check_text("a picture's label", label, 200, true)
        }
        Item::Text { text } => check_text("a text", text, 1000, true),
        Item::Link { label, url } => {
            check_text("a link's label", label, 60, true)?;
            if url.is_empty() { Err("a link needs its url".into()) } else { check_link("url", url) }
        }
        Item::Area { id, label, width, height, fps, touch: _ } => {
            check_id("area", id)?;
            check_text("an area's label", label, 200, true)?;
            let sized = [width, height].iter().all(|v| (16..=MAX_AREA).contains(v));
            if sized && (1..=MAX_FPS).contains(fps) {
                Ok(())
            } else {
                Err(format!("area {id}: 16 to {MAX_AREA} units each way, and 1 to {MAX_FPS} fps"))
            }
        }
    }
}

/// The functions a page needs its module to have.
pub fn functions(page: &[Section]) -> impl Iterator<Item = &'static str> {
    page.iter().flat_map(|s| &s.items).flat_map(|i| match i {
        Item::Button { .. } => &["candela_press"][..],
        Item::Area { touch: false, .. } => &["candela_draw"],
        Item::Area { touch: true, .. } => &["candela_draw", "candela_touch"],
        _ => &[],
    }).copied()
}

/// The files with pictures that a page names.
pub fn pictures(page: &[Section]) -> impl Iterator<Item = &str> {
    page.iter().flat_map(|s| &s.items).filter_map(|i| match i {
        Item::Picture { file, .. } => Some(file.as_str()),
        _ => None,
    })
}

/// The texts of a page that people read.
pub fn texts(page: &[Section]) -> Vec<&str> {
    let mut out = Vec::new();
    for s in page {
        out.extend([s.title.as_str(), &s.help]);
        for i in &s.items {
            match i {
                Item::Button { label, help, confirm, .. } => out.extend([label.as_str(), help, confirm]),
                Item::Picture { label, .. } | Item::Link { label, .. } | Item::Area { label, .. } => out.push(label),
                Item::Text { text } => out.push(text),
                Item::Option { .. } | Item::Reading { .. } | Item::Fan { .. } => {}
            }
        }
    }
    out.retain(|t| !t.is_empty());
    out
}

/// The page as the service shows it: `address` gives a file's.
pub fn served(page: &[Section], picture: Option<String>, address: impl Fn(&str) -> String) -> Page {
    let mut sections = page.to_vec();
    for i in sections.iter_mut().flat_map(|s| &mut s.items) {
        if let Item::Picture { file, .. } = i {
            *file = address(file);
        }
    }
    Page { picture, sections }
}

/// Reads what a module drew: a JSON list of shapes. `picture` gives the address of one of
/// the package's pictures, if there is one with that name.
pub fn shapes(json: &[u8], picture: impl Fn(&str) -> Option<String>) -> Result<Vec<Shape>, String> {
    let mut list: Vec<Shape> = serde_json::from_slice(json).map_err(|e| format!("what the module drew: {e}"))?;
    if list.len() > MAX_SHAPES {
        return Err(format!("the module drew more than {MAX_SHAPES} shapes"));
    }
    // (JSON has no infinite numbers, but ones too large for an f32 become infinite.)
    let sound = |v: &[f32]| v.iter().all(|v| v.is_finite() && v.abs() < 1e5);
    let mut points = 0;
    for s in &mut list {
        let fits = match s {
            Shape::Rect { at, width, round, .. } => sound(at) && sound(&[*width, *round]),
            Shape::Circle { at, width, .. } => sound(at) && at[2] >= 0.0 && sound(&[*width]),
            Shape::Arc { at, from, to, width, .. } => sound(at) && at[2] >= 0.0 && sound(&[*from, *to, *width]),
            Shape::Path { points: p, width, .. } => {
                points += p.len();
                points <= MAX_POINTS && sound(&[*width]) && p.iter().all(|p| sound(p))
            }
            Shape::Text { text, at, size, .. } => {
                *text = crate::plain(text, 200);
                sound(at) && (1.0..=400.0).contains(size)
            }
            Shape::Picture { file, at } => match picture(file) {
                Some(address) => {
                    *file = address;
                    sound(at)
                }
                None => return Err(format!("the module drew a picture the package hasn't: {:?}", crate::plain(file, 80))),
            },
        };
        if !fits {
            return Err("the module drew a shape with impossible numbers".into());
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn page(v: &Value) -> Result<Vec<Section>, String> {
        let page: Vec<Section> = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
        check(&page).map(|()| page)
    }

    #[test]
    fn a_page_is_checked() {
        let good = json!([{ "title": "Loop", "help": "What it is.", "items": [
            { "show": "reading", "of": "water", "as": "graph" },
            { "show": "button", "key": "fill", "label": "Fill the loop", "confirm": "The pump runs at full speed." },
            { "show": "picture", "file": "pictures/ports.webp", "label": "The ports" },
            { "show": "area", "id": "curve", "label": "The curve", "width": 320, "height": 120 }
        ] }]);
        let p = page(&good).unwrap();
        assert_eq!(pictures(&p).collect::<Vec<_>>(), ["pictures/ports.webp"]);
        assert_eq!(texts(&p), ["Loop", "What it is.", "Fill the loop", "The pump runs at full speed.", "The ports", "The curve"]);
        let shown = served(&p, None, |f| format!("/files/{f}"));
        assert!(matches!(&shown.sections[0].items[2], Item::Picture { file, .. } if file == "/files/pictures/ports.webp"));
        let one = |item: Value| page(&json!([{ "title": "A", "items": [item] }]));
        for (bad, why) in [
            (json!({ "show": "link", "label": "Buy", "url": "javascript:alert(1)" }), "https://"),
            (json!({ "show": "link", "label": "Buy", "url": "" }), "url"),
            (json!({ "show": "picture", "file": "a.svg", "label": "x" }), ".png"),
            (json!({ "show": "picture", "file": "a.png", "label": "" }), "missing"),
            (json!({ "show": "area", "id": "big", "label": "x", "width": 9000, "height": 10 }), "units"),
            (json!({ "show": "area", "id": "fast", "label": "x", "width": 100, "height": 100, "fps": 240 }), "fps"),
            (json!({ "show": "reading", "of": "water", "min": 5, "max": 5 }), "min"),
            (json!({ "show": "button", "key": "X", "label": "x" }), "small letters"),
        ] {
            assert!(one(bad.clone()).unwrap_err().contains(why), "{bad}");
        }
        let twice = json!({ "show": "button", "key": "fill", "label": "Fill" });
        assert!(page(&json!([{ "title": "A", "items": [twice, twice] }])).unwrap_err().contains("twice"));
        assert!(page(&json!([{ "title": "A", "items": [] }])).is_err());
    }

    #[test]
    fn what_a_module_draws_is_checked() {
        let draw = |v: Value| shapes(v.to_string().as_bytes(), |f| (f == "a.png").then(|| "/a.png".to_string()));
        let ok = draw(json!([
            { "is": "text", "text": "a\u{0}b", "at": [1, 2], "size": 12, "fill": "text" },
            { "is": "picture", "file": "a.png", "at": [0, 0, 10, 10] },
            { "is": "path", "points": [[0, 0], [5, 5]], "line": "accent" }
        ]))
        .unwrap();
        assert!(matches!(&ok[0], Shape::Text { text, .. } if text == "ab"));
        assert!(matches!(&ok[1], Shape::Picture { file, .. } if file == "/a.png"));
        assert!(draw(json!([{ "is": "picture", "file": "https://example.com/x.png", "at": [0, 0, 1, 1] }])).is_err());
        assert!(draw(json!([{ "is": "circle", "at": [0, 0, 1e30], "fill": "text" }])).is_err());
        assert!(draw(json!([{ "is": "text", "text": "x", "at": [0, 0], "size": 9000, "fill": "text" }])).is_err());
        assert!(draw(json!({ "html": "<script>" })).is_err());
        let many: Vec<Value> = (0..=MAX_SHAPES).map(|_| json!({ "is": "circle", "at": [0, 0, 1] })).collect();
        assert!(draw(json!(many)).unwrap_err().contains("shapes"));
    }
}
