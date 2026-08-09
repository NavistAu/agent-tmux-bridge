use crate::output::{Payload, Render, Scalar, Table};
use serde_json::{Map, Value};

/// Render a response as compact JSON (`Value::to_string`, never pretty).
/// Scalars become object fields with their native JSON type preserved —
/// `Scalar::Int` -> number, `Bool` -> boolean, `Null` -> null, never a
/// quoted string. `Payload::Body` nests as a string under
/// `Render::payload_key()`; `Payload::Table` nests under the same key as an
/// array of objects keyed by header (see `table_to_value` for how a ragged
/// table is handled).
///
/// This function returns a bare `String`, not a `Result` — unlike
/// `csv_out`, which rejects a ragged table outright. That divergence is
/// deliberate: `csv_out` can fail cleanly on bad input because it already
/// returns `Result` for the "no table at all" case, so folding ragged-row
/// detection in costs nothing. `json_out` has no error case in its
/// signature and adding one solely for this would ripple through every
/// caller, so it degrades instead — see `table_to_value`.
pub fn json_out(response: &dyn Render, level: u8) -> String {
    let mut obj = Map::new();
    for (key, value) in response.scalars(level) {
        obj.insert(key.to_string(), scalar_to_value(value));
    }
    match response.payload(level) {
        Payload::None => {}
        Payload::Body(body) => {
            obj.insert(
                response.payload_key().to_string(),
                Value::String(body.to_string()),
            );
        }
        Payload::Table(table) => {
            obj.insert(response.payload_key().to_string(), table_to_value(&table));
        }
    }
    Value::Object(obj).to_string()
}

fn scalar_to_value(scalar: Scalar) -> Value {
    match scalar {
        Scalar::Str(s) => Value::String(s),
        Scalar::Int(i) => Value::Number(i.into()),
        Scalar::Bool(b) => Value::Bool(b),
        Scalar::Null => Value::Null,
    }
}

/// Converts table rows into an array of objects keyed by header.
///
/// Each cell goes through the same `scalar_to_value` conversion top-level
/// scalars use, so a `Scalar::Null` cell (e.g. an unregistered pane's
/// `name`) becomes a real JSON `null`, not the string `"null"` or `""`.
///
/// A well-formed `Table` (built via `Table::new`) has every row exactly
/// `headers.len()` wide, but that check is debug-only and `Table`'s fields
/// are `pub`, so a ragged row can reach here in release. Rather than panic
/// or silently drop data via `zip` (which would truncate a long row *and*
/// omit keys for a short one with no signal either way), this degrades
/// non-lossy-as-possible and keyed by the one thing that has a name: a row
/// shorter than `headers` gets `Value::Null` for its missing trailing
/// cells — indistinguishable here from a genuine `Scalar::Null` cell, which
/// is fine since both mean "nothing to report" — and a row longer than
/// `headers` has its extra cells dropped, because there is no header to key
/// them under. `csv_out` makes the opposite choice for the same input — it
/// rejects a ragged table rather than tolerate it — which is fine there
/// because its signature already returns `Result`.
fn table_to_value(table: &Table) -> Value {
    Value::Array(
        table
            .rows
            .iter()
            .map(|row| {
                let mut obj = Map::new();
                for (i, header) in table.headers.iter().enumerate() {
                    let cell = row
                        .get(i)
                        .cloned()
                        .map(scalar_to_value)
                        .unwrap_or(Value::Null);
                    obj.insert(header.to_string(), cell);
                }
                Value::Object(obj)
            })
            .collect(),
    )
}
