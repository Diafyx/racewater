//! Positions in the SQL text.

/// A position in the SQL text. Lines and columns count from 1, and a column
/// counts characters, not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Location {
    /// The line, from 1.
    pub line: u64,
    /// The column, from 1, in characters.
    pub column: u64,
}

impl Location {
    /// The position at `line` and `column`.
    #[must_use]
    pub const fn new(line: u64, column: u64) -> Self {
        Self { line, column }
    }
}

/// A part of the SQL text, from `start` to `end`. `end` is the position just
/// after the last character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    /// Where the part starts.
    pub start: Location,
    /// Where the part ends.
    pub end: Location,
}

impl Span {
    /// The part from `start` to `end`.
    #[must_use]
    pub const fn new(start: Location, end: Location) -> Self {
        Self { start, end }
    }

    /// The smallest span that covers both spans.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    /// sqlparser marks a node it has no position for with line 0.
    pub(crate) fn from_sqlparser(span: sqlparser::tokenizer::Span) -> Option<Self> {
        (span.start.line > 0).then(|| {
            Self::new(
                Location::new(span.start.line, span.start.column),
                Location::new(span.end.line, span.end.column),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Location, Span};

    #[test]
    fn union_covers_both() {
        let a = Span::new(Location::new(1, 5), Location::new(1, 9));
        let b = Span::new(Location::new(2, 1), Location::new(2, 3));
        assert_eq!(a.union(b), Span::new(a.start, b.end));
        assert_eq!(b.union(a), Span::new(a.start, b.end));
    }

    #[test]
    fn sqlparser_span_without_position_is_none() {
        let empty = sqlparser::tokenizer::Span::empty();
        assert_eq!(Span::from_sqlparser(empty), None);
        let known = sqlparser::tokenizer::Span::new(
            sqlparser::tokenizer::Location::new(2, 4),
            sqlparser::tokenizer::Location::new(2, 8),
        );
        assert_eq!(
            Span::from_sqlparser(known),
            Some(Span::new(Location::new(2, 4), Location::new(2, 8)))
        );
    }
}
