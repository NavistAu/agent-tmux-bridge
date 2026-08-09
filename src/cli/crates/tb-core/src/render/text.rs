use crate::output::{Payload, Render, Scalar};

/// Render a response as `key=value` lines, one per scalar in `scalars`
/// order, then — only when there is a body payload — a blank line followed
/// by the body verbatim, then any `extra_bodies` as delimited blocks.
/// `Payload::None` adds nothing past the scalar lines; `Payload::Table` is
/// not rendered here (tabular commands default to the `csv` backend
/// instead, per spec §3).
///
/// Each extra body is set off by a blank line and a `--- {key} ---` header
/// line rather than another `key=value` line: these are multi-line pane
/// screens, and a `key=value` line is exactly the framing that would be
/// wrong for them, for the same reason `send`'s pre-send screen rides the
/// `Payload` channel instead of a scalar. The header names the field so a
/// caller reading text output (not JSON) can still tell `before` from
/// `after` without guessing from position. This boundary is readable, not
/// guaranteed: a captured pane screen is arbitrary terminal content and
/// could itself contain a line that happens to read `--- before ---`, which
/// would look like a second header. `--format text` is a human-facing
/// convenience, not a parseable contract — a caller that must disambiguate
/// programmatically uses `--format json`, where each extra is its own key.
pub fn text(response: &dyn Render, level: u8) -> String {
    let mut out = String::new();
    for (key, value) in response.scalars(level) {
        out.push_str(key);
        out.push('=');
        out.push_str(&scalar_to_string(&value));
        out.push('\n');
    }
    if let Payload::Body(body) = response.payload(level) {
        out.push('\n');
        out.push_str(body);
    }
    for (key, body) in response.extra_bodies(level) {
        out.push_str("\n\n--- ");
        out.push_str(key);
        out.push_str(" ---\n");
        out.push_str(body);
    }
    out
}

/// `Int` and `Bool` go through `Display`; `Null` renders as the literal
/// `null` since text has no other way to represent the absence of a value.
/// `List` comma-joins its items, no space — text has no array type, and a
/// `key=value` line needs a single token per line.
fn scalar_to_string(value: &Scalar) -> String {
    match value {
        Scalar::Str(s) => s.clone(),
        Scalar::Int(i) => i.to_string(),
        Scalar::Bool(b) => b.to_string(),
        Scalar::Null => "null".to_string(),
        Scalar::List(items) => items.join(","),
    }
}
