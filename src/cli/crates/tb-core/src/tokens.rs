//! Estimated token count for `--report` spills (tranche G).
//!
//! Claude's tokenizer is not public, so this is a documented approximation,
//! not a claim of accuracy — callers should treat `tokens_est` as a rough
//! budget signal, never an exact cost.
//!
//! Measured against Anthropic's `count_tokens` endpoint on real captured
//! terminal content:
//!
//! | Sample                    | Bytes  | Tokens | Bytes/token |
//! |----------------------------|-------|--------|--------------|
//! | Full captured screen       | 10,809 | 2,234 | 4.84 |
//! | Prose lines only           | 9,442  | 2,104 | 4.49 |
//! | Box-drawing chrome only    | 1,346  | 135   | 9.97 |
//!
//! Terminal content runs ~4.8 bytes/token overall, but that is not uniform:
//! chrome (box-drawing borders, progress bars, status glyphs) is roughly
//! twice as byte-efficient as prose, because BPE merges runs of repeated
//! characters. A single flat divisor would be measurably wrong on
//! chrome-heavy screens, so this estimator classifies each line and applies
//! the matching ratio instead.

/// Bytes/token for a line classified as prose-ish (measured).
const PROSE_BYTES_PER_TOKEN: f64 = 4.49;

/// Bytes/token for a line classified as chrome-ish (measured).
const CHROME_BYTES_PER_TOKEN: f64 = 9.97;

/// A line counts as chrome-ish once at least this fraction of its
/// characters are box-drawing/block/geometric glyphs or whitespace.
const CHROME_RATIO_THRESHOLD: f64 = 0.5;

/// Box-drawing, block-element, and geometric-shape glyphs — the Unicode
/// ranges terminal chrome (borders, progress bars, status dots/diamonds)
/// is built from.
fn is_chrome_glyph(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{257F}' | '\u{2580}'..='\u{259F}' | '\u{25A0}'..='\u{25FF}')
}

/// Classify one line as chrome-ish (`true`) or prose-ish (`false`) by the
/// proportion of its characters that are chrome glyphs or whitespace. An
/// empty or all-whitespace line counts as chrome-ish — it's blank padding,
/// not content.
fn is_chrome_line(line: &str) -> bool {
    let total = line.chars().count();
    if total == 0 {
        return true;
    }
    let chrome_chars = line
        .chars()
        .filter(|&c| is_chrome_glyph(c) || c.is_whitespace())
        .count();
    (chrome_chars as f64 / total as f64) >= CHROME_RATIO_THRESHOLD
}

/// Estimate the token count of `text` by splitting into lines, classifying
/// each as chrome-ish or prose-ish, and dividing each bucket's byte total by
/// its measured bytes/token ratio. See the module docs for the ratios and
/// why a single flat divisor isn't used.
///
/// This is an estimate, not an exact count — Claude's tokenizer is not
/// public. Empty input returns 0.
pub fn estimate_tokens(text: &str) -> u64 {
    let mut chrome_bytes: u64 = 0;
    let mut prose_bytes: u64 = 0;

    for line in text.lines() {
        let bytes = line.len() as u64;
        if is_chrome_line(line) {
            chrome_bytes += bytes;
        } else {
            prose_bytes += bytes;
        }
    }

    let tokens = (chrome_bytes as f64 / CHROME_BYTES_PER_TOKEN)
        + (prose_bytes as f64 / PROSE_BYTES_PER_TOKEN);
    tokens.round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prose-only blob: plain sentences, no chrome. Estimate should land
    /// near bytes/4.49 — assert a band, not an exact value, since this is
    /// an estimator, not a tokenizer.
    #[test]
    fn prose_only_lands_near_prose_ratio() {
        let text = "The quick brown fox jumps over the lazy dog.\n\
                     This is a plain sentence describing terminal output.\n\
                     Another line of ordinary prose text for the estimator.\n"
            .repeat(20);
        let bytes = text.len() as f64;
        let expected = bytes / PROSE_BYTES_PER_TOKEN;
        let got = estimate_tokens(&text) as f64;
        let low = expected * 0.7;
        let high = expected * 1.3;
        assert!(
            got >= low && got <= high,
            "prose estimate {got} should be within 30% of {expected} (bytes={bytes})"
        );
    }

    /// Chrome-heavy blob: box-drawing borders and blank padding, no prose.
    /// Estimate should land near bytes/9.97.
    #[test]
    fn chrome_heavy_lands_near_chrome_ratio() {
        let text = "┌────────────────────────────┐\n\
                     │                            │\n\
                     ├────────────────────────────┤\n\
                     │  ▐▐▐▐▐▐▐▐▐▐  ●●●  ◆◆◆  ■■■  │\n\
                     └────────────────────────────┘\n"
            .repeat(20);
        let bytes = text.len() as f64;
        let expected = bytes / CHROME_BYTES_PER_TOKEN;
        let got = estimate_tokens(&text) as f64;
        let low = expected * 0.7;
        let high = expected * 1.3;
        assert!(
            got >= low && got <= high,
            "chrome estimate {got} should be within 30% of {expected} (bytes={bytes})"
        );
    }

    /// Empty blob: no lines, no bytes, no tokens.
    #[test]
    fn empty_blob_is_zero() {
        assert_eq!(estimate_tokens(""), 0);
    }

    /// A mixed blob should land between the two pure ratios, not collapse
    /// to either one — otherwise the per-line classification would be
    /// pointless and a flat divisor would do.
    #[test]
    fn mixed_blob_lands_between_pure_ratios() {
        let chrome_line = "│                            │\n".repeat(10);
        let prose_line = "This is a normal sentence of terminal prose content.\n".repeat(10);
        let text = format!("{chrome_line}{prose_line}");

        let chrome_bytes = chrome_line.len() as f64;
        let prose_bytes = prose_line.len() as f64;
        let all_chrome_estimate = (chrome_bytes + prose_bytes) / CHROME_BYTES_PER_TOKEN;
        let all_prose_estimate = (chrome_bytes + prose_bytes) / PROSE_BYTES_PER_TOKEN;

        let got = estimate_tokens(&text) as f64;
        assert!(
            got > all_chrome_estimate && got < all_prose_estimate,
            "mixed estimate {got} should sit strictly between the pure-chrome ({all_chrome_estimate}) and pure-prose ({all_prose_estimate}) estimates"
        );
    }
}
