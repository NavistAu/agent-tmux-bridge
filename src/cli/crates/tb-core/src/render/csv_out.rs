use crate::output::{Payload, Render, Scalar};

/// Error rendering a response as CSV.
/// Local to this backend, following the `ParseFormatError` pattern in
/// `render/mod.rs` rather than adding a variant to the crate-wide
/// `TcbError` for a failure specific to one render backend.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CsvPayloadError {
    /// The response's payload at this level isn't `Payload::Table` at all.
    #[error("cannot render as csv: response has no Payload::Table")]
    NotTable,
    /// The payload *is* a table, but a row's field count doesn't match the
    /// header count. `Table::new`'s width check is a debug-only assertion
    /// and `Table`'s fields are `pub`, so a ragged table can reach here in
    /// a release build; this is the release-mode backstop.
    #[error("cannot render as csv: row has {actual} field(s), expected {expected} (header count)")]
    RaggedRow { expected: u64, actual: u64 },
}

/// Render a response's `Payload::Table` as CSV: a header row from
/// `Table::headers`, then one row per `Table::rows`, written through the
/// `csv` crate so cells containing commas, quotes, or newlines quote
/// correctly. Scalars are not part of CSV output — for tabular commands the
/// table headers are the fields (spec §3). `Render::extra_bodies` is
/// likewise ignored: CSV is table-only, and a tabular response has no
/// occasion to also carry named text blobs.
///
/// Errors if the response's payload at this level is `None` or `Body`, or
/// if a row's width doesn't match the header count.
pub fn csv_out(response: &dyn Render, level: u8) -> Result<String, CsvPayloadError> {
    let table = match response.payload(level) {
        Payload::Table(table) => table,
        Payload::None | Payload::Body(_) => return Err(CsvPayloadError::NotTable),
    };

    let mut writer = csv::WriterBuilder::new().from_writer(vec![]);
    // The header row establishes the writer's expected width, so it can
    // never itself be "ragged" — nothing to compare against yet. Writing
    // into an in-memory `Vec<u8>` also cannot hit an I/O error.
    writer
        .write_record(table.headers.iter().copied())
        .expect("csv header write cannot fail: first record, in-memory buffer");
    for row in &table.rows {
        let cells: Vec<String> = row.iter().map(scalar_to_cell).collect();
        writer.write_record(&cells).map_err(|e| match e.kind() {
            csv::ErrorKind::UnequalLengths {
                expected_len, len, ..
            } => CsvPayloadError::RaggedRow {
                expected: *expected_len,
                actual: *len,
            },
            // Writing raw byte records into an in-memory `Vec<u8>` cannot
            // hit I/O, UTF-8, or serde errors — those are the writer's only
            // other `ErrorKind` variants.
            other => unreachable!("unexpected csv write error: {other:?}"),
        })?;
    }
    let bytes = writer
        .into_inner()
        .expect("flushing an in-memory buffer cannot fail");
    Ok(String::from_utf8(bytes).expect("csv writer only emits valid UTF-8 from String inputs"))
}

/// Renders a table `Scalar` cell as CSV. `Null` becomes the empty string —
/// CSV's only spelling for absent, matching `Table`'s doc on why cells are
/// typed `Scalar` in the first place rather than pre-stringified. `Int` and
/// `Bool` go through `Display`, same as the text backend's scalar handling.
/// `List` comma-joins its items into the cell, same as the text backend;
/// `write_record` below quotes the resulting cell for us if it contains a
/// comma, the same way it already quotes any other cell that does.
fn scalar_to_cell(s: &Scalar) -> String {
    match s {
        Scalar::Str(s) => s.clone(),
        Scalar::Int(i) => i.to_string(),
        Scalar::Bool(b) => b.to_string(),
        Scalar::Null => String::new(),
        Scalar::List(items) => items.join(","),
    }
}
