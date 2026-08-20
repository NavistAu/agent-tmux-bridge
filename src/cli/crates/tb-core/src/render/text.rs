use crate::output::{Payload, Render, Scalar, Table};

/// Render a response as `key=value` lines, one per scalar in `scalars`
/// order, then — only when there is a payload — a blank line followed by the
/// body verbatim or the table as aligned columns, then any `extra_bodies` as
/// delimited blocks. `Payload::None` adds nothing past the scalar lines.
///
/// Tabular commands (`list`, `find`, `vault list`) default to the `csv`
/// backend per spec §3, but `--plain` is a documented alias for `--format
/// text` and a caller may type either, so text renders a table too: for
/// `list` and `find` the rows *are* the answer, and dropping them printed
/// nothing at all. Columns are padded to the widest cell — human-facing,
/// like the rest of this backend; a caller parsing output uses `csv` or
/// `json`.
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
    match response.payload(level) {
        Payload::Body(body) => {
            out.push('\n');
            out.push_str(body);
        }
        // The blank separator is conditional here, unlike the body case:
        // `list` and `find` carry no scalars at all, so an unconditional one
        // would open their output with a blank line.
        Payload::Table(table) => {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&table_text(&table));
        }
        Payload::None => {}
    }
    for (key, body) in response.extra_bodies(level) {
        out.push_str("\n\n--- ");
        out.push_str(key);
        out.push_str(" ---\n");
        out.push_str(body);
    }
    out
}

/// The header row and one line per data row, columns padded to the widest
/// cell in each and separated by two spaces. The last column is not padded,
/// so no line carries trailing whitespace. An empty table still renders its
/// header row: "nothing registered" is an answer, and the header is what
/// says so — the same shape `csv_out` emits.
///
/// Width is counted in `char`s, which is right for the ASCII ids, codewords
/// and paths these tables carry. A cell holding wide or combining characters
/// (a pane title, a matched line) can still push its column out of
/// alignment; text output is for reading, and `csv`/`json` are there for
/// anything that must line up exactly.
fn table_text(table: &Table) -> String {
    let cells: Vec<Vec<String>> = table
        .rows
        .iter()
        .map(|row| row.iter().map(scalar_to_string).collect())
        .collect();

    let widths: Vec<usize> = table
        .headers
        .iter()
        .enumerate()
        .map(|(col, header)| {
            cells
                .iter()
                .map(|row| row[col].chars().count())
                .chain(std::iter::once(header.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();

    let mut out = String::new();
    let header: Vec<String> = table.headers.iter().map(|h| h.to_string()).collect();
    for row in std::iter::once(&header).chain(cells.iter()) {
        push_row(&mut out, row, &widths);
    }
    out
}

/// One padded line. The final column is written unpadded so the line ends at
/// its last visible character.
fn push_row(out: &mut String, row: &[String], widths: &[usize]) {
    let last = row.len().saturating_sub(1);
    for (col, cell) in row.iter().enumerate() {
        out.push_str(cell);
        if col != last {
            let pad = widths[col].saturating_sub(cell.chars().count()) + 2;
            out.push_str(&" ".repeat(pad));
        }
    }
    out.push('\n');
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
