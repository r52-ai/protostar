// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ids: a type prefix and six hex digits, such as `n_7f3a9c` (ADR 0007).
//!
//! Ids are unique within a comp, never change and are never reused. The comp
//! hands them out through [`IdGen`], which remembers every id it has seen.

use std::collections::HashSet;
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What an id names. The order is the order of the prefixes, so ids sort as
/// their text does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IdKind {
    Backdrop,
    Group,
    Key,
    Node,
}

impl IdKind {
    pub fn prefix(self) -> char {
        match self {
            IdKind::Backdrop => 'b',
            IdKind::Group => 'g',
            IdKind::Key => 'k',
            IdKind::Node => 'n',
        }
    }

    fn from_prefix(c: char) -> Option<Self> {
        match c {
            'b' => Some(IdKind::Backdrop),
            'g' => Some(IdKind::Group),
            'k' => Some(IdKind::Key),
            'n' => Some(IdKind::Node),
            _ => None,
        }
    }

    pub fn noun(self) -> &'static str {
        match self {
            IdKind::Backdrop => "backdrop",
            IdKind::Group => "group",
            IdKind::Key => "key",
            IdKind::Node => "node",
        }
    }
}

/// The largest number six hex digits hold.
const MAX: u32 = 0xff_ffff;

/// An id, such as `n_7f3a9c`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id {
    kind: IdKind,
    n: u32,
}

impl Id {
    /// The id of `kind` with the number `n`, which must fit in six hex digits.
    pub fn new(kind: IdKind, n: u32) -> Option<Self> {
        (n <= MAX).then_some(Self { kind, n })
    }

    pub fn kind(self) -> IdKind {
        self.kind
    }

    /// Whether this id names something that sits in a graph's `nodes`: a
    /// node or a group.
    pub fn is_node_like(self) -> bool {
        matches!(self.kind, IdKind::Node | IdKind::Group)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{:06x}", self.kind.prefix(), self.n)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Id {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("{s:?} is not an id: an id is a letter, `_` and six hex digits, such as n_7f3a9c");
        let mut chars = s.chars();
        let kind = chars.next().and_then(IdKind::from_prefix).ok_or_else(bad)?;
        let hex = chars.as_str().strip_prefix('_').ok_or_else(bad)?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(bad());
        }
        let n = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
        Ok(Self { kind, n })
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl schemars::JsonSchema for Id {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Id".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[bgkn]_[0-9a-f]{6}$",
            "description": "An id: n_ node, g_ group, b_ backdrop or k_ key, and six hex digits."
        })
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Hands out new ids for one comp, never one it has seen before.
///
/// It remembers the ids in the comp when it was opened and every id given out
/// or retired since, for the life of the session. Ids are random, so after a
/// reopen a retired id could in principle come back; with 16.7 million ids
/// of each kind that is vanishingly rare, and nothing outside the comp file
/// and its journal refers to ids.
#[derive(Clone, Debug)]
pub struct IdGen {
    seen: HashSet<Id>,
    state: u64,
}

impl IdGen {
    /// A generator seeded from the operating system's randomness.
    pub fn new() -> Self {
        Self::with_seed(RandomState::new().hash_one(0x5eed_u64))
    }

    /// A generator that gives the same ids every run, for tests.
    pub fn with_seed(seed: u64) -> Self {
        Self { seen: HashSet::new(), state: seed }
    }

    /// Starts a new sequence of ids, still never giving out one already seen.
    /// A copy of a comp (a change set's staged copy) reseeds, so it and the
    /// comp don't give out the same new ids. `None` seeds from the operating
    /// system's randomness.
    pub fn reseed(&mut self, seed: Option<u64>) {
        self.state = seed.unwrap_or_else(|| RandomState::new().hash_one(0x5eed_u64));
    }

    /// Records an id as used, so it is never given out.
    pub fn mark(&mut self, id: Id) {
        self.seen.insert(id);
    }

    pub fn has_seen(&self, id: Id) -> bool {
        self.seen.contains(&id)
    }

    /// A new id of `kind`.
    pub fn next(&mut self, kind: IdKind) -> Id {
        loop {
            let n = (self.split_mix() >> 40) as u32 & MAX;
            let id = Id { kind, n };
            if self.seen.insert(id) {
                return id;
            }
        }
    }

    /// SplitMix64: small, fast and well mixed; ids need no more.
    fn split_mix(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

impl Default for IdGen {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_print_and_parse() {
        let id: Id = "n_7f3a9c".parse().unwrap();
        assert_eq!(id.kind(), IdKind::Node);
        assert_eq!(id.to_string(), "n_7f3a9c");
        assert_eq!(Id::new(IdKind::Key, 0x02b1d4).unwrap().to_string(), "k_02b1d4");
    }

    #[test]
    fn bad_ids_are_refused() {
        for s in ["", "n", "n_", "n_7f3a9", "n_7f3a9c0", "x_7f3a9c", "n-7f3a9c", "n_7F3A9C", "n_7f3a9g"] {
            assert!(s.parse::<Id>().is_err(), "{s:?} parsed");
        }
    }

    #[test]
    fn ids_sort_as_their_text() {
        let mut ids: Vec<Id> =
            ["n_000001", "b_ffffff", "k_000000", "g_123456", "n_000000"].iter().map(|s| s.parse().unwrap()).collect();
        ids.sort();
        let text: Vec<String> = ids.iter().map(Id::to_string).collect();
        let mut sorted = text.clone();
        sorted.sort();
        assert_eq!(text, sorted);
    }

    #[test]
    fn the_generator_never_repeats_and_skips_seen_ids() {
        let mut a = IdGen::with_seed(7);
        let first = a.next(IdKind::Node);
        let mut b = IdGen::with_seed(7);
        b.mark(first);
        assert_ne!(b.next(IdKind::Node), first);
        let mut all = HashSet::new();
        for _ in 0..10_000 {
            assert!(all.insert(a.next(IdKind::Key)));
        }
    }
}
