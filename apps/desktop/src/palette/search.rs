//! Queries are already trimmed and lowercase. Match ASCII in place, and use
//! Rust's full string lowercasing for Unicode (including contextual mappings).
use std::borrow::Cow;

fn field(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(text.to_lowercase())
    }
}

fn find(text: &str, query: &str) -> Option<usize> {
    text.as_bytes()
        .windows(query.len())
        .position(|part| part.eq_ignore_ascii_case(query.as_bytes()))
}

pub(super) fn title_rank(title: &str, query: &str) -> u8 {
    if query.is_empty() {
        return 0;
    }
    let title = field(title);
    match find(&title, query) {
        Some(0) if title.len() == query.len() => 0,
        Some(0) => 1,
        Some(_) => 2,
        None => 3,
    }
}

pub(super) fn exact(text: &str, query: &str) -> bool {
    if query.is_empty() {
        text.is_empty()
    } else {
        field(text).eq_ignore_ascii_case(query)
    }
}

pub(super) fn matches_any(query: &str, text: &str) -> bool {
    let text = field(text);
    query
        .split_whitespace()
        .any(|word| find(&text, word).is_some())
}

pub(super) fn matches_terms<const N: usize>(query: &str, fields: &[&str; N]) -> bool {
    if query.is_empty() {
        return true;
    }
    // Whitespace separates terms as well as fields, so no term can span
    // two fields. Avoid allocating a joined search string for every row.
    let fields = fields.map(field);
    query
        .split_whitespace()
        .all(|word| fields.iter().any(|text| find(text, word).is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_field_search_and_title_order_preserve_unicode_lowercasing() {
        assert!(matches_terms(
            "ssh   résumé shell",
            &["Open Shell", "Résumé", "ssh"]
        ));
        assert!(!matches_terms("openshell", &["Open", "Shell"]));
        assert!(exact("ΟΣ", "ος"));
        assert_eq!(title_rank("İ", "i\u{307}"), 0);
        assert_eq!(title_rank("Open Terminal", "open"), 1);
        assert_eq!(title_rank("Open Terminal", "term"), 2);
        assert_eq!(title_rank("Open Terminal", "shell"), 3);
    }
}
