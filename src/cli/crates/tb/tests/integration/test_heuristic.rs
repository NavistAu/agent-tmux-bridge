//! Integration tests for heuristic redaction.
//!
//! These tests verify that heuristic redaction works through the full
//! CLI pipeline. They require tmux to be running with a marked pane.

/// Test the heuristic scanner directly (unit-level, no tmux needed).
#[test]
fn heuristic_scanner_detects_aws_key() {
    use tcb_core::heuristic::HeuristicScanner;

    let scanner = HeuristicScanner::from_defaults();
    let matches = scanner.scan("AKIAIOSFODNN7EXAMPLE");
    assert!(
        !matches.is_empty(),
        "scanner should detect AWS access key ID"
    );
    assert_eq!(matches[0].rule_id, "aws-access-key-id");
}

#[test]
fn heuristic_scanner_detects_github_token() {
    use tcb_core::heuristic::HeuristicScanner;

    let scanner = HeuristicScanner::from_defaults();
    let matches = scanner.scan("token=ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghij");
    assert!(
        !matches.is_empty(),
        "scanner should detect GitHub personal access token"
    );
}

#[test]
fn heuristic_scanner_detects_private_key() {
    use tcb_core::heuristic::HeuristicScanner;

    let scanner = HeuristicScanner::from_defaults();
    let matches = scanner.scan("-----BEGIN RSA PRIVATE KEY-----");
    assert!(
        !matches.is_empty(),
        "scanner should detect private key header"
    );
}

#[test]
fn heuristic_redact_replaces_aws_key() {
    use tcb_core::heuristic::HeuristicScanner;

    let scanner = HeuristicScanner::from_defaults();
    let (redacted, count) = scanner.redact("key=AKIAIOSFODNN7EXAMPLE");
    assert!(!redacted.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(redacted.contains("[REDACTED:detected-"));
    assert!(count > 0);
}

#[test]
fn heuristic_scanner_ignores_normal_text() {
    use tcb_core::heuristic::HeuristicScanner;

    let scanner = HeuristicScanner::from_defaults();
    let matches = scanner.scan("this is just normal terminal output\nwith some lines\n$ ls -la");
    assert!(
        matches.is_empty(),
        "normal text should not trigger heuristic rules"
    );
}

#[test]
fn heuristic_scanner_rule_count() {
    use tcb_core::heuristic::HeuristicScanner;

    let scanner = HeuristicScanner::from_defaults();
    assert!(
        scanner.rule_count() >= 20,
        "should have at least 20 rules, got {}",
        scanner.rule_count()
    );
}
