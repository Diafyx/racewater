//! The Flink SQL dialect of sqlparser-rs (ADR 0007).

use std::any::TypeId;

use sqlparser::dialect::{Dialect, GenericDialect};

/// Flink SQL for sqlparser-rs.
///
/// It behaves like sqlparser's generic dialect, the one that parsed the most
/// Flink samples (`compat/syntax/COVERAGE.md`), except where Flink differs.
/// Each difference is a method below with a test.
///
/// sqlparser turns some rules on for the generic dialect by its type, so
/// `dialect` reports the generic dialect's type, as sqlparser documents for
/// dialects that wrap another. The generic dialect's other settings are not
/// copied: each is added when a Flink statement needs it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FlinkDialect;

impl Dialect for FlinkDialect {
    fn dialect(&self) -> TypeId {
        TypeId::of::<GenericDialect>()
    }

    /// Flink quotes identifiers with backticks only (Calcite's `Lex.JAVA`).
    fn is_delimited_identifier_start(&self, ch: char) -> bool {
        ch == '`'
    }

    fn identifier_quote_style(&self, _identifier: &str) -> Option<char> {
        Some('`')
    }

    /// Calcite's identifiers start with a letter, `_` or `$`.
    fn is_identifier_start(&self, ch: char) -> bool {
        ch.is_alphabetic() || ch == '_' || ch == '$'
    }

    /// After the first character, Calcite's identifiers also take digits.
    fn is_identifier_part(&self, ch: char) -> bool {
        self.is_identifier_start(ch) || ch.is_ascii_digit()
    }
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;

    use sqlparser::dialect::{Dialect, GenericDialect};

    use super::FlinkDialect;

    #[test]
    fn behaves_like_the_generic_dialect_by_type() {
        assert_eq!(FlinkDialect.dialect(), TypeId::of::<GenericDialect>());
    }

    #[test]
    fn quotes_identifiers_with_backticks_only() {
        assert!(FlinkDialect.is_delimited_identifier_start('`'));
        assert!(!FlinkDialect.is_delimited_identifier_start('"'));
        assert!(!FlinkDialect.is_delimited_identifier_start('['));
        assert_eq!(FlinkDialect.identifier_quote_style("x"), Some('`'));
    }

    #[test]
    fn identifier_characters_follow_calcite() {
        for ch in ['a', 'Z', '_', '$', 'é'] {
            assert!(FlinkDialect.is_identifier_start(ch), "{ch}");
            assert!(FlinkDialect.is_identifier_part(ch), "{ch}");
        }
        assert!(!FlinkDialect.is_identifier_start('1'));
        assert!(FlinkDialect.is_identifier_part('1'));
        for ch in ['#', '@', '-'] {
            assert!(!FlinkDialect.is_identifier_start(ch), "{ch}");
            assert!(!FlinkDialect.is_identifier_part(ch), "{ch}");
        }
    }
}
