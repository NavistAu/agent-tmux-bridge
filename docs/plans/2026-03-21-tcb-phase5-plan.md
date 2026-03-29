# TCB Phase 5: Heuristic Redaction Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add heuristic secret detection so that `tcb` redacts secrets it didn't inject — AWS keys, API tokens, private keys, etc. — using gitleaks TOML rules compiled to a RegexSet plus Shannon entropy filtering. The combined pipeline runs deterministic redaction first (exact match against vault), then heuristic redaction second (pattern + entropy). When the vault daemon is not running, heuristic-only redaction still works using compiled-in rules.

**Architecture:** A new `tcb-core::heuristic` module owns gitleaks rule parsing, RegexSet compilation, and entropy scoring. Rules are loaded from a bundled default set (embedded via `include_str!`) with an optional override file at `~/.config/tcb/gitleaks.toml`. Each rule has: id, regex pattern, optional entropy threshold, and optional keyword pre-filter. Keywords are checked first for performance — if a rule has keywords and none appear in the text, that rule's regex is skipped. The `SecretStore::redact()` method gains a second pass that calls `heuristic::scan()` on the already-deterministically-redacted text. Heuristic matches are tagged `[REDACTED:detected-<rule-id>]`. The `redact_output()` function in `capture.rs` is updated to run the combined pipeline (vault deterministic → heuristic), and to fall back to heuristic-only when the vault is unreachable. The protocol gains a `HeuristicRedact` request variant so the daemon can also serve heuristic redaction over the socket.

**Tech Stack:** Rust (2024 edition), existing deps plus: `regex` (for RegexSet + individual Regex), `toml` (for gitleaks TOML parsing), `aho-corasick` (for keyword pre-filtering). All added to `tcb-core`.

**Design doc:** `docs/plans/2026-03-09-tcb-v2-design.md`

**Phase 5 verification criteria (from design doc):**
- `tcb run test-pane "echo AKIAIOSFODNN7EXAMPLE"` redacts the AWS key even without it being in the vault
- Deterministic redaction still works and runs first (vault-stored secrets tagged as `[REDACTED:<name>]`)
- Heuristic matches tagged as `[REDACTED:detected-<rule-id>]`
- When vault is not running, heuristic redaction still works

**Key Phase 4 decisions to preserve:**
- Protocol uses PascalCase serde tags (adjacently tagged: `{"method": "...", "params": {...}}`)
- Redaction happens at CLI boundary (`run.rs`, `poll.rs`, `await_cmd.rs`), not inside handle/capture internals
- Vault client in `tcb-core` uses sync `UnixStream`, daemon uses tokio async
- `redact_output()` in `capture.rs` gracefully degrades (no vault = no deterministic redaction, count=0)

---

## Project Structure Changes

```
src/cli/
  crates/
    tcb-core/
      Cargo.toml                       # MODIFY: add regex, toml, aho-corasick deps
      src/
        lib.rs                         # MODIFY: add pub mod heuristic;
        heuristic/
          mod.rs                       # CREATE: public API, re-exports
          rules.rs                     # CREATE: gitleaks TOML parsing, Rule struct
          scanner.rs                   # CREATE: RegexSet compilation, keyword pre-filter, scan()
          entropy.rs                   # CREATE: Shannon entropy calculator
          defaults.rs                  # CREATE: embedded default gitleaks rules (include_str!)
        capture.rs                     # MODIFY: update redact_output() for combined pipeline
        vault.rs                       # MODIFY: add heuristic_redact() method to VaultClient
    tcb-vault/
      src/
        main.rs                        # MODIFY: handle HeuristicRedact request
        store.rs                       # MODIFY: add combined redact method using heuristic scanner
        protocol.rs                    # MODIFY: add HeuristicRedact request variant
    tcb/
      tests/
        integration/
          main.rs                      # MODIFY: add mod test_heuristic;
          test_heuristic.rs            # CREATE: heuristic redaction integration tests
  data/
    gitleaks.toml                      # CREATE: bundled default gitleaks rules (subset)
```

---

## Task 1: Add dependencies to `tcb-core`

**Files:**
- Modify: `src/cli/crates/tcb-core/Cargo.toml`

- [ ] **Step 1: Add regex, toml, and aho-corasick to tcb-core dependencies**

In `src/cli/crates/tcb-core/Cargo.toml`, add these dependencies:

```toml
regex = "1"
toml = "0.8"
aho-corasick = "1"
```

The `[dependencies]` section should become:

```toml
[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
nix = { version = "0.29", features = ["user"] }
regex = "1"
toml = "0.8"
aho-corasick = "1"
```

- [ ] **Step 2: Verify it compiles**

Run: `cd src/cli && cargo check -p tcb-core`
Expected: compiles with no errors

- [ ] **Step 3: Commit**

```bash
git add src/cli/crates/tcb-core/Cargo.toml src/cli/Cargo.lock
git commit -m "deps: add regex, toml, aho-corasick to tcb-core for heuristic redaction"
```

---

## Task 2: Shannon entropy calculator

**Files:**
- Create: `src/cli/crates/tcb-core/src/heuristic/entropy.rs`
- Create: `src/cli/crates/tcb-core/src/heuristic/mod.rs`
- Modify: `src/cli/crates/tcb-core/src/lib.rs`

- [ ] **Step 1: Create the heuristic module with mod.rs**

Create `src/cli/crates/tcb-core/src/heuristic/mod.rs`:

```rust
pub mod entropy;
```

- [ ] **Step 2: Register the module in lib.rs**

In `src/cli/crates/tcb-core/src/lib.rs`, add:

```rust
pub mod heuristic;
```

- [ ] **Step 3: Write entropy tests first**

Create `src/cli/crates/tcb-core/src/heuristic/entropy.rs`:

```rust
/// Calculate Shannon entropy (bits per character) for a string.
/// Returns 0.0 for empty strings.
pub fn shannon_entropy(s: &str) -> f64 {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_string() {
        assert_eq!(shannon_entropy(""), 0.0);
    }

    #[test]
    fn single_char() {
        assert_eq!(shannon_entropy("a"), 0.0);
    }

    #[test]
    fn repeated_char() {
        assert_eq!(shannon_entropy("aaaaaaa"), 0.0);
    }

    #[test]
    fn two_equal_chars() {
        // "ab" → each char has p=0.5 → H = -2*(0.5*log2(0.5)) = 1.0
        let h = shannon_entropy("ab");
        assert!((h - 1.0).abs() < 0.001, "expected ~1.0, got {h}");
    }

    #[test]
    fn four_equal_chars() {
        // "abcd" → each p=0.25 → H = -4*(0.25*log2(0.25)) = 2.0
        let h = shannon_entropy("abcd");
        assert!((h - 2.0).abs() < 0.001, "expected ~2.0, got {h}");
    }

    #[test]
    fn password_low_entropy() {
        // "password" has moderate entropy (~2.75 bits)
        let h = shannon_entropy("password");
        assert!(h < 3.0, "expected <3.0, got {h}");
        assert!(h > 2.0, "expected >2.0, got {h}");
    }

    #[test]
    fn high_entropy_random() {
        // A random-looking base64 string should have high entropy (>4.0)
        let h = shannon_entropy("aB3xK9mP7nQ2wR5tY8uI4oL6jH1gF0e");
        assert!(h > 4.0, "expected >4.0, got {h}");
    }

    #[test]
    fn aws_key_entropy() {
        // AKIAIOSFODNN7EXAMPLE — uppercase + digits, moderate entropy
        let h = shannon_entropy("AKIAIOSFODNN7EXAMPLE");
        assert!(h > 3.0, "expected >3.0, got {h}");
    }
}
```

- [ ] **Step 4: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tcb-core heuristic::entropy -- --nocapture`
Expected: FAIL (todo! panics)

- [ ] **Step 5: Implement shannon_entropy**

Replace the `todo!()` body in `shannon_entropy`:

```rust
/// Calculate Shannon entropy (bits per character) for a string.
/// Returns 0.0 for empty strings.
pub fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }

    let len = s.len() as f64;
    let mut counts = [0u32; 256];
    for &b in s.as_bytes() {
        counts[b as usize] += 1;
    }

    let mut entropy = 0.0;
    for &count in &counts {
        if count > 0 {
            let p = count as f64 / len;
            entropy -= p * p.log2();
        }
    }

    entropy
}
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tcb-core heuristic::entropy -- --nocapture`
Expected: all 8 tests pass

- [ ] **Step 7: Commit**

```bash
git add src/cli/crates/tcb-core/src/heuristic/ src/cli/crates/tcb-core/src/lib.rs
git commit -m "feat: add Shannon entropy calculator for heuristic secret detection"
```

---

## Task 3: Gitleaks TOML rule parser

**Files:**
- Create: `src/cli/crates/tcb-core/src/heuristic/rules.rs`
- Modify: `src/cli/crates/tcb-core/src/heuristic/mod.rs`

- [ ] **Step 1: Add rules module to mod.rs**

Update `src/cli/crates/tcb-core/src/heuristic/mod.rs`:

```rust
pub mod entropy;
pub mod rules;
```

- [ ] **Step 2: Write rule parsing tests first**

Create `src/cli/crates/tcb-core/src/heuristic/rules.rs`:

```rust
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

/// Parse gitleaks TOML content into a list of Rules.
/// Invalid rules (e.g. missing id or regex) are silently skipped.
pub fn parse_gitleaks_toml(toml_content: &str) -> Vec<Rule> {
    todo!()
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
```

- [ ] **Step 3: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tcb-core heuristic::rules -- --nocapture`
Expected: FAIL (todo! panics)

- [ ] **Step 4: Implement parse_gitleaks_toml**

Replace the `todo!()` body:

```rust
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
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tcb-core heuristic::rules -- --nocapture`
Expected: all 7 tests pass

- [ ] **Step 6: Commit**

```bash
git add src/cli/crates/tcb-core/src/heuristic/rules.rs src/cli/crates/tcb-core/src/heuristic/mod.rs
git commit -m "feat: add gitleaks TOML rule parser"
```

---

## Task 4: Bundle default gitleaks rules

**Files:**
- Create: `src/cli/data/gitleaks.toml`
- Create: `src/cli/crates/tcb-core/src/heuristic/defaults.rs`
- Modify: `src/cli/crates/tcb-core/src/heuristic/mod.rs`

- [ ] **Step 1: Create a curated subset of gitleaks rules**

Create `src/cli/data/gitleaks.toml`. This is a curated subset of the full gitleaks config (~40 high-value rules focused on common secrets seen in terminal output). Include rules for:

- AWS access keys (`AKIA...`, `ASIA...`)
- AWS secret keys
- GitHub tokens (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`)
- GitLab tokens (`glpat-`)
- Slack tokens (`xoxb-`, `xoxp-`, `xoxs-`, `xapp-`)
- Google API keys (`AIza`)
- Generic API keys/tokens/secrets/passwords (context-aware patterns with entropy)
- Private keys (`-----BEGIN.*PRIVATE KEY-----`)
- JWT tokens (`eyJ`)
- npm tokens
- PyPI tokens
- Heroku API keys
- Stripe API keys (`sk_live_`, `rk_live_`)
- Twilio API keys
- SendGrid API keys (`SG.`)
- DigitalOcean tokens (`dop_v1_`, `doo_v1_`)
- Hashicorp Terraform/Vault tokens
- Azure secrets
- GCP service account keys

Fetch the latest gitleaks.toml from the gitleaks repo (https://raw.githubusercontent.com/gitleaks/gitleaks/master/config/gitleaks.toml) and extract the rules listed above. Keep the original `id`, `description`, `regex`, `entropy`, and `keywords` fields. Drop `path`, `secretGroup`, `allowlists`, and `stopwords` (not applicable to terminal output scanning).

The file should have a header comment:

```toml
# TCB heuristic redaction rules
# Curated subset of gitleaks rules for terminal output scanning.
# Source: https://github.com/gitleaks/gitleaks
# To override: place a custom gitleaks.toml at ~/.config/tcb/gitleaks.toml

[[rules]]
id = "aws-access-key-id"
description = "AWS Access Key ID"
regex = '''(?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z0-9]{16}'''
keywords = ["akia", "asia", "abia", "acca", "a3t"]

# ... remaining rules ...
```

- [ ] **Step 2: Create defaults.rs with embedded rules**

Create `src/cli/crates/tcb-core/src/heuristic/defaults.rs`:

```rust
/// The bundled default gitleaks rules, embedded at compile time.
pub const DEFAULT_RULES_TOML: &str = include_str!("../../../../data/gitleaks.toml");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heuristic::rules::parse_gitleaks_toml;

    #[test]
    fn default_rules_parse_successfully() {
        let rules = parse_gitleaks_toml(DEFAULT_RULES_TOML);
        // We should have at least 20 rules in our curated set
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
```

- [ ] **Step 3: Add defaults to mod.rs**

Update `src/cli/crates/tcb-core/src/heuristic/mod.rs`:

```rust
pub mod defaults;
pub mod entropy;
pub mod rules;
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tcb-core heuristic::defaults -- --nocapture`
Expected: all 4 tests pass

- [ ] **Step 5: Commit**

```bash
git add src/cli/data/gitleaks.toml src/cli/crates/tcb-core/src/heuristic/defaults.rs src/cli/crates/tcb-core/src/heuristic/mod.rs
git commit -m "feat: bundle curated gitleaks rules for heuristic redaction"
```

---

## Task 5: Heuristic scanner (RegexSet compilation + keyword pre-filter + entropy)

**Files:**
- Create: `src/cli/crates/tcb-core/src/heuristic/scanner.rs`
- Modify: `src/cli/crates/tcb-core/src/heuristic/mod.rs`

This is the core scanning engine. It compiles rules into a `RegexSet` for fast multi-pattern matching, uses `AhoCorasick` for keyword pre-filtering, and applies entropy thresholds to eliminate false positives.

- [ ] **Step 1: Add scanner to mod.rs and define the public API**

Update `src/cli/crates/tcb-core/src/heuristic/mod.rs`:

```rust
pub mod defaults;
pub mod entropy;
pub mod rules;
pub mod scanner;

pub use scanner::{HeuristicScanner, ScanMatch};
```

- [ ] **Step 2: Write scanner tests first**

Create `src/cli/crates/tcb-core/src/heuristic/scanner.rs`:

```rust
use aho_corasick::AhoCorasick;
use regex::Regex;

use super::entropy::shannon_entropy;
use super::rules::Rule;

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

impl HeuristicScanner {
    /// Compile a set of rules into a scanner. Rules with invalid regexes are
    /// silently skipped (logged to stderr).
    pub fn new(rules: &[Rule]) -> Self {
        todo!()
    }

    /// Load the scanner from the bundled default rules, with an optional
    /// override file at `~/.config/tcb/gitleaks.toml`. If the override file
    /// exists and parses, it completely replaces the defaults.
    pub fn from_defaults() -> Self {
        todo!()
    }

    /// Scan text for heuristic matches. Returns all matches found.
    /// Each match includes the rule ID and the matched text.
    pub fn scan(&self, text: &str) -> Vec<ScanMatch> {
        todo!()
    }

    /// Apply heuristic redaction to text. Replaces matched secrets with
    /// `[REDACTED:detected-<rule-id>]`. Returns the redacted text and count
    /// of replacements.
    pub fn redact(&self, text: &str) -> (String, u32) {
        todo!()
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
        let scanner = HeuristicScanner::new(&[aws_key_rule()]);
        // The regex would match this pattern but "akia"/"asia"/etc keywords
        // aren't present, so keyword pre-filter should skip.
        // Wait — actually "AKIA" is in the text so keyword "akia" WILL match (case insensitive).
        // Let's test with a rule that has irrelevant keywords.
        let rule = Rule {
            id: "test-rule".into(),
            description: "test".into(),
            regex: r"SECRET[0-9]{4}".into(),
            entropy: None,
            keywords: vec!["xyznotpresent".into()],
        };
        let scanner = HeuristicScanner::new(&[rule]);
        let matches = scanner.scan("the code is SECRET1234");
        // Keyword "xyznotpresent" not in text, so regex should be skipped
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
            // Match any 20+ alphanumeric string after "token="
            regex: r"(?i)token=([A-Za-z0-9]{20,})".into(),
            entropy: Some(3.0),
            keywords: vec!["token".into()],
        };
        let scanner = HeuristicScanner::new(&[rule]);
        // Low entropy: repeated characters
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
        // High entropy random string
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
```

- [ ] **Step 3: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tcb-core heuristic::scanner -- --nocapture`
Expected: FAIL (todo! panics)

- [ ] **Step 4: Implement HeuristicScanner::new**

Replace the `new` todo:

```rust
impl HeuristicScanner {
    /// Compile a set of rules into a scanner. Rules with invalid regexes are
    /// silently skipped (logged to stderr).
    pub fn new(rules: &[Rule]) -> Self {
        let compiled: Vec<CompiledRule> = rules
            .iter()
            .filter_map(|rule| {
                let regex = match Regex::new(&rule.regex) {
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
                    // AhoCorasick with case-insensitive matching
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
```

- [ ] **Step 5: Implement from_defaults**

```rust
    /// Load the scanner from the bundled default rules, with an optional
    /// override file at `~/.config/tcb/gitleaks.toml`. If the override file
    /// exists and parses, it completely replaces the defaults.
    pub fn from_defaults() -> Self {
        use super::defaults::DEFAULT_RULES_TOML;
        use super::rules::parse_gitleaks_toml;

        // Check for user override
        let override_path = dirs_path("gitleaks.toml");
        let toml_content = if let Some(path) = override_path {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let rules = parse_gitleaks_toml(&content);
                if !rules.is_empty() {
                    return Self::new(&rules);
                }
            }
            // Fall through to defaults on read/parse failure
            DEFAULT_RULES_TOML
        } else {
            DEFAULT_RULES_TOML
        };

        let rules = parse_gitleaks_toml(toml_content);
        Self::new(&rules)
    }
```

Add this helper at the module level (above `impl HeuristicScanner`):

```rust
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
```

- [ ] **Step 6: Implement scan**

```rust
    /// Scan text for heuristic matches. Returns all matches found.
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
```

- [ ] **Step 7: Implement redact**

```rust
    /// Apply heuristic redaction to text. Replaces matched secrets with
    /// `[REDACTED:detected-<rule-id>]`. Returns the redacted text and count.
    /// Longer matches are replaced first to avoid partial masking.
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
```

- [ ] **Step 8: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tcb-core heuristic::scanner -- --nocapture`
Expected: all 14 tests pass

- [ ] **Step 9: Commit**

```bash
git add src/cli/crates/tcb-core/src/heuristic/scanner.rs src/cli/crates/tcb-core/src/heuristic/mod.rs
git commit -m "feat: add heuristic scanner with keyword pre-filter and entropy"
```

---

## Task 6: Combined redaction in SecretStore

**Files:**
- Modify: `src/cli/crates/tcb-vault/src/store.rs`
- Modify: `src/cli/crates/tcb-vault/Cargo.toml`

The `SecretStore::redact()` method currently does deterministic-only. Add a `redact_combined()` method that runs deterministic first, then heuristic second. The heuristic scanner is constructed once and stored as a field on `SecretStore` to avoid re-parsing TOML and recompiling regexes on every redaction call.

- [ ] **Step 1: Add tcb-core dependency to tcb-vault**

In `src/cli/crates/tcb-vault/Cargo.toml`, add:

```toml
tcb-core = { path = "../tcb-core" }
```

- [ ] **Step 2: Add the heuristic scanner field to SecretStore**

In `src/cli/crates/tcb-vault/src/store.rs`, add the scanner field:

```rust
use tcb_core::heuristic::HeuristicScanner;

pub struct SecretStore {
    secrets: HashMap<String, Secret>,
    scanner: HeuristicScanner,
}

impl SecretStore {
    pub fn new() -> Self {
        Self {
            secrets: HashMap::new(),
            scanner: HeuristicScanner::from_defaults(),
        }
    }
```

- [ ] **Step 3: Write tests for combined redaction**

Add these tests to the `mod tests` block in `src/cli/crates/tcb-vault/src/store.rs`:

```rust
    #[test]
    fn redact_combined_deterministic_first() {
        let mut store = SecretStore::new();
        // Store a secret that happens to look like an AWS key
        store.store("my-aws-key", "AKIAIOSFODNN7EXAMPLE", vec![], None);
        let (redacted, det_count, heur_count) =
            store.redact_combined("found AKIAIOSFODNN7EXAMPLE here");
        // Deterministic should catch it with the specific name
        assert_eq!(redacted, "found [REDACTED:my-aws-key] here");
        assert_eq!(det_count, 1);
        // Heuristic should NOT double-redact (the value is already replaced)
        assert_eq!(heur_count, 0);
    }

    #[test]
    fn redact_combined_heuristic_catches_unknown() {
        let store = SecretStore::new();
        let (redacted, det_count, heur_count) =
            store.redact_combined("found AKIAIOSFODNN7EXAMPLE here");
        assert_eq!(det_count, 0);
        assert!(heur_count > 0);
        assert!(redacted.contains("[REDACTED:detected-"));
        assert!(!redacted.contains("AKIAIOSFODNN7EXAMPLE"));
    }

    #[test]
    fn redact_combined_both_layers() {
        let mut store = SecretStore::new();
        store.store("db-pw", "hunter2", vec![], None);
        // Text has a vault secret AND an unknown AWS key
        let text = "pw=hunter2 key=AKIAIOSFODNN7EXAMPLE";
        let (redacted, det_count, heur_count) = store.redact_combined(text);
        assert!(redacted.contains("[REDACTED:db-pw]"));
        assert!(redacted.contains("[REDACTED:detected-"));
        assert_eq!(det_count, 1);
        assert!(heur_count > 0);
    }
```

- [ ] **Step 4: Run tests to verify they fail**

Run: `cd src/cli && cargo test -p tcb-vault store::tests::redact_combined -- --nocapture`
Expected: FAIL (method doesn't exist)

- [ ] **Step 5: Implement redact_combined**

Add to the `impl SecretStore` block in `store.rs`:

```rust
    /// Combined redaction: deterministic first, then heuristic.
    /// Returns (redacted_text, deterministic_count, heuristic_count).
    pub fn redact_combined(&self, text: &str) -> (String, u32, u32) {
        // Phase 1: deterministic (exact match against vault)
        let (after_det, det_count) = self.redact(text);

        // Phase 2: heuristic (pattern + entropy) using cached scanner
        let (after_heur, heur_count) = self.scanner.redact(&after_det);

        (after_heur, det_count, heur_count)
    }
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cd src/cli && cargo test -p tcb-vault store::tests::redact_combined -- --nocapture`
Expected: all 3 tests pass

- [ ] **Step 7: Commit**

```bash
git add src/cli/crates/tcb-vault/src/store.rs src/cli/crates/tcb-vault/Cargo.toml src/cli/Cargo.lock
git commit -m "feat: add combined deterministic+heuristic redaction to SecretStore"
```

---

## Task 7: Update vault protocol and daemon for combined redaction

**Files:**
- Modify: `src/cli/crates/tcb-vault/src/protocol.rs`
- Modify: `src/cli/crates/tcb-vault/src/main.rs`

The existing `Redact` request returns deterministic-only redaction. Update `Redact` to use the combined pipeline, and update the response to include both counts.

- [ ] **Step 1: Update ResponseData to include heuristic count**

In `src/cli/crates/tcb-vault/src/protocol.rs`, update the `Redacted` variant:

```rust
    Redacted { text: String, count: u32, heuristic_count: u32 },
```

Also update the corresponding type in `src/cli/crates/tcb-core/src/vault.rs`:

```rust
    Redacted { text: String, count: u32, heuristic_count: u32 },
```

- [ ] **Step 2: Update the Redact handler in main.rs**

In `src/cli/crates/tcb-vault/src/main.rs`, update the `Request::Redact` handler:

```rust
        Request::Redact { text } => {
            let s = store.lock().await;
            let (redacted, det_count, heur_count) = s.redact_combined(&text);
            Response::ok_with(ResponseData::Redacted {
                text: redacted,
                count: det_count,
                heuristic_count: heur_count,
            })
        }
```

- [ ] **Step 3: Update VaultClient::redact in vault.rs to return both counts**

In `src/cli/crates/tcb-core/src/vault.rs`, update the `redact` method:

```rust
    pub fn redact(&mut self, text: String) -> Result<(String, u32, u32)> {
        match self.ok_response(&Request::Redact { text })? {
            Some(ResponseData::Redacted {
                text,
                count,
                heuristic_count,
            }) => Ok((text, count, heuristic_count)),
            _ => Err(TcbError::VaultError(
                "unexpected response from redact".into(),
            )),
        }
    }
```

- [ ] **Step 4: Update protocol roundtrip tests**

In `src/cli/crates/tcb-vault/src/protocol.rs`, add a test for the updated response:

```rust
    #[test]
    fn response_redacted_roundtrip() {
        let resp = Response::ok_with(ResponseData::Redacted {
            text: "redacted output".into(),
            count: 1,
            heuristic_count: 2,
        });
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(resp, parsed);
    }
```

- [ ] **Step 5: Verify all tests pass**

Run: `cd src/cli && cargo test`
Expected: all tests pass (some existing tests may need `heuristic_count` field added)

- [ ] **Step 6: Commit**

```bash
git add src/cli/crates/tcb-vault/src/protocol.rs src/cli/crates/tcb-vault/src/main.rs src/cli/crates/tcb-core/src/vault.rs
git commit -m "feat: update vault protocol for combined redaction with heuristic counts"
```

---

## Task 8: Update `redact_output()` for combined pipeline + vault-free fallback

**Files:**
- Modify: `src/cli/crates/tcb-core/src/capture.rs`

The key change: when the vault is running, use it for combined redaction. When it's not, fall back to heuristic-only (no deterministic redaction without vault).

- [ ] **Step 1: Write test for heuristic fallback**

Add to the existing `mod tests` in `capture.rs`:

```rust
    #[test]
    fn test_redact_output_heuristic_fallback() {
        // When vault is not running, heuristic should still catch AWS keys
        // (This test doesn't require a running vault)
        let text = "key is AKIAIOSFODNN7EXAMPLE";
        let (redacted, count) = redact_output(text);
        // Heuristic should catch it even without vault
        assert!(
            !redacted.contains("AKIAIOSFODNN7EXAMPLE"),
            "AWS key should be redacted even without vault"
        );
        assert!(count > 0);
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cd src/cli && cargo test -p tcb-core capture::tests::test_redact_output_heuristic_fallback -- --nocapture`
Expected: FAIL (current fallback returns text unmodified)

- [ ] **Step 3: Update redact_output for combined pipeline**

Replace the `redact_output` function in `capture.rs`:

```rust
/// Apply redaction to captured output.
/// When vault is running: deterministic (exact match) first, then heuristic (pattern + entropy).
/// When vault is not running: heuristic-only fallback.
/// Returns the redacted text and total count of replacements.
pub fn redact_output(text: &str) -> (String, u32) {
    // Try vault-based combined redaction first
    match crate::vault::VaultClient::connect() {
        Ok(mut client) => {
            match client.redact(text.to_string()) {
                Ok((redacted, det_count, heur_count)) => {
                    (redacted, det_count + heur_count)
                }
                Err(_) => {
                    // Vault connection succeeded but redact failed — fall back to heuristic
                    heuristic_only_redact(text)
                }
            }
        }
        Err(_) => {
            // No vault running — heuristic-only fallback
            heuristic_only_redact(text)
        }
    }
}

/// Heuristic-only redaction using compiled-in gitleaks rules.
fn heuristic_only_redact(text: &str) -> (String, u32) {
    let scanner = crate::heuristic::HeuristicScanner::from_defaults();
    scanner.redact(text)
}
```

- [ ] **Step 4: Run all capture tests**

Run: `cd src/cli && cargo test -p tcb-core capture -- --nocapture`
Expected: all tests pass including the new heuristic fallback test

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tcb-core/src/capture.rs
git commit -m "feat: combined redaction pipeline with heuristic-only fallback"
```

---

## Task 9: Integration tests

**Files:**
- Create: `src/cli/crates/tcb/tests/integration/test_heuristic.rs`
- Modify: `src/cli/crates/tcb/tests/integration/main.rs`

These tests verify end-to-end heuristic redaction through the CLI.

- [ ] **Step 1: Add the test module**

In `src/cli/crates/tcb/tests/integration/main.rs`, add:

```rust
mod test_heuristic;
```

- [ ] **Step 2: Write integration tests**

Create `src/cli/crates/tcb/tests/integration/test_heuristic.rs`:

```rust
//! Integration tests for heuristic redaction.
//!
//! These tests verify that heuristic redaction works through the full
//! CLI pipeline. They require tmux to be running with a marked pane.

use std::process::Command;

/// Helper to run tcb and return stdout.
fn tcb(args: &[&str]) -> String {
    let bin = env!("CARGO_BIN_EXE_tcb");
    let output = Command::new(bin)
        .args(args)
        .output()
        .expect("failed to run tcb");
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Helper to run tcb and return exit code.
fn tcb_status(args: &[&str]) -> i32 {
    let bin = env!("CARGO_BIN_EXE_tcb");
    let output = Command::new(bin)
        .args(args)
        .output()
        .expect("failed to run tcb");
    output.status.code().unwrap_or(-1)
}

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
    let matches = scanner.scan("token=ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefgh");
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

// Note: Full end-to-end tests (tcb run with heuristic redaction) require
// tmux to be running with a marked pane. These are covered by manual
// verification per the Phase 5 verification criteria in the design doc:
//   tcb run test-pane "echo AKIAIOSFODNN7EXAMPLE"
//   → output contains [REDACTED:detected-aws-access-key-id]
```

- [ ] **Step 3: Verify tests pass**

Run: `cd src/cli && cargo test -p tcb test_heuristic -- --nocapture`
Expected: all 6 tests pass

- [ ] **Step 4: Run the full test suite**

Run: `cd src/cli && cargo test`
Expected: all tests pass across all crates

- [ ] **Step 5: Commit**

```bash
git add src/cli/crates/tcb/tests/integration/test_heuristic.rs src/cli/crates/tcb/tests/integration/main.rs
git commit -m "test: add integration tests for heuristic redaction"
```

---

## Task 10: Verify Phase 5 criteria end-to-end

This is a manual verification step. Requires tmux running with a marked pane.

- [ ] **Step 1: Build the project**

Run: `cd src/cli && cargo build`

- [ ] **Step 2: Verify heuristic redaction of AWS key (no vault)**

Make sure the vault daemon is NOT running. Then:

```bash
tcb run test-pane "echo AKIAIOSFODNN7EXAMPLE"
```

Expected: output contains `[REDACTED:detected-aws-access-key-id]`, NOT `AKIAIOSFODNN7EXAMPLE`. The `redacted` count should be > 0.

- [ ] **Step 3: Verify deterministic still runs first (with vault)**

```bash
echo "AKIAIOSFODNN7EXAMPLE" | tcb vault store my-aws-key --pane test --ttl 5m
tcb run test-pane "echo AKIAIOSFODNN7EXAMPLE"
```

Expected: output contains `[REDACTED:my-aws-key]` (deterministic tag, not `detected-aws-access-key-id`).

- [ ] **Step 4: Verify combined pipeline**

```bash
tcb run test-pane "echo AKIAIOSFODNN7EXAMPLE ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefgh"
```

Expected: AWS key redacted as `[REDACTED:my-aws-key]` (deterministic), GitHub token redacted as `[REDACTED:detected-github-...]` (heuristic).

- [ ] **Step 5: Clean up**

```bash
tcb vault purge my-aws-key
```
