//! `next_seed.json` / `last_seed.json` file contract.
//!
//! The accepted shape is a JSON object with a string `seedFinderID` and, optionally,
//! the booleans `everdark`, `hiddenMap` and `hiddenNightlord` (null or absent: the
//! game decides). Anything else (missing file, numbers, duplicates, bad JSON,
//! unknown ID, a non-boolean option) means "no override" for that departure.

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
    NotABool(&'static str),
    DuplicateOption(&'static str),
    BothHidden,
}

/// Optional choices next to the map. `None`: the game decides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub everdark: Option<bool>,
    pub hidden_map: Option<bool>,
    pub hidden_nightlord: Option<bool>,
}

impl Options {
    pub fn is_empty(&self) -> bool {
        *self == Options::default()
    }
}

impl fmt::Display for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        for (k, v) in [
            ("everdark", self.everdark),
            ("hiddenMap", self.hidden_map),
            ("hiddenNightlord", self.hidden_nightlord),
        ] {
            if let Some(b) = v {
                parts.push(format!("{k}={b}"));
            }
        }
        f.write_str(&parts.join(", "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub options: Options,
}

const OPTION_KEYS: [&str; 3] = ["everdark", "hiddenMap", "hiddenNightlord"];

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
            Rejection::NotABool(k) => write!(f, "\"{k}\" must be true, false or null"),
            Rejection::DuplicateOption(k) => write!(f, "\"{k}\" appears more than once"),
            Rejection::BothHidden => write!(
                f,
                "hiddenMap and hiddenNightlord cannot both be true (the game hides one or the other)"
            ),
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

/// An option key: unseen, seen with a value (None for null), or invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opt {
    Unseen,
    Value(Option<bool>),
    NotBool,
    Duplicate,
}

struct Root(Field, [Opt; 3]);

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
                let mut opts = [Opt::Unseen; 3];
                while let Some(k) = m.next_key::<String>()? {
                    if let Some(i) = OPTION_KEYS.iter().position(|o| *o == k) {
                        let v: serde_json::Value = m.next_value()?;
                        opts[i] = match (opts[i], v) {
                            (Opt::Unseen, serde_json::Value::Bool(b)) => Opt::Value(Some(b)),
                            (Opt::Unseen, serde_json::Value::Null) => Opt::Value(None),
                            (Opt::Unseen, _) => Opt::NotBool,
                            _ => Opt::Duplicate,
                        };
                        continue;
                    }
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
                Ok(Root(field, opts))
            }
        }
        d.deserialize_map(V)
    }
}

/// Parse the bytes of `next_seed.json`. `known` decides catalogue membership.
pub fn parse(bytes: &[u8], known: impl Fn(&str) -> bool) -> Result<Request, Rejection> {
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
    let Root(field, opts) =
        serde_json::from_str::<Root>(text).map_err(|e| Rejection::Json(e.to_string()))?;
    let id = match field {
        Field::Missing => return Err(Rejection::MissingKey),
        Field::Duplicate => return Err(Rejection::DuplicateKey),
        Field::NotString => return Err(Rejection::NotAString),
        Field::Value(s) if s.is_empty() => return Err(Rejection::Empty),
        Field::Value(s) if !known(&s) => return Err(Rejection::UnknownId(s)),
        Field::Value(s) => s,
    };
    let mut vals = [None; 3];
    for (i, o) in opts.iter().enumerate() {
        vals[i] = match *o {
            Opt::Unseen => None,
            Opt::Value(v) => v,
            Opt::NotBool => return Err(Rejection::NotABool(OPTION_KEYS[i])),
            Opt::Duplicate => return Err(Rejection::DuplicateOption(OPTION_KEYS[i])),
        };
    }
    if vals[1] == Some(true) && vals[2] == Some(true) {
        return Err(Rejection::BothHidden);
    }
    Ok(Request {
        id,
        options: Options {
            everdark: vals[0],
            hidden_map: vals[1],
            hidden_nightlord: vals[2],
        },
    })
}

/// The output document, byte for byte.
pub fn render(id: &str, o: &Options) -> String {
    let mut s = format!("{{\"seedFinderID\":{}", serde_json::Value::from(id));
    for (k, v) in [
        ("everdark", o.everdark),
        ("hiddenMap", o.hidden_map),
        ("hiddenNightlord", o.hidden_nightlord),
    ] {
        if let Some(b) = v {
            s.push_str(&format!(",\"{k}\":{b}"));
        }
    }
    s.push_str("}\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(s: &str) -> bool {
        matches!(s, "000" | "1199" | "042")
    }
    fn p(s: &str) -> Result<String, Rejection> {
        parse(s.as_bytes(), known).map(|r| r.id)
    }
    fn o(s: &str) -> Result<Options, Rejection> {
        parse(s.as_bytes(), known).map(|r| r.options)
    }

    #[test]
    fn options_are_optional_booleans() {
        assert_eq!(o(r#"{"seedFinderID":"000"}"#), Ok(Options::default()));
        assert_eq!(
            o(r#"{"seedFinderID":"000","everdark":true,"hiddenMap":false,"hiddenNightlord":null}"#),
            Ok(Options {
                everdark: Some(true),
                hidden_map: Some(false),
                hidden_nightlord: None
            })
        );
        assert_eq!(
            o(r#"{"seedFinderID":"000","everdark":"yes"}"#),
            Err(Rejection::NotABool("everdark"))
        );
        assert_eq!(
            o(r#"{"seedFinderID":"000","hiddenMap":1}"#),
            Err(Rejection::NotABool("hiddenMap"))
        );
        assert_eq!(
            o(r#"{"seedFinderID":"000","hiddenNightlord":true,"hiddenNightlord":true}"#),
            Err(Rejection::DuplicateOption("hiddenNightlord"))
        );
        assert_eq!(
            o(r#"{"everdark":true}"#),
            Err(Rejection::MissingKey)
        );
        assert_eq!(
            o(r#"{"seedFinderID":"000","hiddenMap":true,"hiddenNightlord":true}"#),
            Err(Rejection::BothHidden)
        );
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
        assert_eq!(parse(&b, known).map(|r| r.id), Ok("000".into()));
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
        assert_eq!(parse(&[0xFF, 0xFE], known).map(|r| r.id), Err(Rejection::NotUtf8));
        let big = format!(
            r#"{{"seedFinderID":"000","pad":"{}"}}"#,
            "x".repeat(MAX_INPUT_BYTES)
        );
        assert!(matches!(p(&big), Err(Rejection::TooLarge(_))));
    }

    #[test]
    fn render_round_trips() {
        let none = Options::default();
        assert_eq!(render("000", &none), "{\"seedFinderID\":\"000\"}\n");
        assert_eq!(p(render("1199", &none).trim_end()), Ok("1199".into()));
        let some = Options {
            everdark: Some(true),
            hidden_map: None,
            hidden_nightlord: Some(false),
        };
        let text = render("1112", &some);
        assert_eq!(
            text,
            "{\"seedFinderID\":\"1112\",\"everdark\":true,\"hiddenNightlord\":false}\n"
        );
        assert_eq!(
            parse(text.as_bytes(), |s| s == "1112"),
            Ok(Request { id: "1112".into(), options: some })
        );
    }
}
