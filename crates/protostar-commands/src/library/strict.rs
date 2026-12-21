// SPDX-License-Identifier: MIT OR Apache-2.0
//! JSON from a file anyone may have written: read whole or not at all, with
//! no key given twice and no deeper than [`DEEPEST`].

use std::fmt;

use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value as Json};

/// How many objects and lists may be inside one another.
pub const DEEPEST: usize = 24;

/// Reads one JSON value from `text`.
///
/// # Errors
/// What is wrong with it, and at which line.
pub fn read(text: &str) -> Result<Json, String> {
    let mut d = serde_json::Deserializer::from_str(text);
    let v = Strict { depth: 0 }.deserialize(&mut d).map_err(|e| e.to_string())?;
    d.end().map_err(|e| e.to_string())?;
    Ok(v)
}

struct Strict {
    depth: usize,
}

impl Strict {
    fn deeper<E: Error>(&self) -> Result<usize, E> {
        if self.depth >= DEEPEST {
            return Err(E::custom(format!("it goes deeper than {DEEPEST} levels")));
        }
        Ok(self.depth + 1)
    }
}

impl<'de> DeserializeSeed<'de> for Strict {
    type Value = Json;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
        Ok(Json::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
        Ok(Json::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
        Ok(Json::Number(v.into()))
    }

    fn visit_f64<E: Error>(self, v: f64) -> Result<Json, E> {
        Number::from_f64(v).map(Json::Number).ok_or_else(|| E::custom("a number isn't finite"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Json, E> {
        Ok(Json::String(v.to_owned()))
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let depth = self.deeper()?;
        let mut out = Vec::new();
        while let Some(v) = seq.next_element_seed(Strict { depth })? {
            out.push(v);
        }
        Ok(Json::Array(out))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let depth = self.deeper()?;
        let mut out = Map::new();
        while let Some(k) = map.next_key::<String>()? {
            if out.contains_key(&k) {
                return Err(A::Error::custom(format!("{k:?} is given twice")));
            }
            let v = map.next_value_seed(Strict { depth })?;
            out.insert(k, v);
        }
        Ok(Json::Object(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_what_serde_json_reads_but_not_twice_or_too_deep() {
        let text = r#"{"a": [1, -2, 3.5, true, null, "x"], "b": {"a": 1}}"#;
        assert_eq!(read(text).unwrap(), serde_json::from_str::<Json>(text).unwrap());
        assert!(read(r#"{"a": 1, "b": {"c": 1, "c": 2}}"#).unwrap_err().contains("\"c\" is given twice"));
        assert!(read("{} {}").is_err() && read("{").is_err() && read("[1e999]").is_err() && read("[NaN]").is_err());
        let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(read(&nest(DEEPEST)).is_ok());
        assert!(read(&nest(DEEPEST + 1)).unwrap_err().contains("deeper"));
        // Far deeper is refused as early, and not by running out of stack.
        assert!(read(&nest(100_000)).is_err());
    }
}
