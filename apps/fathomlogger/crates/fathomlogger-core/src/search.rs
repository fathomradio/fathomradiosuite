/// Tokens of a logbook search. Letters, digits, `-`, and `/` stay together;
/// everything else separates tokens. The memory store and the FTS5 query builder
/// both start from this split.
pub fn search_tokens(query: &str) -> Vec<String> {
    query
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/'))
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_uppercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_park_and_a_word() {
        assert_eq!(
            search_tokens("  ridge  US-9998 "),
            vec!["RIDGE".to_string(), "US-9998".to_string()]
        );
    }
}
