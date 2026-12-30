//! Inboxes of `http_push` adapters, filled by `POST /api/adapters/{id}/push`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

/// Most pushed documents an inbox keeps before dropping the oldest.
pub const PUSH_INBOX_LIMIT: usize = 64;

/// Why a push was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushError {
    /// No loaded `http_push` adapter has this id (HTTP 404).
    NotFound,
    /// The adapter has a token and the push did not carry it (HTTP 403).
    BadToken,
}

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PushError::NotFound => "no push adapter with this id",
            PushError::BadToken => "missing or wrong token",
        })
    }
}

impl std::error::Error for PushError {}

/// Pushed documents waiting for one `http_push` adapter, oldest first.
pub type PushInbox = Arc<Mutex<VecDeque<serde_json::Value>>>;

/// One registered inbox and the token pushes to it must carry.
#[derive(Clone)]
struct Slot {
    inbox: PushInbox,
    token: Option<String>,
}

/// Delivers pushed JSON documents to `http_push` adapters.
#[derive(Clone, Default)]
pub struct PushRegistry {
    inboxes: Arc<Mutex<HashMap<String, Slot>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl PushRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Hands `body` to the push adapter `id`. If the adapter has a `token`, the push
    /// must carry it, either as `query_token` (from `?token=`) or as `auth.token` in
    /// the body (the Counter-Strike 2 / Dota 2 game-state-integration format).
    pub fn push(
        &self,
        id: &str,
        body: serde_json::Value,
        query_token: Option<&str>,
    ) -> Result<(), PushError> {
        let slot = lock(&self.inboxes)
            .get(id)
            .cloned()
            .ok_or(PushError::NotFound)?;
        if let Some(token) = &slot.token {
            let body_token = body.pointer("/auth/token").and_then(|t| t.as_str());
            let ok = [query_token, body_token]
                .into_iter()
                .flatten()
                .any(|given| same_token(given, token));
            if !ok {
                return Err(PushError::BadToken);
            }
        }
        let mut q = lock(&slot.inbox);
        while q.len() >= PUSH_INBOX_LIMIT {
            q.pop_front();
        }
        q.push_back(body);
        Ok(())
    }

    /// Removes every inbox.
    pub fn clear(&self) {
        lock(&self.inboxes).clear();
    }

    /// Removes the inbox of push adapter `id`, if there is one (its adapter was
    /// stopped).
    pub fn unregister(&self, id: &str) {
        lock(&self.inboxes).remove(id);
    }

    /// The token pushes to adapter `id` must carry, for showing on this PC (where
    /// the user puts it into the game's configuration).
    pub fn token(&self, id: &str) -> Option<String> {
        lock(&self.inboxes).get(id).and_then(|s| s.token.clone())
    }

    /// Creates (or replaces) the inbox of push adapter `id`. Pushes must carry
    /// `token` when it is set.
    pub fn register(&self, id: &str, token: Option<String>) -> PushInbox {
        let inbox = PushInbox::default();
        lock(&self.inboxes).insert(
            id.to_string(),
            Slot {
                inbox: Arc::clone(&inbox),
                token,
            },
        );
        inbox
    }

    /// Ids of the registered push adapters, sorted.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = lock(&self.inboxes).keys().cloned().collect();
        ids.sort();
        ids
    }
}

/// Compares tokens in time independent of where they differ.
fn same_token(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_ids_are_not_found() {
        let r = PushRegistry::new();
        assert_eq!(r.push("cs2", json!({}), None), Err(PushError::NotFound));
        r.register("cs2", None);
        r.clear();
        assert_eq!(r.push("cs2", json!({}), None), Err(PushError::NotFound));
        assert!(r.ids().is_empty());
    }

    #[test]
    fn without_a_token_anything_is_accepted() {
        let r = PushRegistry::new();
        let inbox = r.register("dota", None);
        assert_eq!(r.push("dota", json!({ "a": 1 }), None), Ok(()));
        assert_eq!(r.push("dota", json!({ "a": 2 }), Some("whatever")), Ok(()));
        assert_eq!(lock(&inbox).len(), 2);
    }

    #[test]
    fn tokens_come_from_the_query_or_the_body() {
        let r = PushRegistry::new();
        let inbox = r.register("cs2", Some("candela".into()));
        assert_eq!(r.push("cs2", json!({ "round": {} }), None), Err(PushError::BadToken));
        assert_eq!(r.push("cs2", json!({}), Some("wrong")), Err(PushError::BadToken));
        assert_eq!(r.push("cs2", json!({ "auth": { "token": "candel" } }), None), Err(PushError::BadToken));
        assert_eq!(r.push("cs2", json!({ "auth": { "token": 5 } }), None), Err(PushError::BadToken));
        assert_eq!(r.push("cs2", json!({}), Some("candela")), Ok(()));
        assert_eq!(r.push("cs2", json!({ "auth": { "token": "candela" } }), None), Ok(()));
        // A right token in the body wins over a wrong one in the query.
        assert_eq!(r.push("cs2", json!({ "auth": { "token": "candela" } }), Some("x")), Ok(()));
        assert_eq!(lock(&inbox).len(), 3);
    }

    #[test]
    fn full_inboxes_drop_the_oldest() {
        let r = PushRegistry::new();
        let inbox = r.register("g", None);
        for i in 0..(PUSH_INBOX_LIMIT + 5) {
            r.push("g", json!(i), None).unwrap();
        }
        let q = lock(&inbox);
        assert_eq!(q.len(), PUSH_INBOX_LIMIT);
        assert_eq!(q.front(), Some(&json!(5)));
        assert_eq!(q.back(), Some(&json!(PUSH_INBOX_LIMIT + 4)));
    }

    #[test]
    fn inboxes_can_be_removed_one_by_one() {
        let r = PushRegistry::new();
        r.register("a", Some("ta".into()));
        r.register("b", None);
        assert_eq!(r.token("a").as_deref(), Some("ta"));
        assert_eq!(r.token("b"), None);
        r.unregister("a");
        r.unregister("missing");
        assert_eq!(r.ids(), vec!["b"]);
        assert_eq!(r.push("a", json!({}), Some("ta")), Err(PushError::NotFound));
    }

    #[test]
    fn registering_again_replaces_the_inbox() {
        let r = PushRegistry::new();
        let old = r.register("g", Some("a".into()));
        let new = r.register("g", None);
        r.push("g", json!(1), None).unwrap();
        assert!(lock(&old).is_empty());
        assert_eq!(lock(&new).len(), 1);
        assert_eq!(r.ids(), vec!["g"]);
    }

    #[test]
    fn clones_share_inboxes() {
        let r = PushRegistry::new();
        let inbox = r.register("g", None);
        r.clone().push("g", json!(1), None).unwrap();
        assert_eq!(lock(&inbox).len(), 1);
    }

    #[test]
    fn token_comparison() {
        assert!(same_token("abc", "abc"));
        assert!(!same_token("abc", "abd"));
        assert!(!same_token("abc", "abcd"));
        assert!(!same_token("", "a"));
        assert!(same_token("", ""));
    }
}
