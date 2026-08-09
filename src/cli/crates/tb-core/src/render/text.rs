use crate::output::{Payload, Render, Scalar};

/// Render a response as `key=value` lines, one per scalar in `scalars`
/// order, then — only when there is a body payload — a blank line followed
/// by the body verbatim. `Payload::None` adds nothing past the scalar
/// lines; `Payload::Table` is not rendered here (tabular commands default
/// to the `csv` backend instead, per spec §3).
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
    out
}

/// `Int` and `Bool` go through `Display`; `Null` renders as the literal
/// `null` since text has no other way to represent the absence of a value.
fn scalar_to_string(value: &Scalar) -> String {
    match value {
        Scalar::Str(s) => s.clone(),
        Scalar::Int(i) => i.to_string(),
        Scalar::Bool(b) => b.to_string(),
        Scalar::Null => "null".to_string(),
    }
}
