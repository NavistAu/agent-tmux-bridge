pub mod csv_out;
pub mod json_out;
pub mod text;

use std::str::FromStr;

/// Output format selected by the caller (`--format`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Csv,
    Json,
}

/// Error returned when a string doesn't name a known `Format`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown format '{0}' (expected text, csv, or json)")]
pub struct ParseFormatError(String);

impl FromStr for Format {
    type Err = ParseFormatError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "text" => Ok(Format::Text),
            "csv" => Ok(Format::Csv),
            "json" => Ok(Format::Json),
            other => Err(ParseFormatError(other.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::{Payload, Render, Scalar, Table};

    #[test]
    fn format_parses_from_str() {
        assert_eq!("text".parse::<Format>(), Ok(Format::Text));
        assert_eq!("csv".parse::<Format>(), Ok(Format::Csv));
        assert_eq!("json".parse::<Format>(), Ok(Format::Json));
        assert!("bogus".parse::<Format>().is_err());
    }

    /// Minimal test double: a fixed `scalars` list plus at most one of a
    /// body or a table payload, so each test can drive `Render` with
    /// exactly the shape it needs. `payload_key` defaults to `"output"`
    /// (the trait default) unless a test overrides it.
    struct FakeRender {
        scalars: Vec<(&'static str, Scalar)>,
        body: Option<String>,
        table: Option<Table>,
        payload_key: Option<&'static str>,
    }

    impl Render for FakeRender {
        fn scalars(&self, _level: u8) -> Vec<(&'static str, Scalar)> {
            self.scalars.clone()
        }

        fn payload(&self, _level: u8) -> Payload<'_> {
            if let Some(table) = &self.table {
                Payload::Table(table.clone())
            } else if let Some(body) = &self.body {
                Payload::Body(body)
            } else {
                Payload::None
            }
        }

        fn payload_key(&self) -> &'static str {
            self.payload_key.unwrap_or("output")
        }
    }

    #[test]
    fn text_renders_scalars_then_blank_then_body() {
        let r = FakeRender {
            scalars: vec![
                ("status", Scalar::Str("ok".to_string())),
                ("exit_code", Scalar::Int(0)),
            ],
            body: Some("line one\nline two".to_string()),
            table: None,
            payload_key: None,
        };
        let out = text::text(&r, 0);
        assert_eq!(out, "status=ok\nexit_code=0\n\nline one\nline two");
    }

    #[test]
    fn text_omits_blank_line_when_no_payload() {
        let r = FakeRender {
            scalars: vec![("status", Scalar::Str("ok".to_string()))],
            body: None,
            table: None,
            payload_key: None,
        };
        let out = text::text(&r, 0);
        assert_eq!(out, "status=ok\n");
    }

    #[test]
    fn text_renders_null_scalar_as_null() {
        let r = FakeRender {
            scalars: vec![("exit_code", Scalar::Null)],
            body: None,
            table: None,
            payload_key: None,
        };
        let out = text::text(&r, 0);
        assert_eq!(out, "exit_code=null\n");
    }

    #[test]
    fn csv_quotes_embedded_comma_quote_newline() {
        let cwd = "a,b\nc\"d".to_string();
        let r = FakeRender {
            scalars: vec![],
            body: None,
            table: Some(Table::new(
                vec!["cwd"],
                vec![vec![Scalar::Str(cwd.clone())]],
            )),
            payload_key: None,
        };
        let out = csv_out::csv_out(&r, 0).expect("table payload renders as csv");

        let mut reader = csv::Reader::from_reader(out.as_bytes());
        let headers = reader.headers().unwrap().clone();
        assert_eq!(headers, csv::StringRecord::from(vec!["cwd"]));
        let record = reader.records().next().unwrap().unwrap();
        assert_eq!(&record[0], cwd.as_str());
    }

    #[test]
    fn csv_errors_on_non_table_payload() {
        let r = FakeRender {
            scalars: vec![],
            body: Some("some body".to_string()),
            table: None,
            payload_key: None,
        };
        assert!(csv_out::csv_out(&r, 0).is_err());
    }

    #[test]
    fn json_is_compact() {
        let r = FakeRender {
            scalars: vec![
                ("status", Scalar::Str("ok".to_string())),
                ("exit_code", Scalar::Int(0)),
            ],
            body: Some("body text".to_string()),
            table: None,
            payload_key: None,
        };
        let out = json_out::json_out(&r, 0);
        assert!(!out.contains('\n'), "compact JSON has no newlines: {out}");
        assert!(
            !out.contains("  "),
            "compact JSON has no 2-space indent: {out}"
        );
    }

    #[test]
    fn json_preserves_scalar_types() {
        let r = FakeRender {
            scalars: vec![
                ("exit_code", Scalar::Int(0)),
                ("stabilized", Scalar::Bool(true)),
                ("diff", Scalar::Null),
            ],
            body: None,
            table: None,
            payload_key: None,
        };
        let out = json_out::json_out(&r, 0);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();

        assert!(value["exit_code"].is_number());
        assert_eq!(value["exit_code"], serde_json::json!(0));
        assert!(value["stabilized"].is_boolean());
        assert_eq!(value["stabilized"], serde_json::json!(true));
        assert!(value["diff"].is_null());
    }

    #[test]
    fn json_uses_payload_key() {
        let overridden = FakeRender {
            scalars: vec![],
            body: Some("+added line".to_string()),
            table: None,
            payload_key: Some("diff"),
        };
        let out = json_out::json_out(&overridden, 0);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["diff"], serde_json::json!("+added line"));
        assert!(value.get("output").is_none());

        let default = FakeRender {
            scalars: vec![],
            body: Some("body text".to_string()),
            table: None,
            payload_key: None,
        };
        let out = json_out::json_out(&default, 0);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["output"], serde_json::json!("body text"));
    }

    #[test]
    fn json_renders_table_as_array_of_objects() {
        let r = FakeRender {
            scalars: vec![],
            body: None,
            table: Some(Table::new(
                vec!["name", "stable_id"],
                vec![
                    vec![
                        Scalar::Str("alpha".to_string()),
                        Scalar::Str("%1".to_string()),
                    ],
                    vec![
                        Scalar::Str("beta".to_string()),
                        Scalar::Str("%2".to_string()),
                    ],
                ],
            )),
            payload_key: Some("panes"),
        };
        let out = json_out::json_out(&r, 0);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();

        let panes = value["panes"].as_array().expect("panes is a JSON array");
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0]["name"], serde_json::json!("alpha"));
        assert_eq!(panes[0]["stable_id"], serde_json::json!("%1"));
        assert_eq!(panes[1]["name"], serde_json::json!("beta"));
        assert_eq!(panes[1]["stable_id"], serde_json::json!("%2"));
        assert!(value.get("output").is_none());
    }

    /// Unlike `FakeRender`, whose fields are level-invariant by design (the
    /// other tests need a fixed shape, not a moving one), this double
    /// returns different scalars and a different payload depending on
    /// `level`, so `backends_forward_level_to_render` can catch a backend
    /// that silently hardcodes the level it passes to `Render`.
    struct LevelSensitiveRender;

    impl Render for LevelSensitiveRender {
        fn scalars(&self, level: u8) -> Vec<(&'static str, Scalar)> {
            if level == 0 {
                vec![("status", Scalar::Str("ok".to_string()))]
            } else {
                vec![
                    ("status", Scalar::Str("ok".to_string())),
                    ("detail", Scalar::Str("extra".to_string())),
                ]
            }
        }

        fn payload(&self, level: u8) -> Payload<'_> {
            if level == 0 {
                Payload::None
            } else {
                Payload::Table(Table::new(
                    vec!["cwd"],
                    vec![vec![Scalar::Str("/tmp".to_string())]],
                ))
            }
        }
    }

    #[test]
    fn backends_forward_level_to_render() {
        let r = LevelSensitiveRender;

        // text: scalar set differs by level.
        assert_eq!(text::text(&r, 0), "status=ok\n");
        assert_eq!(text::text(&r, 1), "status=ok\ndetail=extra\n");

        // json_out: same scalar difference, checked on the parsed value.
        let v0: serde_json::Value = serde_json::from_str(&json_out::json_out(&r, 0)).unwrap();
        let v1: serde_json::Value = serde_json::from_str(&json_out::json_out(&r, 1)).unwrap();
        assert!(v0.get("detail").is_none());
        assert_eq!(v1["detail"], serde_json::json!("extra"));

        // csv_out: payload only becomes a table at level >= 1, so level 0
        // errors and level 1 succeeds — a level-sensitive check through the
        // one backend whose behaviour hinges on the payload, not scalars.
        assert!(csv_out::csv_out(&r, 0).is_err());
        let csv1 = csv_out::csv_out(&r, 1).unwrap();
        assert!(csv1.contains("/tmp"));
    }
}
