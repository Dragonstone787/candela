//! Home's dashboards (docs/design/ui-plan.md, section 4): tabs of sections of
//! cards, kept in the configuration file (`dashboards`) and read and replaced
//! whole through `GET` and `PUT /api/dashboards` (`web/dashboards.rs`).
//!
//! The website draws them; the service only keeps them, checked: counts and
//! sizes within limits, card types the website knows, ids that are unique, and
//! fields it doesn't know left out. The automatic Overview (built from the
//! hardware by the website) is always there and always first: until it is
//! edited it is kept as `auto` without sections.
//!
//! A dashboard shows in one of three layouts ([`Layout`]): tiles (its sections of
//! cards), the PC with readings beside it (`pc`) or a board of controls
//! (`columns`). It keeps what each of them needs, so changing the layout loses
//! nothing; one saved before there were layouts has only its sections.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The version of the format (`version` in `GET /api/dashboards`).
pub const VERSION: u32 = 1;
/// The automatic dashboard's id.
pub const OVERVIEW: &str = "overview";
/// The most dashboards.
pub const MAX_DASHBOARDS: usize = 16;
/// The most sections on a dashboard.
pub const MAX_SECTIONS: usize = 16;
/// The most cards in a section.
pub const MAX_CARDS: usize = 48;
/// The most cards on a dashboard, in all its sections.
pub const MAX_CARDS_TOTAL: usize = 160;
/// The longest name of a dashboard or title of a section, in characters.
pub const MAX_NAME: usize = 40;
/// The longest id of a dashboard or section (letters, digits, `-` and `_`).
pub const MAX_ID: usize = 40;
/// The longest id of a card and the longest reading, in characters.
pub const MAX_REF: usize = 160;
/// The widest card, in columns of its section (or `"full"`).
pub const MAX_W: u8 = 8;
/// The tallest card, in rows.
pub const MAX_H: u8 = 6;

/// The most readings in one card or beside one part of the PC.
pub const MAX_READINGS: usize = 8;
/// The most cards beside the picture of the PC.
pub const MAX_BESIDE: usize = 8;

/// The card types the website draws (`type`).
pub const TYPES: [&str; 21] = [
    "quick", "alerts", "gauge", "stat", "meter", "fans", "pump", "gpu-fans", "curve", "power", "pins", "gpu-preset",
    "effect", "device", "temperatures", "gpu", "game", "lighting", "sound", "screens", "readings",
];
/// The columns of the control board.
pub const COLUMNS: [&str; 5] = ["lighting", "fans", "gpu", "sound", "screens"];
/// What shows beside the picture of the PC: readings, every fan, or the game.
pub const BESIDE: [&str; 3] = ["readings", "fans", "game"];

/// How a dashboard shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Its sections of cards.
    Tiles,
    /// The PC in the middle, readings around it.
    Pc,
    /// A column of controls for each part.
    Controls,
}

/// The side of the picture a card is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Left,
    Right,
}

/// A card beside the picture of the PC, with a line to its part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beside {
    pub id: String,
    /// One of [`BESIDE`].
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub side: Side,
    /// The device in the picture its line goes to; none: no line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readings: Vec<String>,
}

/// When a section shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    #[default]
    Always,
    /// While a game runs.
    Game,
    /// While an alert is on.
    Alert,
}

/// The word `"full"`: a card as wide as its section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Full {
    Full,
}

/// A card's width: columns, or the whole section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Width {
    Cols(u8),
    Full(Full),
}

impl Default for Width {
    fn default() -> Self {
        Width::Cols(2)
    }
}

fn d_h() -> u8 {
    2
}
fn d_span() -> u8 {
    2
}

/// A card: what it shows (`type`, and `reading` for the cards of one reading or
/// one device) and its size in columns and rows of its section's grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub w: Width,
    #[serde(default = "d_h")]
    pub h: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<String>,
    /// The readings of a `readings` card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readings: Vec<String>,
}

/// A section: its title, how many tracks of the grid it wants (2 or 4), when it
/// shows, and its cards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "d_span")]
    pub span: u8,
    #[serde(default)]
    pub show: Show,
    /// Every card is one tile of the same size, whatever its `w` and `h`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equal: bool,
    #[serde(default)]
    pub cards: Vec<Card>,
}

/// A dashboard: a tab of Home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dashboard {
    pub id: String,
    pub name: String,
    /// Built from the hardware by the website (the Overview until it is edited):
    /// it has no sections of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// How it shows; none in one saved before there were layouts: tiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// The tiles.
    #[serde(default)]
    pub sections: Vec<Section>,
    /// The cards beside the PC; none: it never had that layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pc: Option<Vec<Beside>>,
    /// The control board's columns, of [`COLUMNS`]; none: it never had that layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
}

impl Dashboard {
    /// The automatic Overview.
    pub fn overview() -> Self {
        Dashboard {
            id: OVERVIEW.into(),
            name: "Overview".into(),
            auto: true,
            layout: None,
            sections: Vec::new(),
            pc: None,
            columns: None,
        }
    }
}

/// The dashboards to show: the saved ones, or only the automatic Overview.
pub fn shown(saved: &[Dashboard]) -> Vec<Dashboard> {
    if saved.is_empty() {
        vec![Dashboard::overview()]
    } else {
        saved.to_vec()
    }
}

/// A dashboard's or section's id: 1 to [`MAX_ID`] letters, digits, `-` and `_`
/// (it goes in the address, `#/home/<id>`).
fn check_id(what: &str, id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_ID || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err(format!("{what} id {id:?} must be 1 to {MAX_ID} letters, digits, - or _"));
    }
    Ok(())
}

/// Text without control characters, at most `max` characters; trimmed.
fn tidy(what: &str, text: &str, max: usize, empty_ok: bool) -> Result<String, String> {
    let t = text.trim();
    if t.chars().any(char::is_control) {
        return Err(format!("{what} has a control character"));
    }
    if t.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    if t.is_empty() && !empty_ok {
        return Err(format!("{what} is empty"));
    }
    Ok(t.to_string())
}

fn check_card(at: &str, c: &Card) -> Result<Card, String> {
    let id = tidy(&format!("{at} id"), &c.id, MAX_REF, false)?;
    if !TYPES.contains(&c.kind.as_str()) {
        return Err(format!("{at}: no card type {:?}", c.kind));
    }
    if let Width::Cols(w) = c.w
        && !(1..=MAX_W).contains(&w)
    {
        return Err(format!("{at}: w must be 1 to {MAX_W} or \"full\""));
    }
    if !(1..=MAX_H).contains(&c.h) {
        return Err(format!("{at}: h must be 1 to {MAX_H}"));
    }
    let reading = match &c.reading {
        None => None,
        Some(r) => Some(tidy(&format!("{at} reading"), r, MAX_REF, false)?),
    };
    Ok(Card {
        id,
        kind: c.kind.clone(),
        w: c.w,
        h: c.h,
        reading,
        readings: check_readings(at, &c.readings)?,
    })
}

/// The readings of a card: at most [`MAX_READINGS`], each once.
fn check_readings(at: &str, list: &[String]) -> Result<Vec<String>, String> {
    if list.len() > MAX_READINGS {
        return Err(format!("{at}: at most {MAX_READINGS} readings"));
    }
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for r in list {
        let r = tidy(&format!("{at} reading"), r, MAX_REF, false)?;
        if !out.contains(&r) {
            out.push(r);
        }
    }
    Ok(out)
}

fn check_beside(at: &str, list: &[Beside]) -> Result<Vec<Beside>, String> {
    if list.len() > MAX_BESIDE {
        return Err(format!("{at}: at most {MAX_BESIDE} cards beside the PC"));
    }
    let mut ids = HashSet::new();
    let mut out = Vec::with_capacity(list.len());
    for b in list {
        let id = tidy(&format!("{at}, beside the PC: the id"), &b.id, MAX_REF, false)?;
        let bat = format!("{at}, beside the PC, {id}");
        if !BESIDE.contains(&b.kind.as_str()) {
            return Err(format!("{bat}: no type {:?}", b.kind));
        }
        if !ids.insert(id.clone()) {
            return Err(format!("{at}: two cards beside the PC are {id}"));
        }
        out.push(Beside {
            id,
            kind: b.kind.clone(),
            side: b.side,
            device: match &b.device {
                None => None,
                Some(d) => Some(tidy(&format!("{bat}: the device"), d, MAX_REF, false)?),
            },
            readings: check_readings(&bat, &b.readings)?,
        });
    }
    Ok(out)
}

fn check_columns(at: &str, list: &[String]) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    for c in list {
        if !COLUMNS.contains(&c.as_str()) {
            return Err(format!("{at}: no column {c:?}"));
        }
        if !seen.insert(c.as_str()) {
            return Err(format!("{at}: two columns are {c}"));
        }
    }
    Ok(list.to_vec())
}

fn check_dashboard(d: &Dashboard) -> Result<Dashboard, String> {
    check_id("dashboard", &d.id)?;
    let at = format!("dashboard {}", d.id);
    let name = tidy(&format!("{at}: the name"), &d.name, MAX_NAME, false)?;
    if d.auto {
        if d.id != OVERVIEW {
            return Err(format!("{at}: only the Overview is built from the hardware"));
        }
        return Ok(Dashboard {
            id: d.id.clone(),
            name,
            ..Dashboard::overview()
        });
    }
    if d.sections.len() > MAX_SECTIONS {
        return Err(format!("{at}: at most {MAX_SECTIONS} sections"));
    }
    let mut section_ids = HashSet::new();
    let mut card_ids = HashSet::new();
    let mut total = 0;
    let mut sections = Vec::with_capacity(d.sections.len());
    for s in &d.sections {
        check_id("section", &s.id)?;
        if !section_ids.insert(s.id.as_str()) {
            return Err(format!("{at}: two sections are {}", s.id));
        }
        let sat = format!("{at}, section {}", s.id);
        let title = tidy(&format!("{sat}: the title"), &s.title, MAX_NAME, true)?;
        if s.span != 2 && s.span != 4 {
            return Err(format!("{sat}: span must be 2 or 4"));
        }
        if s.cards.len() > MAX_CARDS {
            return Err(format!("{sat}: at most {MAX_CARDS} cards"));
        }
        total += s.cards.len();
        if total > MAX_CARDS_TOTAL {
            return Err(format!("{at}: at most {MAX_CARDS_TOTAL} cards"));
        }
        let mut cards = Vec::with_capacity(s.cards.len());
        for c in &s.cards {
            let card = check_card(&format!("{sat}, card {}", c.id.trim()), c)?;
            if !card_ids.insert(card.id.clone()) {
                return Err(format!("{at}: two cards are {}", card.id));
            }
            cards.push(card);
        }
        sections.push(Section {
            id: s.id.clone(),
            title,
            span: s.span,
            show: s.show,
            equal: s.equal,
            cards,
        });
    }
    Ok(Dashboard {
        id: d.id.clone(),
        name,
        auto: false,
        layout: d.layout,
        sections,
        pc: d.pc.as_deref().map(|l| check_beside(&at, l)).transpose()?,
        columns: d.columns.as_deref().map(|l| check_columns(&at, l)).transpose()?,
    })
}

/// A page from before there were layouts sends dashboards without one: those keep
/// the layout, and what it shows, of the dashboard `saved` under the same id. A
/// page that knows layouts always names one.
pub fn keep_layouts(list: &mut [Dashboard], saved: &[Dashboard]) {
    for d in list.iter_mut().filter(|d| !d.auto && d.layout.is_none()) {
        if let Some(was) = saved.iter().find(|s| s.id == d.id && !s.auto) {
            d.layout = was.layout;
            d.pc = d.pc.take().or_else(|| was.pc.clone());
            d.columns = d.columns.take().or_else(|| was.columns.clone());
        }
    }
}

/// Checks dashboards sent to be saved and tidies them: names trimmed, the
/// Overview first (the automatic one put back when it is missing). An error
/// says what doesn't fit, and nothing is saved.
pub fn check(list: &[Dashboard]) -> Result<Vec<Dashboard>, String> {
    if list.len() > MAX_DASHBOARDS {
        return Err(format!("at most {MAX_DASHBOARDS} dashboards"));
    }
    let mut ids = HashSet::new();
    let mut out = Vec::with_capacity(list.len() + 1);
    for d in list {
        let d = check_dashboard(d)?;
        if !ids.insert(d.id.clone()) {
            return Err(format!("two dashboards are {}", d.id));
        }
        out.push(d);
    }
    match out.iter().position(|d| d.id == OVERVIEW) {
        Some(0) => {}
        Some(i) => {
            let o = out.remove(i);
            out.insert(0, o);
        }
        None => {
            if out.len() >= MAX_DASHBOARDS {
                return Err(format!("at most {MAX_DASHBOARDS} dashboards, the Overview among them"));
            }
            out.insert(0, Dashboard::overview());
        }
    }
    Ok(out)
}

/// What the configuration keeps: nothing while only the automatic Overview is
/// there, so the file stays as it was for people who never edit Home.
pub fn to_keep(list: Vec<Dashboard>) -> Vec<Dashboard> {
    if list.len() == 1 && list[0] == Dashboard::overview() {
        Vec::new()
    } else {
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(v: Value) -> Vec<Dashboard> {
        serde_json::from_value(v).expect("parses")
    }

    fn card(id: &str, kind: &str) -> Value {
        json!({ "id": id, "type": kind, "w": 1, "h": 2 })
    }

    fn board(id: &str, cards: Vec<Value>) -> Value {
        json!({ "id": id, "name": format!("Board {id}"), "sections": [ { "id": "s1", "title": "One", "span": 2, "cards": cards } ] })
    }

    #[test]
    fn nothing_saved_shows_the_automatic_overview() {
        let shown = shown(&[]);
        assert_eq!(shown, vec![Dashboard::overview()]);
        assert_eq!(
            serde_json::to_value(&shown).unwrap(),
            json!([{ "id": "overview", "name": "Overview", "auto": true, "sections": [] }])
        );
        assert!(to_keep(check(&[]).unwrap()).is_empty(), "only the Overview: nothing kept");
    }

    #[test]
    fn a_dashboard_is_kept_tidied_with_the_overview_first() {
        let list = parse(json!([
            { "id": "gaming", "name": "  Gaming ", "colour": "red", "sections": [
                { "id": "sys", "title": " System ", "span": 4, "show": "game", "extra": 1, "cards": [
                    { "id": "cpu", "type": "gauge", "w": 1, "h": 2, "reading": "cpu.temp", "warn": 80 },
                    { "id": "preset", "type": "gpu-preset", "w": "full", "h": 1 },
                ] } ] },
            { "id": "overview", "name": "Overview", "auto": true, "sections": [ { "id": "x", "cards": [] } ] },
        ]));
        let out = check(&list).unwrap();
        assert_eq!(out[0], Dashboard::overview(), "the Overview first, without sections while automatic");
        let v = serde_json::to_value(&out[1]).unwrap();
        // Fields the service doesn't know are left out; text is trimmed.
        assert_eq!(
            v,
            json!({ "id": "gaming", "name": "Gaming", "sections": [ { "id": "sys", "title": "System", "span": 4, "show": "game", "cards": [
                { "id": "cpu", "type": "gauge", "w": 1, "h": 2, "reading": "cpu.temp" },
                { "id": "preset", "type": "gpu-preset", "w": "full", "h": 1 },
            ] } ] })
        );
        assert_eq!(to_keep(out.clone()).len(), 2);
    }

    #[test]
    fn the_overview_comes_back_when_left_out_and_can_be_edited() {
        let out = check(&parse(json!([board("desk", vec![card("a", "stat")])]))).unwrap();
        assert_eq!(out.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["overview", "desk"]);
        let edited = check(&parse(json!([board("overview", vec![card("a", "alerts")])]))).unwrap();
        assert!(!edited[0].auto);
        assert_eq!(edited[0].sections[0].cards[0].kind, "alerts");
    }

    #[test]
    fn mistakes_are_refused_by_what_they_are() {
        let many_cards: Vec<Value> = (0..=MAX_CARDS).map(|i| card(&format!("c{i}"), "stat")).collect();
        let many_boards: Vec<Value> = (0..=MAX_DASHBOARDS).map(|i| board(&format!("b{i}"), vec![])).collect();
        let many_sections = json!([{ "id": "b", "name": "B", "sections": (0..=MAX_SECTIONS).map(|i| json!({ "id": format!("s{i}"), "cards": [] })).collect::<Vec<_>>() }]);
        let total = json!([{ "id": "b", "name": "B", "sections": (0..4).map(|s| json!({ "id": format!("s{s}"), "cards": (0..45).map(|i| card(&format!("c{s}-{i}"), "stat")).collect::<Vec<_>>() })).collect::<Vec<_>>() }]);
        for (v, why) in [
            (json!([board("b", vec![card("a", "clock")])]), "no card type \"clock\""),
            (json!([board("b", vec![json!({ "id": "a", "type": "stat", "w": 9, "h": 2 })])]), "w must be 1 to 8"),
            (json!([board("b", vec![json!({ "id": "a", "type": "stat", "w": 0, "h": 2 })])]), "w must be 1 to 8"),
            (json!([board("b", vec![json!({ "id": "a", "type": "stat", "w": 1, "h": 7 })])]), "h must be 1 to 6"),
            (json!([board("b", vec![card("a", "stat"), card("a", "gauge")])]), "two cards are a"),
            (json!([board("b", vec![]), board("b", vec![])]), "two dashboards are b"),
            (json!([board("b c", vec![])]), "letters, digits"),
            (json!([board("", vec![])]), "letters, digits"),
            (json!([{ "id": "b", "name": "  ", "sections": [] }]), "the name is empty"),
            (json!([{ "id": "b", "name": "x".repeat(41), "sections": [] }]), "longer than 40"),
            (json!([{ "id": "b", "name": "a\nb", "sections": [] }]), "control character"),
            (json!([{ "id": "b", "name": "B", "auto": true }]), "only the Overview"),
            (json!([{ "id": "b", "name": "B", "sections": [ { "id": "s", "span": 3, "cards": [] } ] }]), "span must be 2 or 4"),
            (json!([{ "id": "b", "name": "B", "sections": [ { "id": "s", "cards": [] }, { "id": "s", "cards": [] } ] }]), "two sections are s"),
            (json!([board("b", many_cards)]), "at most 48 cards"),
            (Value::Array(many_boards), "at most 16 dashboards"),
            (many_sections, "at most 16 sections"),
            (total, "at most 160 cards"),
        ] {
            let list: Vec<Dashboard> = serde_json::from_value(v.clone()).expect("parses");
            let err = check(&list).expect_err(why);
            assert!(err.contains(why), "{why}: {err}");
        }
    }

    #[test]
    fn a_layout_and_what_it_shows_are_kept_and_checked() {
        let list = parse(json!([
            { "id": "pc", "name": "PC", "layout": "pc", "sections": [], "pc": [
                { "id": "gpu", "type": "readings", "side": "right", "device": "asus:gpu", "colour": 1, "readings": ["gpu.temp", " gpu.load ", "gpu.temp"] },
                { "id": "game", "type": "game" },
            ] },
            { "id": "board", "name": "Board", "layout": "controls", "columns": ["sound", "fans"], "sections": [
                { "id": "t", "equal": true, "cards": [ { "id": "r", "type": "readings", "w": 2, "h": 4, "readings": ["cpu.temp"] } ] } ] },
        ]));
        let out = check(&list).unwrap();
        assert_eq!(
            serde_json::to_value(&out[1..]).unwrap(),
            json!([
                { "id": "pc", "name": "PC", "layout": "pc", "sections": [], "pc": [
                    { "id": "gpu", "type": "readings", "side": "right", "device": "asus:gpu", "readings": ["gpu.temp", "gpu.load"] },
                    { "id": "game", "type": "game", "side": "left" },
                ] },
                { "id": "board", "name": "Board", "layout": "controls", "columns": ["sound", "fans"], "sections": [
                    { "id": "t", "title": "", "span": 2, "show": "always", "equal": true, "cards": [
                        { "id": "r", "type": "readings", "w": 2, "h": 4, "readings": ["cpu.temp"] } ] } ] },
            ])
        );
        let one = |more: Value| {
            let mut b = json!({ "id": "b", "name": "B" });
            b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            check(&parse(json!([b]))).expect_err("refused")
        };
        let nine: Vec<String> = (0..9).map(|i| format!("r{i}")).collect();
        for (more, why) in [
            (json!({ "columns": ["sound", "radio"] }), "no column \"radio\""),
            (json!({ "columns": ["sound", "sound"] }), "two columns are sound"),
            (json!({ "pc": [ { "id": "a", "type": "dial" } ] }), "no type \"dial\""),
            (json!({ "pc": [ { "id": "a", "type": "game" }, { "id": "a", "type": "fans" } ] }), "two cards beside the PC are a"),
            (json!({ "pc": [ { "id": "a", "type": "readings", "readings": nine } ] }), "at most 8 readings"),
            (json!({ "pc": (0..9).map(|i| json!({ "id": format!("c{i}"), "type": "fans" })).collect::<Vec<_>>() }), "at most 8 cards"),
            (json!({ "pc": [ { "id": "a", "type": "readings", "readings": [""] } ] }), "is empty"),
        ] {
            let err = one(more);
            assert!(err.contains(why), "{why}: {err}");
        }
        assert!(serde_json::from_value::<Dashboard>(json!({ "id": "b", "name": "B", "layout": "wheel" })).is_err());
    }

    #[test]
    fn an_older_page_keeps_the_layouts_it_does_not_know() {
        let saved = check(&parse(json!([{ "id": "desk", "name": "Desk", "layout": "controls", "columns": ["sound"], "pc": [] }]))).unwrap();
        let mut old = parse(json!([{ "id": "overview", "name": "Overview", "auto": true }, { "id": "desk", "name": "Office", "sections": [] }, { "id": "new", "name": "New" }]));
        keep_layouts(&mut old, &saved);
        assert_eq!((old[1].name.as_str(), old[1].layout), ("Office", Some(Layout::Controls)));
        assert_eq!(old[1].columns.as_deref(), Some(&["sound".to_string()][..]));
        assert_eq!((old[0].layout, old[2].layout), (None, None));
        // One that names the layout says what it means.
        let mut new = parse(json!([{ "id": "desk", "name": "Desk", "layout": "tiles" }]));
        keep_layouts(&mut new, &saved);
        assert_eq!((new[0].layout, new[0].columns.clone()), (Some(Layout::Tiles), None));
    }

    #[test]
    fn widths_read_as_columns_or_full_and_nothing_else() {
        let ok: Card = serde_json::from_value(json!({ "id": "a", "type": "stat", "w": "full", "h": 1 })).unwrap();
        assert_eq!(ok.w, Width::Full(Full::Full));
        assert!(serde_json::from_value::<Card>(json!({ "id": "a", "type": "stat", "w": "wide", "h": 1 })).is_err());
        assert!(serde_json::from_value::<Card>(json!({ "id": "a", "type": "stat", "w": -1, "h": 1 })).is_err());
        assert!(serde_json::from_value::<Card>(json!({ "id": "a", "type": "stat", "w": 1, "h": 300 })).is_err());
    }
}
