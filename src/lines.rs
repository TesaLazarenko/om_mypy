// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! Places in a file as mypy counts them.

use ruff_text_size::{Ranged, TextSize};

/// A part of a file: the lines and the columns of its start and of its end.
pub(crate) type Span = (usize, usize, usize, usize);

/// Where the lines of a file begin.
pub(crate) struct Lines<'t> {
    text: &'t str,
    starts: Vec<usize>,
}

impl<'t> Lines<'t> {
    pub(crate) fn new(text: &'t str) -> Self {
        let ends = text.match_indices('\n').map(|(at, _)| at + 1);
        Self {
            text,
            starts: std::iter::once(0).chain(ends).collect(),
        }
    }

    pub(crate) fn line(&self, at: TextSize) -> usize {
        self.starts.partition_point(|start| *start <= at.to_usize())
    }

    /// The line and the column.
    pub(crate) fn place(&self, at: TextSize) -> (usize, usize) {
        let line = self.line(at);
        let start = line
            .checked_sub(1)
            .and_then(|before| self.starts.get(before));
        let start = start.copied().unwrap_or_default();
        (line, self.column(start, at.to_usize()))
    }

    pub(crate) fn span(&self, node: &impl Ranged) -> Span {
        let (line, column) = self.place(node.start());
        let (end_line, end_column) = self.place(node.end());
        (line, column, end_line, end_column)
    }

    /// The parser of mypy counts the letters before the place, takes their number for one of bytes
    /// and counts the letters in these again, so letters of several bytes shift what follows them.
    fn column(&self, start: usize, at: usize) -> usize {
        let before = self.text.get(start..at).unwrap_or_default();
        let rest = self.text.get(start..).unwrap_or_default();
        let line = rest.split('\n').next().unwrap_or_default();
        if line.is_ascii() {
            return before.len();
        }
        let taken = before.chars().count() + 1;
        let whole = |(index, letter): &(usize, char)| index + letter.len_utf8() <= taken;
        let letters = rest.char_indices().take_while(whole).count();
        letters.saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::Lines;

    #[test]
    fn columns_are_those_of_mypy() {
        let column = |text: &str| {
            let at = text.rfind('z').unwrap();
            Lines::new(text).place(at.try_into().unwrap())
        };
        assert_eq!(column("a = 1\nx = \"a\", z"), (2, 9));
        assert_eq!(column("x = \"é\", z"), (1, 8));
        assert_eq!(column("x = \"€€€\", z"), (1, 6));
        assert_eq!(column("x = \"é€😀\", z"), (1, 6));
        assert_eq!(column("y = \"ї\"\nx = 1, z"), (2, 7));
    }
}
