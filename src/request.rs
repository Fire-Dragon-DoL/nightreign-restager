//! `next_seed.json` / `last_seed.json` file contract.
//!
//! The only accepted shape is a JSON object with a string `seedFinderID`.
//! Anything else (missing file, numbers, null, duplicates, bad JSON, unknown ID)
//! means "no override" for that departure.

use serde::de::{self, Deserializer, IgnoredAny, MapAccess, Visitor};
use std::fmt;

/// Upper bound on the size of `next_seed.json`.
pub const MAX_INPUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    TooLarge(usize),
    NotUtf8,
    Json(String),
    NotAnObject,
    MissingKey,
    DuplicateKey,
    NotAString,
    Empty,
    UnknownId(String),
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rejection::TooLarge(n) => write!(f, "file is {n} bytes (limit {MAX_INPUT_BYTES})"),
            Rejection::NotUtf8 => write!(f, "file is not UTF-8"),
            Rejection::Json(e) => write!(f, "invalid JSON: {e}"),
            Rejection::NotAnObject => write!(f, "root is not a JSON object"),
            Rejection::MissingKey => write!(f, "\"seedFinderID\" is missing"),
            Rejection::DuplicateKey => write!(f, "\"seedFinderID\" appears more than once"),
            Rejection::NotAString => write!(f, "\"seedFinderID\" must be a string such as \"000\""),
            Rejection::Empty => write!(f, "\"seedFinderID\" is empty"),
            Rejection::UnknownId(id) => write!(f, "\"{id}\" is not a known seed finder ID"),
        }
    }
}

/// Raw shape check, before catalogue membership.
#[derive(Debug, PartialEq, Eq)]
enum Field {
    Missing,
    Duplicate,
    NotString,
    Value(String),
}

struct Root(Field);

impl<'de> de::Deserialize<'de> for Root {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Root;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Root, A::Error> {
                let mut field = Field::Missing;
                while let Some(k) = m.next_key::<String>()? {
                    if k != "seedFinderID" {
                        m.next_value::<IgnoredAny>()?;
                        continue;
                    }
                    let v: serde_json::Value = m.next_value()?;
                    field = match (field, v) {
                        (Field::Missing, serde_json::Value::String(s)) => Field::Value(s),
                        (Field::Missing, _) => Field::NotString,
                        _ => Field::Duplicate,
                    };
                }
                Ok(Root(field))
            }
        }
        d.deserialize_map(V)
    }
}

/// Parse the bytes of `next_seed.json`. `known` decides catalogue membership.
pub fn parse(bytes: &[u8], known: impl Fn(&str) -> bool) -> Result<String, Rejection> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(Rejection::TooLarge(bytes.len()));
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| Rejection::NotUtf8)?;
    let trimmed = text.trim_start();
    if !trimmed.starts_with('{') {
        // Distinguish "valid JSON but not an object" from garbage.
        return match serde_json::from_str::<serde_json::Value>(text) {
            Ok(_) => Err(Rejection::NotAnObject),
            Err(e) => Err(Rejection::Json(e.to_string())),
        };
    }
    let Root(field) =
        serde_json::from_str::<Root>(text).map_err(|e| Rejection::Json(e.to_string()))?;
    match field {
        Field::Missing => Err(Rejection::MissingKey),
        Field::Duplicate => Err(Rejection::DuplicateKey),
        Field::NotString => Err(Rejection::NotAString),
        Field::Value(s) if s.is_empty() => Err(Rejection::Empty),
        Field::Value(s) if !known(&s) => Err(Rejection::UnknownId(s)),
        Field::Value(s) => Ok(s),
    }
}

/// The output document, byte for byte.
pub fn render(id: &str) -> String {
    let mut s = serde_json::json!({ "seedFinderID": id }).to_string();
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(s: &str) -> bool {
        matches!(s, "000" | "1199" | "042")
    }
    fn p(s: &str) -> Result<String, Rejection> {
        parse(s.as_bytes(), known)
    }

    #[test]
    fn accepts_canonical_ids() {
        assert_eq!(p(r#"{"seedFinderID": "000"}"#), Ok("000".into()));
        assert_eq!(p(r#"{"seedFinderID":"1199"}"#), Ok("1199".into()));
        assert_eq!(
            p("\n\t { \"seedFinderID\" : \"042\" } \r\n"),
            Ok("042".into())
        );
    }

    #[test]
    fn accepts_bom_and_ignores_unknown_fields() {
        let mut b = b"\xEF\xBB\xBF".to_vec();
        b.extend_from_slice(br#"{"note":[1,{"x":null}],"seedFinderID":"000","v":2}"#);
        assert_eq!(parse(&b, known), Ok("000".into()));
    }

    #[test]
    fn rejects_wrong_types() {
        assert_eq!(p(r#"{"seedFinderID": 0}"#), Err(Rejection::NotAString));
        assert_eq!(p(r#"{"seedFinderID": null}"#), Err(Rejection::NotAString));
        assert_eq!(
            p(r#"{"seedFinderID": ["000"]}"#),
            Err(Rejection::NotAString)
        );
        assert_eq!(p(r#"{"seedFinderID": true}"#), Err(Rejection::NotAString));
        assert_eq!(p(r#"["000"]"#), Err(Rejection::NotAnObject));
        assert_eq!(p("null"), Err(Rejection::NotAnObject));
        assert_eq!(p(r#""000""#), Err(Rejection::NotAnObject));
    }

    #[test]
    fn rejects_missing_empty_unknown_and_altered_ids() {
        assert_eq!(p("{}"), Err(Rejection::MissingKey));
        assert_eq!(p(r#"{"seedfinderid":"000"}"#), Err(Rejection::MissingKey));
        assert_eq!(p(r#"{"seedFinderID":""}"#), Err(Rejection::Empty));
        assert_eq!(
            p(r#"{"seedFinderID":"0"}"#),
            Err(Rejection::UnknownId("0".into()))
        );
        assert_eq!(
            p(r#"{"seedFinderID":"00"}"#),
            Err(Rejection::UnknownId("00".into()))
        );
        assert_eq!(
            p(r#"{"seedFinderID":" 000"}"#),
            Err(Rejection::UnknownId(" 000".into()))
        );
        assert_eq!(
            p(r#"{"seedFinderID":"0000"}"#),
            Err(Rejection::UnknownId("0000".into()))
        );
    }

    #[test]
    fn rejects_duplicates_even_if_equal() {
        assert_eq!(
            p(r#"{"seedFinderID":"000","seedFinderID":"000"}"#),
            Err(Rejection::DuplicateKey)
        );
        assert_eq!(
            p(r#"{"seedFinderID":1,"seedFinderID":"000"}"#),
            Err(Rejection::DuplicateKey)
        );
    }

    #[test]
    fn rejects_bad_json_and_oversize() {
        assert!(matches!(p(""), Err(Rejection::Json(_))));
        assert!(matches!(p("{"), Err(Rejection::Json(_))));
        assert!(matches!(
            p(r#"{"seedFinderID":"000",}"#),
            Err(Rejection::Json(_))
        ));
        assert!(matches!(
            p(r#"{"seedFinderID":"000"} x"#),
            Err(Rejection::Json(_))
        ));
        assert_eq!(parse(&[0xFF, 0xFE], known), Err(Rejection::NotUtf8));
        let big = format!(
            r#"{{"seedFinderID":"000","pad":"{}"}}"#,
            "x".repeat(MAX_INPUT_BYTES)
        );
        assert!(matches!(p(&big), Err(Rejection::TooLarge(_))));
    }

    #[test]
    fn render_round_trips() {
        assert_eq!(render("000"), "{\"seedFinderID\":\"000\"}\n");
        assert_eq!(p(render("1199").trim_end()), Ok("1199".into()));
    }
}
