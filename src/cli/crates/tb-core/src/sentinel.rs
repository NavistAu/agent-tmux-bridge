use crate::error::{Result, TcbError};

/// Shell syntax for the sentinel wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSyntax {
    /// bash / zsh / sh / dash / ksh — `$?`
    Posix,
    /// fish — `$status`
    Fish,
}

/// Reject command forms the sentinel cannot wrap correctly.
fn reject_unsupported(cmd: &str) -> Result<()> {
    let t = cmd.trim();
    // Trailing single `&` backgrounds the command; printf would run with the
    // wrong (immediate) status. `&&` is fine.
    if t.ends_with('&') && !t.ends_with("&&") {
        return Err(TcbError::UnsupportedCommand(
            "background commands ending in '&' are not supported by run; use start or send"
                .to_string(),
        ));
    }
    // `exec` replaces the shell process; the sentinel would never print.
    let first = t.split_whitespace().next().unwrap_or("");
    if first == "exec" {
        return Err(TcbError::UnsupportedCommand(
            "'exec' replaces the shell; the exit sentinel cannot run after it".to_string(),
        ));
    }
    Ok(())
}

/// Build the sentinel-wrapped command line. The command runs, its status is
/// captured immediately, then a printable-ASCII `TB_EXIT:<rc>:<nonce>` line is
/// printed for tb to find. `nonce` correlates this command's sentinel.
pub fn build_sentinel(cmd: &str, syntax: ShellSyntax, nonce: &str) -> Result<String> {
    reject_unsupported(cmd)?;
    Ok(match syntax {
        ShellSyntax::Posix => format!(
            "{{ {cmd} ; }} ; __tb_rc=$? ; printf '\\nTB_EXIT:%d:{nonce}\\n' \"$__tb_rc\""
        ),
        ShellSyntax::Fish => format!(
            "begin; {cmd}; end; set __tb_rc $status; printf '\\nTB_EXIT:%d:{nonce}\\n' $__tb_rc"
        ),
    })
}

/// Find the exit code from a captured blob, matching only our nonce.
pub fn find_exit(blob: &str, nonce: &str) -> Option<i32> {
    for line in blob.lines() {
        let l = line.trim();
        // `continue` (not `?`) on a malformed prefix: a stray "TB_EXIT:" line
        // (e.g. a set -x trace, or echoed output) must not abort the scan and
        // hide a real sentinel that appears later in the blob.
        let Some(rest) = l.strip_prefix("TB_EXIT:") else {
            continue;
        };
        let mut it = rest.splitn(2, ':');
        let (Some(code), Some(n)) = (it.next(), it.next()) else {
            continue;
        };
        if n == nonce {
            if let Ok(c) = code.parse::<i32>() {
                return Some(c);
            }
        }
    }
    None
}

/// Remove sentinel noise from a diff: any line mentioning the nonce — that is
/// both the echoed wrapper command (contains the format string `...:{nonce}`)
/// and the printed `TB_EXIT:<rc>:{nonce}` output line.
pub fn strip_sentinel(diff: &str, nonce: &str) -> String {
    diff.lines()
        .filter(|l| !l.contains(nonce))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posix_wrapper_shape() {
        let w = build_sentinel("ls -l", ShellSyntax::Posix, "abc").unwrap();
        assert!(w.starts_with("{ ls -l ; } ; __tb_rc=$?"));
        assert!(w.contains("TB_EXIT:%d:abc"));
        assert!(w.contains("\"$__tb_rc\""));
    }

    #[test]
    fn fish_wrapper_uses_status() {
        let w = build_sentinel("ls", ShellSyntax::Fish, "xy").unwrap();
        assert!(w.contains("set __tb_rc $status"));
        assert!(w.contains("$__tb_rc"));
        assert!(w.contains("TB_EXIT:%d:xy"));
    }

    #[test]
    fn refuses_background_and_exec() {
        assert!(build_sentinel("sleep 5 &", ShellSyntax::Posix, "n").is_err());
        assert!(build_sentinel("exec bash", ShellSyntax::Posix, "n").is_err());
        // && is allowed
        assert!(build_sentinel("a && b", ShellSyntax::Posix, "n").is_ok());
    }

    #[test]
    fn find_exit_matches_nonce_only() {
        let blob = "some output\nTB_EXIT:1:other\nTB_EXIT:7:mine\n";
        assert_eq!(find_exit(blob, "mine"), Some(7));
        assert_eq!(find_exit(blob, "missing"), None);
    }

    #[test]
    fn find_exit_skips_malformed_prefix_lines() {
        // A stray "TB_EXIT:" line (too few fields) must not abort the scan and
        // hide the real sentinel that appears afterwards.
        let blob = "TB_EXIT:\nTB_EXIT:garbage\nTB_EXIT:5:mine\n";
        assert_eq!(find_exit(blob, "mine"), Some(5));
    }

    #[test]
    fn strip_removes_nonce_lines() {
        let diff = "+real output\n+{ ls ; } ; printf 'TB_EXIT:%d:zz'\n+TB_EXIT:0:zz";
        let out = strip_sentinel(diff, "zz");
        assert_eq!(out, "+real output");
    }
}
