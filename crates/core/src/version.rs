use regex::Regex;
use std::cmp::Ordering;
use std::sync::OnceLock;

pub fn normalize_version(value: &str) -> Option<String> {
    let re = version_regex();
    let caps = re.captures(value.trim())?;
    Some(caps.get(1)?.as_str().to_string())
}

pub fn compare_versions(a: &str, b: &str) -> i32 {
    let left: Vec<i64> = normalize_version(a)
        .map(|v| v.split('.').filter_map(|s| s.parse().ok()).collect())
        .unwrap_or_else(|| vec![0]);
    let right: Vec<i64> = normalize_version(b)
        .map(|v| v.split('.').filter_map(|s| s.parse().ok()).collect())
        .unwrap_or_else(|| vec![0]);
    let length = left.len().max(right.len());
    for index in 0..length {
        let l = *left.get(index).unwrap_or(&0);
        let r = *right.get(index).unwrap_or(&0);
        if l != r {
            return if l > r { 1 } else { -1 };
        }
    }
    0
}

pub fn cmp_versions(a: &str, b: &str) -> Ordering {
    match compare_versions(a, b) {
        1 => Ordering::Greater,
        -1 => Ordering::Less,
        _ => Ordering::Equal,
    }
}

fn version_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^v?(\d+(?:\.\d+)*)$").unwrap())
}
