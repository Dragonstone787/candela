//! The messages Fallout 4 sends the Pip-Boy app of a phone, read from published
//! descriptions of them (<https://github.com/NimVek/pipboy>, `PROTOCOL.md`).
//!
//! The game answers on TCP port 27000 when "Pip-Boy App Enabled" is on. A message is a
//! length, a channel and so many bytes, all numbers with the low byte first. On the
//! channel for data the game first sends everything the Pip-Boy knows, then what
//! changes: entries with a number each, of which lists and objects name others.
//! [`Database`] keeps them and makes a JSON document of the few parts that say how the
//! player is, not of the inventory, the map and the quests.

use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};

/// The game's port.
pub(crate) const PORT: u16 = 27000;
/// Longest message accepted. A long game's whole database is a few MB.
pub(crate) const MAX_MESSAGE: usize = 32 << 20;
/// Most bytes of values, names and lists kept; more than that is no Pip-Boy.
const MAX_KEPT: usize = 128 << 20;
/// Longest text or name in a message.
const MAX_TEXT: usize = 64 << 10;
/// The parts of the database documents have.
const PARTS: &[&str] = &["PlayerInfo", "Status", "Stats"];
/// How deep documents go below a part, and how many values they have in all: entries
/// may name each other in circles and many times over.
const DEPTH: usize = 3;
const MAX_VALUES: usize = 4096;
/// Longest text in a document.
const MAX_SHOWN: usize = 200;

/// A message from the game.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Message<'a> {
    /// Sent every second when there is nothing else.
    KeepAlive,
    Accepted,
    /// Another app is connected: the game talks to one at a time.
    Refused,
    /// Entries of the database.
    Data(&'a [u8]),
    /// The local map, answers to commands and channels nobody knows.
    Other,
}

/// What an app sends every second, and answers a [`Message::KeepAlive`] with.
pub(crate) const KEEP_ALIVE: [u8; 5] = [0; 5];

/// The first message in `bytes` and its length, `None` while its end is missing.
pub(crate) fn message(bytes: &[u8]) -> Result<Option<(Message<'_>, usize)>, String> {
    let Some((head, rest)) = bytes.split_at_checked(5) else { return Ok(None) };
    let size = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if size > MAX_MESSAGE {
        return Err(format!("a message of {size} bytes isn't Fallout 4's"));
    }
    let Some(content) = rest.get(..size) else { return Ok(None) };
    let message = match head[4] {
        0 => Message::KeepAlive,
        1 => Message::Accepted,
        2 => Message::Refused,
        3 => Message::Data(content),
        _ => Message::Other,
    };
    Ok(Some((message, 5 + size)))
}

/// One entry of the game's database.
#[derive(Debug)]
enum Entry {
    Value(Value),
    List(Vec<u32>),
    Object(Fields),
}

impl Entry {
    /// About how many bytes it takes to keep.
    fn size(&self) -> usize {
        64 + match self {
            Entry::Value(Value::String(s)) => s.len(),
            Entry::Value(_) => 0,
            Entry::List(ids) => ids.len() * 4,
            Entry::Object(fields) => fields.size,
        }
    }
}

/// An object's fields. The game changes them one at a time, so a change costs no more
/// than itself, however many there are.
#[derive(Debug, Default)]
struct Fields {
    ids: HashMap<String, u32>,
    /// The same the other way round: the game takes fields away by number.
    names: BTreeSet<(u32, String)>,
    /// About how many bytes they take to keep.
    size: usize,
}

impl Fields {
    /// What keeping a field called `name` takes, twice the name and what goes with it.
    const fn cost(name: &str) -> usize {
        2 * name.len() + 128
    }

    fn put(&mut self, name: String, id: u32) {
        match self.ids.insert(name.clone(), id) {
            Some(old) => {
                self.names.remove(&(old, name.clone()));
            }
            None => self.size += Self::cost(&name),
        }
        self.names.insert((id, name));
    }

    /// Takes away the fields that name entry `id`.
    fn take(&mut self, id: u32) {
        while let Some(field) = self.names.range((id, String::new())..).next().filter(|(of, _)| *of == id).cloned() {
            self.names.remove(&field);
            self.ids.remove(&field.1);
            self.size -= Self::cost(&field.1);
        }
    }
}

/// What the game has told, by number. The root is number 0.
#[derive(Debug, Default)]
pub(crate) struct Database {
    entries: HashMap<u32, Entry>,
    /// [`Entry::size`] of all of them.
    size: usize,
}

impl Database {
    /// Takes in the entries of one message.
    pub(crate) fn update(&mut self, data: &[u8]) -> Result<(), String> {
        let mut r = Reader(data);
        while !r.0.is_empty() {
            self.entry(&mut r).ok_or("a message ends in the middle of a value")??;
            if self.size > MAX_KEPT {
                return Err("more data than Fallout 4 has".into());
            }
        }
        Ok(())
    }

    fn entry(&mut self, r: &mut Reader<'_>) -> Option<Result<(), String>> {
        let kind = r.u8()?;
        let id = r.u32()?;
        // One entry's old value makes room for its new one.
        let old = self.entries.remove(&id);
        self.size -= old.as_ref().map_or(0, Entry::size);
        let entry = match kind {
            0 => Entry::Value(Value::Bool(r.u8()? != 0)),
            1 => Entry::Value(Value::from(r.u8()? as i8)),
            2 => Entry::Value(Value::from(r.u8()?)),
            3 => Entry::Value(Value::from(r.u32()? as i32)),
            4 => Entry::Value(Value::from(r.u32()?)),
            // One that isn't a number is null.
            5 => Entry::Value(Value::from(f32::from_bits(r.u32()?))),
            6 => Entry::Value(Value::from(r.text()?)),
            7 => {
                let count = r.u16()?;
                Entry::List((0..count).map(|_| r.u32()).collect::<Option<_>>()?)
            }
            8 => {
                let mut fields = match old {
                    Some(Entry::Object(fields)) => fields,
                    _ => Fields::default(),
                };
                let added = r.u16()?;
                let added: Vec<(u32, String)> = (0..added).map(|_| Some((r.u32()?, r.text()?))).collect::<Option<_>>()?;
                let removed = r.u16()?;
                for _ in 0..removed {
                    fields.take(r.u32()?);
                }
                for (id, name) in added {
                    fields.put(name, id);
                }
                Entry::Object(fields)
            }
            kind => return Some(Err(format!("a value of a kind nobody knows ({kind})"))),
        };
        self.size += entry.size();
        self.entries.insert(id, entry);
        Some(Ok(()))
    }

    /// The parts of the database about the player, as JSON.
    pub(crate) fn document(&self) -> Value {
        let mut out = Map::new();
        let mut left = MAX_VALUES;
        if let Some(Entry::Object(root)) = self.entries.get(&0) {
            for name in PARTS {
                if let Some(id) = root.ids.get(*name) {
                    out.insert(name.to_string(), self.json(*id, DEPTH, &mut left));
                }
            }
        }
        Value::Object(out)
    }

    /// Entry `id` with what it names, `depth` deep and as long as values are `left`.
    fn json(&self, id: u32, depth: usize, left: &mut usize) -> Value {
        *left = left.saturating_sub(1);
        match self.entries.get(&id) {
            Some(Entry::Value(Value::String(s))) => Value::from(crate::json::truncate(s, MAX_SHOWN)),
            Some(Entry::Value(v)) => v.clone(),
            Some(Entry::List(ids)) if depth > 0 => {
                let mut list = Vec::new();
                for i in ids {
                    if *left == 0 {
                        break;
                    }
                    list.push(self.json(*i, depth - 1, left));
                }
                Value::Array(list)
            }
            Some(Entry::Object(fields)) if depth > 0 => {
                let mut object = Map::new();
                for (name, i) in &fields.ids {
                    if *left == 0 {
                        break;
                    }
                    if name.len() > MAX_SHOWN {
                        *left -= 1;
                        continue;
                    }
                    object.insert(name.clone(), self.json(*i, depth - 1, left));
                }
                Value::Object(object)
            }
            _ => Value::Null,
        }
    }
}

/// Takes values off the front of a message.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes().map(|[b]| b)
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    /// Text up to its NUL byte; one longer than [`MAX_TEXT`] counts as cut off.
    fn text(&mut self) -> Option<String> {
        let end = self.0.iter().take(MAX_TEXT).position(|b| *b == 0)?;
        let text = String::from_utf8_lossy(&self.0[..end]).into_owned();
        self.0 = &self.0[end + 1..];
        Some(text)
    }
}

/// Tests only: what the game sends.
#[cfg(test)]
pub(crate) mod made {
    use serde_json::Value;

    pub(crate) fn message(channel: u8, content: &[u8]) -> Vec<u8> {
        [&(content.len() as u32).to_le_bytes()[..], &[channel], content].concat()
    }

    /// The entries of `v`, its root with number `id`; numbers count up from `next`.
    pub(crate) fn entries(v: &Value, id: u32, next: &mut u32, out: &mut Vec<u8>) {
        let head = |kind: u8| [&[kind][..], &id.to_le_bytes()].concat();
        let mut child = |v: &Value, out: &mut Vec<u8>| {
            *next += 1;
            let id = *next;
            entries(v, id, next, out);
            id
        };
        match v {
            Value::Bool(b) => out.extend([head(0), vec![u8::from(*b)]].concat()),
            Value::Number(n) if n.is_i64() => out.extend([head(3), (n.as_i64().unwrap() as i32).to_le_bytes().to_vec()].concat()),
            Value::Number(n) => out.extend([head(5), (n.as_f64().unwrap() as f32).to_le_bytes().to_vec()].concat()),
            Value::String(s) => out.extend([head(6), s.as_bytes().to_vec(), vec![0]].concat()),
            Value::Array(items) => {
                let ids: Vec<u8> = items.iter().flat_map(|v| child(v, out).to_le_bytes()).collect();
                out.extend([head(7), (items.len() as u16).to_le_bytes().to_vec(), ids].concat());
            }
            Value::Object(fields) => {
                let ids: Vec<u8> = fields.iter().flat_map(|(k, v)| [&child(v, out).to_le_bytes()[..], k.as_bytes(), &[0]].concat()).collect();
                out.extend([head(8), (fields.len() as u16).to_le_bytes().to_vec(), ids, vec![0, 0]].concat());
            }
            Value::Null => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_first_message_and_what_changes() {
        let all = json!({ "Inventory": { "Version": 3 }, "PlayerInfo": { "CurrHP": 115.0, "PlayerName": "Nora" },
                          "Status": { "IsPlayerDead": false, "EffectColor": [0.5, 1.0, 0.25] } });
        let mut data = Vec::new();
        entries_from(&all, &mut data);
        let mut db = Database::default();
        db.update(&data).unwrap();
        let doc = db.document();
        assert_eq!(doc, json!({ "PlayerInfo": all["PlayerInfo"], "Status": all["Status"] }), "nothing of the inventory");
        // One value changes; its number is the one the first message gave it.
        let named = |db: &Database, id: u32, name: &str| match &db.entries[&id] {
            Entry::Object(fields) => fields.ids[name],
            _ => panic!("{id} is no object"),
        };
        let status = named(&db, 0, "Status");
        let id = named(&db, named(&db, 0, "PlayerInfo"), "CurrHP");
        db.update(&[&[5u8][..], &id.to_le_bytes(), &40.5f32.to_le_bytes()].concat()).unwrap();
        assert_eq!(db.document()["PlayerInfo"]["CurrHP"], 40.5);
        // An object loses a field and gets another.
        let root = |added: &[u8], removed: &[u8]| [&[8u8][..], &0u32.to_le_bytes(), added, removed].concat();
        db.update(&root(&[&[1, 0][..], &id.to_le_bytes(), b"Stats\0"].concat(), &[&[1, 0][..], &status.to_le_bytes()].concat())).unwrap();
        assert_eq!(db.document(), json!({ "PlayerInfo": { "CurrHP": 40.5, "PlayerName": "Nora" }, "Stats": 40.5 }));
    }

    fn entries_from(v: &Value, out: &mut Vec<u8>) {
        made::entries(v, 0, &mut 0, out);
    }

    #[test]
    fn a_document_stays_small_whatever_names_what() {
        // A list of itself, a thousand times over, three deep.
        let list = |id: u32, of: u32| [&[7u8][..], &id.to_le_bytes(), &1000u16.to_le_bytes(), &of.to_le_bytes().repeat(1000)].concat();
        let root = [&[8u8, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0][..], b"Stats\0", &[0, 0]].concat();
        let mut db = Database::default();
        db.update(&[root, list(1, 1)].concat()).unwrap();
        fn count(v: &Value) -> usize {
            1 + v.as_array().map_or(0, |a| a.iter().map(count).sum())
        }
        assert!(count(&db.document()["Stats"]) <= MAX_VALUES);
        // The same entry again and again takes no more room; many big ones end it.
        let size = db.size;
        db.update(&list(1, 1).repeat(100)).unwrap();
        assert_eq!(db.size, size);
        let text = [&vec![b'x'; MAX_TEXT - 1][..], &[0]].concat();
        let texts: Vec<u8> = (0..500u32).flat_map(|i| [&[6u8][..], &i.to_le_bytes(), &text].concat()).collect();
        let mut db = Database::default();
        db.update(&texts).unwrap();
        assert!((0..5).any(|n| {
            let more: Vec<u8> = (0..500u32).flat_map(|i| [&[6u8][..], &(n * 500 + i + 500).to_le_bytes(), &text].concat()).collect();
            db.update(&more).is_err()
        }));
        assert!(db.size <= MAX_KEPT + MAX_TEXT + 64);
        assert!(Database::default().update(&[&[6u8, 0, 0, 0, 0][..], &vec![b'x'; MAX_TEXT], &[0]].concat()).is_err(), "a text too long");
    }

    #[test]
    fn a_change_costs_no_more_than_itself() {
        // An object with 60,000 fields, then 50,000 changes of one field each: looking
        // at all of them every time would take a minute.
        let field = |id: u32, name: &str| [&id.to_le_bytes()[..], name.as_bytes(), &[0]].concat();
        let object = |added: &[Vec<u8>], removed: &[u32]| {
            let removed_ids: Vec<u8> = removed.iter().flat_map(|id| id.to_le_bytes()).collect();
            [&[8u8, 9, 0, 0, 0][..], &(added.len() as u16).to_le_bytes(), &added.concat(), &(removed.len() as u16).to_le_bytes(), &removed_ids].concat()
        };
        let mut db = Database::default();
        db.update(&object(&(0..60_000).map(|i| field(i, &format!("f{i}"))).collect::<Vec<_>>(), &[])).unwrap();
        let size = db.size;
        let start = std::time::Instant::now();
        db.update(&object(&[field(70_000, "x")], &[70_000]).repeat(50_000)).unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
        assert_eq!(db.size, size + Fields::cost("x"));
        // Two names of one entry go together, a name that moves to another entry stays.
        db.update(&object(&[field(70_000, "y"), field(1, "x")], &[])).unwrap();
        db.update(&object(&[], &[70_000])).unwrap();
        let Entry::Object(fields) = &db.entries[&9] else { panic!() };
        assert_eq!((fields.ids.get("x"), fields.ids.get("y"), fields.ids.len(), fields.names.len()), (Some(&1), None, 60_001, 60_001));
        db.update(&object(&[], &(0..60_000).collect::<Vec<_>>())).unwrap();
        assert_eq!(db.size, 64);
    }

    #[test]
    fn messages_come_in_pieces() {
        let bytes = [made::message(1, b"{}"), made::message(3, &[1, 2, 3]), made::message(0, b"")].concat();
        assert_eq!(message(&bytes[..4]), Ok(None));
        assert_eq!(message(&bytes[..6]), Ok(None));
        assert_eq!(message(&bytes), Ok(Some((Message::Accepted, 7))));
        assert_eq!(message(&bytes[7..]), Ok(Some((Message::Data(&[1, 2, 3]), 8))));
        assert_eq!(message(&bytes[15..]), Ok(Some((Message::KeepAlive, 5))));
        assert_eq!(message(&made::message(2, b"")), Ok(Some((Message::Refused, 5))));
        assert!(message(&[255; 9]).is_err());
    }

    #[test]
    fn a_circle_ends_and_nonsense_is_refused() {
        let mut db = Database::default();
        // The root is its own status.
        db.update(&[&[8u8, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0][..], b"Status\0", &[0, 0]].concat()).unwrap();
        assert!(db.document()["Status"]["Status"].is_object());
        assert!(db.update(&[5, 0, 0, 0, 0, 1]).unwrap_err().contains("in the middle"));
        assert!(db.update(&[9, 0, 0, 0, 0, 1]).unwrap_err().contains("nobody knows (9)"));
        assert!(db.update(&[7, 0, 0, 0, 0, 255, 255, 1]).is_err());
    }

    proptest::proptest! {
        #[test]
        fn any_bytes_are_harmless(data in proptest::collection::vec(proptest::num::u8::ANY, 0..300)) {
            let mut db = Database::default();
            let _ = db.update(&data);
            let _ = (db.document(), message(&data));
        }
    }
}
