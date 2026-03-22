use aho_corasick::AhoCorasick;
use regex::RegexBuilder;
use regex::Regex;

use super::entropy::shannon_entropy;
use super::rules::Rule;

/// Compile a regex pattern with a raised size limit for complex gitleaks rules.
fn compile_regex(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern)
        .size_limit(50 * 1024 * 1024) // 50MB — some gitleaks patterns with wide quantifiers need this
        .build()
}

/// A match found by heuristic scanning.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanMatch {
    /// The rule ID that matched (e.g. "aws-access-key-id").
    pub rule_id: String,
    /// The matched text.
    pub matched: String,
}

/// Compiled heuristic scanner. Holds pre-compiled regexes and keyword filters.
pub struct HeuristicScanner {
    /// Each entry: (compiled regex, rule id, entropy threshold, keyword matcher)
    rules: Vec<CompiledRule>,
}

struct CompiledRule {
    id: String,
    regex: Regex,
    entropy: Option<f64>,
    keyword_matcher: Option<AhoCorasick>,
}

/// Get the path for a config file in ~/.config/tcb/.
fn dirs_path(filename: &str) -> Option<std::path::PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let path = std::path::PathBuf::from(home)
        .join(".config")
        .join("tcb")
        .join(filename);
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

impl HeuristicScanner {
    /// Compile a set of rules into a scanner. Rules with invalid regexes are
    /// silently skipped (logged to stderr).
    pub fn new(rules: &[Rule]) -> Self {
        let compiled: Vec<CompiledRule> = rules
            .iter()
            .filter_map(|rule| {
                let regex = match compile_regex(&rule.regex) {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!(
                            "tcb: skipping rule '{}': invalid regex: {}",
                            rule.id, e
                        );
                        return None;
                    }
                };

                let keyword_matcher = if rule.keywords.is_empty() {
                    None
                } else {
                    Some(
                        AhoCorasick::builder()
                            .ascii_case_insensitive(true)
                            .build(&rule.keywords)
                            .expect("failed to build keyword matcher"),
                    )
                };

                Some(CompiledRule {
                    id: rule.id.clone(),
                    regex,
                    entropy: rule.entropy,
                    keyword_matcher,
                })
            })
            .collect();

        Self { rules: compiled }
    }

    /// Load the scanner from the bundled default rules, with an optional
    /// override file at `~/.config/tcb/gitleaks.toml`. If the override file
    /// exists and parses, it completely replaces the defaults.
    pub fn from_defaults() -> Self {
        use super::defaults::DEFAULT_RULES_TOML;
        use super::rules::parse_gitleaks_toml;

        // Check for user override
        let override_path = dirs_path("gitleaks.toml");
        if let Some(path) = override_path {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let rules = parse_gitleaks_toml(&content);
                if !rules.is_empty() {
                    return Self::new(&rules);
                }
            }
        }

        let rules = parse_gitleaks_toml(DEFAULT_RULES_TOML);
        Self::new(&rules)
    }

    /// Scan text for heuristic matches. Returns all matches found.
    /// Each match includes the rule ID and the matched text.
    pub fn scan(&self, text: &str) -> Vec<ScanMatch> {
        let mut matches = Vec::new();

        for rule in &self.rules {
            // Keyword pre-filter: skip regex if keywords don't appear
            if let Some(ref kw) = rule.keyword_matcher {
                if !kw.is_match(text) {
                    continue;
                }
            }

            for cap in rule.regex.captures_iter(text) {
                // Use first capture group if present, otherwise full match
                let matched_text = cap
                    .get(1)
                    .unwrap_or_else(|| cap.get(0).unwrap())
                    .as_str();

                // Entropy filter: skip if entropy is below threshold
                if let Some(threshold) = rule.entropy {
                    let ent = shannon_entropy(matched_text);
                    if ent <= threshold {
                        continue;
                    }
                }

                matches.push(ScanMatch {
                    rule_id: rule.id.clone(),
                    matched: matched_text.to_string(),
                });
            }
        }

        matches
    }

    /// Apply heuristic redaction to text. Replaces matched secrets with
    /// `[REDACTED:detected-<rule-id>]`. Returns the redacted text and count
    /// of replacements.
    pub fn redact(&self, text: &str) -> (String, u32) {
        let matches = self.scan(text);
        if matches.is_empty() {
            return (text.to_string(), 0);
        }

        // Sort by match length descending (longer first), then deduplicate
        let mut sorted: Vec<&ScanMatch> = matches.iter().collect();
        sorted.sort_by(|a, b| b.matched.len().cmp(&a.matched.len()));

        let mut result = text.to_string();
        let mut count: u32 = 0;

        for m in &sorted {
            let replacement = format!("[REDACTED:detected-{}]", m.rule_id);
            let occurrences = result.matches(&m.matched).count() as u32;
            if occurrences > 0 {
                result = result.replace(&m.matched, &replacement);
                count += occurrences;
            }
        }

        (result, count)
    }

    /// Number of compiled rules in this scanner.
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heuristic::rules::Rule;

    fn aws_key_rule() -> Rule {
        Rule {
            id: "aws-access-key-id".into(),
            description: "AWS Access Key ID".into(),
            regex: r"(?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z0-9]{16}".into(),
            entropy: None,
            keywords: vec!["akia".into(), "asia".into(), "abia".into(), "acca".into()],
        }
    }

    fn generic_token_rule() -> Rule {
        Rule {
            id: "generic-token".into(),
            description: "Generic token".into(),
            regex: r"(?i)token[\s=:]+([A-Za-z0-9_\-]{20,})".into(),
            entropy: Some(3.0),
            keywords: vec!["token".into()],
        }
    }

    fn private_key_rule() -> Rule {
        Rule {
            id: "private-key".into(),
            description: "Private key header".into(),
            regex: r"-----BEGIN[A-Z ]*PRIVATE KEY-----".into(),
            entropy: None,
            keywords: vec!["begin".into(), "private".into()],
        }
    }

    #[test]
    fn scan_detects_aws_key() {
        let scanner = HeuristicScanner::new(&[aws_key_rule()]);
        let matches = scanner.scan("found AKIAIOSFODNN7EXAMPLE in output");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].rule_id, "aws-access-key-id");
        assert_eq!(matches[0].matched, "AKIAIOSFODNN7EXAMPLE");
    }

    #[test]
    fn scan_no_match() {
        let scanner = HeuristicScanner::new(&[aws_key_rule()]);
        let matches = scanner.scan("nothing secret here");
        assert!(matches.is_empty());
    }

    #[test]
    fn scan_keyword_prefilter_skips() {
        // Rule has keywords that won't appear in text, so regex should be skipped
        let rule = Rule {
            id: "test-rule".into(),
            description: "test".into(),
            regex: r"SECRET[0-9]{4}".into(),
            entropy: None,
            keywords: vec!["xyznotpresent".into()],
        };
        let scanner = HeuristicScanner::new(&[rule]);
        let matches = scanner.scan("the code is SECRET1234");
        assert!(matches.is_empty());
    }

    #[test]
    fn scan_no_keywords_always_runs() {
        let rule = Rule {
            id: "test-rule".into(),
            description: "test".into(),
            regex: r"SECRET[0-9]{4}".into(),
            entropy: None,
            keywords: vec![],
        };
        let scanner = HeuristicScanner::new(&[rule]);
        let matches = scanner.scan("the code is SECRET1234");
        assert_eq!(matches.len(), 1);
    }

    #[test]
    fn scan_entropy_filters_low_entropy() {
        let rule = Rule {
            id: "generic-token".into(),
            description: "test".into(),
            regex: r"(?i)token=([A-Za-z0-9]{20,})".into(),
            entropy: Some(3.0),
            keywords: vec!["token".into()],
        };
        let scanner = HeuristicScanner::new(&[rule]);
        let matches = scanner.scan("token=aaaaaaaaaaaaaaaaaaaa");
        assert!(matches.is_empty(), "low entropy match should be filtered");
    }

    #[test]
    fn scan_entropy_passes_high_entropy() {
        let rule = Rule {
            id: "generic-token".into(),
            description: "test".into(),
            regex: r"(?i)token=([A-Za-z0-9_\-]{20,})".into(),
            entropy: Some(3.0),
            keywords: vec!["token".into()],
        };
        let scanner = HeuristicScanner::new(&[rule]);
        let matches = scanner.scan("token=aB3xK9mP7nQ2wR5tY8uI4oL");
        assert_eq!(matches.len(), 1, "high entropy match should pass");
    }

    #[test]
    fn scan_private_key_header() {
        let scanner = HeuristicScanner::new(&[private_key_rule()]);
        let matches = scanner.scan("-----BEGIN RSA PRIVATE KEY-----");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].rule_id, "private-key");
    }

    #[test]
    fn scan_multiple_rules() {
        let scanner = HeuristicScanner::new(&[aws_key_rule(), private_key_rule()]);
        let text = "key=AKIAIOSFODNN7EXAMPLE\n-----BEGIN RSA PRIVATE KEY-----";
        let matches = scanner.scan(text);
        assert_eq!(matches.len(), 2);
        let ids: Vec<&str> = matches.iter().map(|m| m.rule_id.as_str()).collect();
        assert!(ids.contains(&"aws-access-key-id"));
        assert!(ids.contains(&"private-key"));
    }

    #[test]
    fn redact_replaces_matches() {
        let scanner = HeuristicScanner::new(&[aws_key_rule()]);
        let (redacted, count) = scanner.redact("key is AKIAIOSFODNN7EXAMPLE ok");
        assert_eq!(
            redacted,
            "key is [REDACTED:detected-aws-access-key-id] ok"
        );
        assert_eq!(count, 1);
    }

    #[test]
    fn redact_multiple() {
        let scanner = HeuristicScanner::new(&[aws_key_rule()]);
        let text = "AKIAIOSFODNN7EXAMPLE and AKIAIOSFODNN7XXXXXXX";
        let (redacted, count) = scanner.redact(text);
        assert!(redacted.contains("[REDACTED:detected-aws-access-key-id]"));
        assert_eq!(count, 2);
    }

    #[test]
    fn redact_no_match_passthrough() {
        let scanner = HeuristicScanner::new(&[aws_key_rule()]);
        let (redacted, count) = scanner.redact("nothing here");
        assert_eq!(redacted, "nothing here");
        assert_eq!(count, 0);
    }

    #[test]
    fn invalid_regex_skipped() {
        let bad_rule = Rule {
            id: "bad".into(),
            description: "bad regex".into(),
            regex: r"(unclosed".into(),
            entropy: None,
            keywords: vec![],
        };
        let good_rule = aws_key_rule();
        let scanner = HeuristicScanner::new(&[bad_rule, good_rule]);
        assert_eq!(scanner.rule_count(), 1);
    }

    #[test]
    fn from_defaults_loads() {
        let scanner = HeuristicScanner::from_defaults();
        assert!(scanner.rule_count() >= 20);
    }
}
