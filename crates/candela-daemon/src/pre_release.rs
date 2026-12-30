//! The order of two pre-release tags. The updater and Setup share this file, so both
//! say the same of which version is newer.

use std::cmp::Ordering as Order;

/// Two pre-release tags (`beta.2`, `rc.10`) in semver's order: part by part,
/// numbers as numbers and before words, words as text, and a tag that runs out
/// first before the longer one (`alpha` < `alpha.1`).
pub fn compare(a: &str, b: &str) -> Order {
    let number = |s: &str| {
        (!s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let (mut x, mut y) = (a.split('.'), b.split('.'));
    loop {
        let order = match (x.next(), y.next()) {
            (None, None) => return Order::Equal,
            (None, Some(_)) => return Order::Less,
            (Some(_), None) => return Order::Greater,
            (Some(p), Some(q)) => match (number(p), number(q)) {
                (Some(m), Some(n)) => m.cmp(&n),
                (Some(_), None) => Order::Less,
                (None, Some(_)) => Order::Greater,
                (None, None) => p.cmp(q),
            },
        };
        if order != Order::Equal {
            return order;
        }
    }
}
