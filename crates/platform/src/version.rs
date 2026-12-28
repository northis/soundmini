//! Release versions such as `v0.1.18`.

use std::cmp::Ordering;

/// Compare two release tags as dot-separated numbers, ignoring a leading `v`.
pub fn compare_tags(a: &str, b: &str) -> Ordering {
    fn parts(tag: &str) -> Vec<u64> {
        tag.trim_start_matches('v')
            .split(['.', '-', '+'])
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let (mut a, mut b) = (parts(a), parts(b));
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    a.cmp(&b)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare_tags(candidate, current) == Ordering::Greater
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_compared_as_numbers() {
        use Ordering::{Equal, Greater, Less};
        for (a, b, expected) in [
            ("v0.1.10", "0.1.9", Greater),
            ("0.1.0", "v0.1.1", Less),
            ("v0.1.1", "0.1.1", Equal),
            ("0.2", "0.2.0", Equal),
            ("1.0", "0.9.9", Greater),
        ] {
            assert_eq!(compare_tags(a, b), expected, "{a} {b}");
            assert_eq!(is_newer(a, b), expected == Greater, "{a} {b}");
        }
    }
}
