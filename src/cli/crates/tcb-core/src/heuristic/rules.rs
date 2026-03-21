use serde::Deserialize;

/// A single gitleaks detection rule, parsed from TOML.
#[derive(Debug, Clone)]
pub struct Rule {
    /// Unique rule identifier (e.g. "aws-access-key-id").
    pub id: String,
    /// Description of what this rule detects.
    pub description: String,
    /// Regex pattern to match the secret.
    pub regex: String,
    /// Minimum Shannon entropy threshold. Matches with entropy below this
    /// are considered false positives and discarded.
    pub entropy: Option<f64>,
    /// Keywords for pre-filtering. If non-empty, the regex is only tested
    /// on text that contains at least one keyword (case-insensitive).
    pub keywords: Vec<String>,
}

/// Raw TOML structure for deserialization.
#[derive(Deserialize)]
struct GitleaksConfig {
    #[serde(default)]
    rules: Vec<RawRule>,
}

#[derive(Deserialize)]
struct RawRule {
    id: Option<String>,
    #[serde(default)]
    description: Option<String>,
    regex: Option<String>,
    entropy: Option<f64>,
    #[serde(default)]
    keywords: Vec<String>,
}

/// Parse gitleaks TOML content into a list of Rules.
/// Invalid rules (e.g. missing id or regex) are silently skipped.
pub fn parse_gitleaks_toml(toml_content: &str) -> Vec<Rule> {
    let config: GitleaksConfig = match toml::from_str(toml_content) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    config
        .rules
        .into_iter()
        .filter_map(|raw| {
            let id = raw.id?;
            let regex = raw.regex?;
            if id.is_empty() || regex.is_empty() {
                return None;
            }
            Some(Rule {
                id,
                description: raw.description.unwrap_or_default(),
                regex,
                entropy: raw.entropy,
                keywords: raw.keywords,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_TOML: &str = r#"
[[rules]]
id = "aws-access-key-id"
description = "AWS Access Key ID"
regex = '''(?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z0-9]{16}'''
keywords = ["akia", "asia", "abia", "acca", "a3t"]
"#;

    const MULTI_RULE_TOML: &str = r#"
[[rules]]
id = "rule-one"
description = "First rule"
regex = '''pattern-one'''
keywords = ["key1"]

[[rules]]
id = "rule-two"
description = "Second rule"
regex = '''pattern-two'''
entropy = 3.0
"#;

    const RULE_WITH_ENTROPY: &str = r#"
[[rules]]
id = "generic-token"
description = "Generic token"
regex = '''token[=:]\s*([a-zA-Z0-9]{32,})'''
entropy = 3.5
keywords = ["token"]
"#;

    #[test]
    fn parse_single_rule() {
        let rules = parse_gitleaks_toml(MINIMAL_TOML);
        assert_eq!(rules.len(), 1);
        let r = &rules[0];
        assert_eq!(r.id, "aws-access-key-id");
        assert_eq!(r.description, "AWS Access Key ID");
        assert!(r.regex.contains("AKIA"));
        assert_eq!(r.entropy, None);
        assert_eq!(r.keywords, vec!["akia", "asia", "abia", "acca", "a3t"]);
    }

    #[test]
    fn parse_multiple_rules() {
        let rules = parse_gitleaks_toml(MULTI_RULE_TOML);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].id, "rule-one");
        assert_eq!(rules[1].id, "rule-two");
        assert_eq!(rules[1].entropy, Some(3.0));
        assert!(rules[0].keywords.contains(&"key1".to_string()));
        assert!(rules[1].keywords.is_empty());
    }

    #[test]
    fn parse_entropy_threshold() {
        let rules = parse_gitleaks_toml(RULE_WITH_ENTROPY);
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].entropy, Some(3.5));
    }

    #[test]
    fn parse_empty_toml() {
        let rules = parse_gitleaks_toml("");
        assert!(rules.is_empty());
    }

    #[test]
    fn parse_invalid_toml() {
        let rules = parse_gitleaks_toml("not valid toml {{{{");
        assert!(rules.is_empty());
    }

    #[test]
    fn skips_rules_missing_id() {
        let toml = r#"
[[rules]]
description = "no id"
regex = '''pattern'''
"#;
        let rules = parse_gitleaks_toml(toml);
        assert!(rules.is_empty());
    }

    #[test]
    fn skips_rules_missing_regex() {
        let toml = r#"
[[rules]]
id = "no-regex"
description = "missing regex"
"#;
        let rules = parse_gitleaks_toml(toml);
        assert!(rules.is_empty());
    }
}
