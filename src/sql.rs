// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The columns that constraints and indexes in SQL name.

/// The words of conditions and indexes that are no columns.
const WORDS: [&str; 41] = [
    "all",
    "and",
    "any",
    "array",
    "asc",
    "between",
    "case",
    "cast",
    "check",
    "collate",
    "current_date",
    "current_timestamp",
    "deferrable",
    "deferred",
    "desc",
    "distinct",
    "else",
    "end",
    "exclude",
    "false",
    "first",
    "ilike",
    "immediate",
    "in",
    "include",
    "initially",
    "interval",
    "is",
    "last",
    "like",
    "not",
    "null",
    "nulls",
    "on",
    "or",
    "similar",
    "then",
    "true",
    "unique",
    "when",
    "where",
];

/// The columns in the definition of a constraint or an index: `CHECK(price > 0)`.
pub(crate) fn columns(definition: &str) -> Vec<String> {
    let tokens = tokens(definition);
    let is_word = |at: usize, word: &str| {
        let token: Option<&String> = tokens.get(at);
        token.is_some_and(|token| token.eq_ignore_ascii_case(word))
    };
    if (0..tokens.len()).any(|at| is_word(at, "select")) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let is_name = token.starts_with(|first: char| first.is_alphabetic() || first == '_');
        let is_part = is_word(at + 1, "(") || is_word(at + 1, ".");
        let before = at.checked_sub(1);
        let is_other = before.is_some_and(|before| {
            let others = [".", ":", "using", "with", "collate", "as"];
            others.iter().any(|other| is_word(before, other))
        });
        let word = token.to_lowercase();
        let is_known = WORDS.contains(&word.as_str()) || matches!(&*word, "using" | "with" | "as");
        if is_name && !is_part && !is_other && !is_known && !word.ends_with("_ops") {
            found.push(token.clone());
        }
    }
    found
}

/// Words and signs; texts are left out.
fn tokens(definition: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut is_open = false;
    // A quote inside a text is doubled, so it closes the text and opens it again.
    for part in definition.split('\'').step_by(2) {
        for character in part.chars() {
            let is_part = character.is_alphanumeric() || character == '_';
            match found.last_mut() {
                Some(word) if is_part && is_open => word.push(character),
                _ if !character.is_whitespace() && character != '"' => {
                    found.push(character.to_string());
                }
                _ => {}
            }
            is_open = is_part;
        }
        is_open = false;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::columns;

    #[test]
    fn columns_are_told_from_other_words() {
        let checked = |text| columns(text).join(" ");
        assert_eq!(checked("unique (code, company_id)"), "code company_id");
        assert_eq!(
            checked("CHECK((kind != 'it''s x' OR day IS NOT NULL) AND char_length(name) = 2)"),
            "kind day name"
        );
        assert_eq!(
            checked("(day::date, COALESCE(\"size\", 0) DESC) WHERE active IS TRUE"),
            "day size active"
        );
        assert_eq!(checked("USING gin (name gin_trgm_ops)"), "name");
        assert_eq!(checked("EXCLUDE USING gist (a WITH =)"), "a");
        assert_eq!(checked("CHECK(a IN (SELECT b FROM c))"), "");
    }
}
