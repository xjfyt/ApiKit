//! Resolve exactly one JSON subtree on demand. Never round-trip a value via
//! serde_json::Value: that would rewrite escapes, large integers and exponents.
use super::Document;
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::fmt;

enum Segment {
    Key(String),
    Index(usize),
}

// Walk the indented pretty output backwards once. This also works for fields
// whose keys exceeded the path index budget. Only ancestors allocate keys.
fn ancestry(doc: &Document, mut row: usize) -> Option<Vec<Segment>> {
    let mut path = Vec::new();
    let mut indent = doc
        .line_text(row)?
        .bytes()
        .take_while(|b| *b == b' ')
        .count();
    let mut preceding = 0;
    for i in (0..row).rev() {
        let line = doc.line_text(i)?;
        let token = line.trim_start();
        let spaces = line.len() - token.len();
        if spaces == indent && !token.starts_with(['}', ']']) {
            preceding += 1;
        } else if spaces < indent {
            let segment = if token.ends_with('[') {
                Segment::Index(preceding)
            } else if token.ends_with('{') {
                let mut key = serde_json::Deserializer::from_str(doc.line_text(row)?.trim_start())
                    .into_iter::<String>();
                Segment::Key(key.next()?.ok()?)
            } else {
                return None;
            };
            path.push(segment);
            row = i;
            indent = spaces;
            preceding = 0;
        }
    }
    (row == 0).then_some(path)
}

struct Lookup<'a>(&'a [Segment]);

impl<'de> DeserializeSeed<'de> for Lookup<'_> {
    type Value = Option<&'de RawValue>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        match self.0.last() {
            None => <&RawValue>::deserialize(deserializer).map(Some),
            Some(Segment::Key(_)) => deserializer.deserialize_map(self),
            Some(Segment::Index(_)) => deserializer.deserialize_seq(self),
        }
    }
}

impl<'de> Visitor<'de> for Lookup<'_> {
    type Value = Option<&'de RawValue>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a matching JSON object or array")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let Some((Segment::Key(target), rest)) = self.0.split_last() else {
            return Ok(None);
        };
        let mut hit = None;
        while let Some(key) = map.next_key::<String>()? {
            if key == *target {
                hit = map.next_value_seed(Lookup(rest))?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(hit)
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        let Some((Segment::Index(n), rest)) = self.0.split_last() else {
            return Ok(None);
        };
        for _ in 0..*n {
            if seq.next_element::<IgnoredAny>()?.is_none() {
                return Ok(None);
            }
        }
        let hit = seq.next_element_seed(Lookup(rest))?.flatten();
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(hit)
    }
}

pub(super) fn get<'a>(doc: &Document, line: usize, body: &'a str) -> Option<&'a str> {
    doc.value(line)?;
    let path = ancestry(doc, line)?;
    let mut deserializer = serde_json::Deserializer::from_str(body);
    let value = Lookup(&path).deserialize(&mut deserializer).ok()??;
    deserializer.end().ok()?;
    Some(value.get())
}
