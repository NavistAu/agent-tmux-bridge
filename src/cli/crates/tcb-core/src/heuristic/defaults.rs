/// The bundled default gitleaks rules, embedded at compile time.
pub const DEFAULT_RULES_TOML: &str = include_str!("../../../../data/gitleaks.toml");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heuristic::rules::parse_gitleaks_toml;

    #[test]
    fn default_rules_parse_successfully() {
        let rules = parse_gitleaks_toml(DEFAULT_RULES_TOML);
        assert!(
            rules.len() >= 20,
            "expected at least 20 default rules, got {}",
            rules.len()
        );
    }

    #[test]
    fn default_rules_include_aws_key() {
        let rules = parse_gitleaks_toml(DEFAULT_RULES_TOML);
        assert!(
            rules.iter().any(|r| r.id == "aws-access-key-id"),
            "default rules should include aws-access-key-id"
        );
    }

    #[test]
    fn default_rules_include_private_key() {
        let rules = parse_gitleaks_toml(DEFAULT_RULES_TOML);
        assert!(
            rules.iter().any(|r| r.id.contains("private-key")),
            "default rules should include a private-key rule"
        );
    }

    #[test]
    fn default_rules_include_github_token() {
        let rules = parse_gitleaks_toml(DEFAULT_RULES_TOML);
        assert!(
            rules.iter().any(|r| r.id.contains("github")),
            "default rules should include a github token rule"
        );
    }
}
