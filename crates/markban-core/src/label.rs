//! Card labels: the `labels` key is one plain value, a comma-separated list of short labels.

use crate::board::LANE_COLORS;

/// The longest label a command accepts, in characters.
pub const MAX_LABEL_LEN: usize = 32;

/// Splits a `labels` value on `,`: items are trimmed, empty ones dropped, duplicates removed
/// (the first wins), order kept.
#[must_use]
pub fn parse_labels(value: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in value.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        if !out.iter().any(|seen| seen == item) {
            out.push(item.to_string());
        }
    }
    out
}

/// Why `label` cannot be written as a label, `None` when it can.
#[must_use]
pub fn label_problem(label: &str) -> Option<&'static str> {
    if label.trim().is_empty() {
        Some("must not be empty")
    } else if label.contains(',') {
        Some("must not contain a comma")
    } else if label.contains(['\n', '\r']) {
        Some("must be one line")
    } else if label.trim().chars().count() > MAX_LABEL_LEN {
        Some("is longer than 32 characters")
    } else {
        None
    }
}

/// FNV-1a, 64 bit: a small stable hash (unlike std's randomized hasher), the same on every
/// platform and version.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A short content fingerprint of a card file: [`fnv1a64`] of its raw bytes as 16 lower-case
/// hex digits. The viewer uses it to tell which cards changed since a browser last saw them.
#[must_use]
pub fn fingerprint(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a64(bytes))
}

/// The named colour (one of [`LANE_COLORS`]) of a label: FNV-1a (64 bit) of its text modulo the
/// number of colours, so the same label has the same colour on every board and in every tool.
#[must_use]
pub fn label_color(label: &str) -> &'static str {
    let hash = fnv1a64(label.as_bytes());
    let count = u64::try_from(LANE_COLORS.len()).unwrap_or(7);
    let index = usize::try_from(hash % count).unwrap_or(0);
    LANE_COLORS.get(index).copied().unwrap_or("slate")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_trims_drops_empties_and_dedupes() {
        assert_eq!(
            parse_labels(" TP,Billing , ,TP,, bug "),
            ["TP", "Billing", "bug"]
        );
        assert!(parse_labels(" , ").is_empty());
    }

    #[test]
    fn colors_are_pinned() {
        assert_eq!(label_color("TP"), "amber");
        assert_eq!(label_color("Billing"), "slate");
        assert_eq!(label_color("bug"), "red");
        assert_eq!(label_color("a"), "teal");
        assert_eq!(label_color("日本"), "violet");
        assert_eq!(label_color(""), "amber");
    }

    #[test]
    fn fingerprint_is_pinned_and_content_based() {
        // FNV-1a test vectors: "" is the offset basis, "a" is af63dc4c8601ec8c.
        assert_eq!(fingerprint(b""), "cbf29ce484222325");
        assert_eq!(fingerprint(b"a"), "af63dc4c8601ec8c");
        assert_ne!(fingerprint(b"title: A\n"), fingerprint(b"title: B\n"));
        assert_eq!(fingerprint(b"x").len(), 16);
    }

    #[test]
    fn problems() {
        assert!(label_problem("ok").is_none());
        assert!(label_problem("  ").is_some());
        assert!(label_problem("a,b").is_some());
        assert!(label_problem("a\nb").is_some());
        assert!(label_problem(&"x".repeat(33)).is_some());
        assert!(label_problem(&"x".repeat(32)).is_none());
    }
}
