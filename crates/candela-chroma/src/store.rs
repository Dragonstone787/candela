//! The effects games keep for `SetEffect`, under the ids the library hands out.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::effects::Effect;
use crate::razer::Guid;

/// Most effects kept: past it the oldest go, so a game that never deletes its effects
/// can't grow the store without bound (65536 keyboard frames are about 30 MB).
pub(crate) const CAPACITY: usize = 65536;

/// The last 8 bytes of every effect id; the first 8 count up from 1, so ids are
/// unique in the process and never the null GUID.
const TAG: [u8; 8] = *b"CdChroma";

pub(crate) struct Store {
    /// By number, so the first is the oldest.
    effects: BTreeMap<u64, Effect>,
    next: u64,
    capacity: usize,
}

impl Store {
    pub(crate) const fn new(capacity: usize) -> Self {
        Store { effects: BTreeMap::new(), next: 1, capacity }
    }

    /// Keeps `effect` and returns its new id.
    pub(crate) fn insert(&mut self, effect: Effect) -> Guid {
        let n = self.next;
        self.next += 1;
        self.effects.insert(n, effect);
        while self.effects.len() > self.capacity {
            self.effects.pop_first();
        }
        Guid { data1: n as u32, data2: (n >> 32) as u16, data3: (n >> 48) as u16, data4: TAG }
    }

    pub(crate) fn get(&self, id: &Guid) -> Option<&Effect> {
        self.effects.get(&number(id)?)
    }

    /// Whether there was an effect with this id.
    pub(crate) fn remove(&mut self, id: &Guid) -> bool {
        number(id).and_then(|n| self.effects.remove(&n)).is_some()
    }

    pub(crate) fn clear(&mut self) {
        self.effects.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.effects.len()
    }
}

/// The number in an id the library handed out.
fn number(id: &Guid) -> Option<u64> {
    (id.data4 == TAG).then(|| u64::from(id.data1) | (u64::from(id.data2) << 32) | (u64::from(id.data3) << 48))
}

static STORE: Mutex<Store> = Mutex::new(Store::new(CAPACITY));

/// The process's store. A panic while it was held (it shouldn't happen) leaves it
/// usable: every change keeps it consistent.
pub(crate) fn store() -> MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(PoisonError::into_inner)
}
