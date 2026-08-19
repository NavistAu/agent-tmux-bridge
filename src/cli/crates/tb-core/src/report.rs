use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static REPORT_SEQ: AtomicU64 = AtomicU64::new(0);

/// Reports older than this are swept on each write.
const REPORT_TTL_SECS: u64 = 3600;

/// Directory for `--report` spill files. Honors `$TMPDIR` (same rationale as
/// `handle::handles_dir`): a writable per-user location, not a hardcoded /tmp.
fn reports_dir() -> PathBuf {
    std::env::temp_dir().join("tb-reports")
}

/// Write `value` as pretty JSON to a fresh 0600 report file and return its path.
/// Sweeps stale reports first. Returns `None` if the spill could not be written
/// — the caller MUST then fall back to emitting full output inline rather than
/// dropping it and pointing at a file that does not exist.
pub fn write_report(value: &Value) -> Option<String> {
    let dir = reports_dir();
    std::fs::create_dir_all(&dir).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    gc_reports();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let seq = REPORT_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!(
        "tb-{:x}-{:x}-{:x}.json",
        nanos,
        std::process::id(),
        seq
    ));
    let json = serde_json::to_string_pretty(value).ok()?;
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        // create_new: the nanos+pid name should be unique; a collision fails
        // (→ None → inline fallback in emit) rather than clobbering a report.
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .ok()?;
        f.write_all(json.as_bytes()).ok()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, &json).ok()?;
    }
    Some(path.to_string_lossy().into_owned())
}

/// Remove `tb-*.json` report files older than `REPORT_TTL_SECS`. Restricted to
/// tb's own filename prefix so it never deletes anything it did not create.
/// Best-effort; ignores errors.
pub fn gc_reports() {
    let dir = reports_dir();
    let now = SystemTime::now();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = match path.file_name().and_then(|n| n.to_str()) {
                Some(n) => n,
                None => continue,
            };
            if !name.starts_with("tb-") || !name.ends_with(".json") {
                continue;
            }
            if let Ok(modified) = entry.metadata().and_then(|m| m.modified())
                && let Ok(age) = now.duration_since(modified)
                && age.as_secs() > REPORT_TTL_SECS
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_write_report_roundtrip() {
        let v = json!({"status": "completed", "diff": "lots of text\nmore"});
        let path = write_report(&v).expect("write_report should succeed in a writable tmpdir");
        assert!(
            path.ends_with(".json"),
            "path should be a json file: {path}"
        );
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(back["status"], "completed");
        assert_eq!(back["diff"], "lots of text\nmore");
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn test_write_report_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let path = write_report(&json!({"a": 1})).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "report file must be 0600");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_gc_removes_old_tb_reports() {
        let dir = reports_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("tb-stale-gc-test.json");
        std::fs::write(&stale, "{}").unwrap();
        backdate(&stale, REPORT_TTL_SECS + 60);
        gc_reports();
        assert!(!stale.exists(), "stale tb- report should be swept");
    }

    #[test]
    fn test_gc_leaves_foreign_files() {
        let dir = reports_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let foreign = dir.join("not-ours-gc-test.json");
        std::fs::write(&foreign, "{}").unwrap();
        backdate(&foreign, REPORT_TTL_SECS + 60);
        gc_reports();
        assert!(
            foreign.exists(),
            "gc must not delete files it did not create"
        );
        let _ = std::fs::remove_file(&foreign);
    }

    /// Set a file's mtime to `secs` in the past, via the `filetime` dev-dep.
    fn backdate(path: &std::path::Path, secs: u64) {
        let when = (SystemTime::now() - std::time::Duration::from_secs(secs))
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        filetime::set_file_mtime(path, filetime::FileTime::from_unix_time(when, 0)).unwrap();
    }
}
