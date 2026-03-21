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
