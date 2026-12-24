//! The Flink SQL dialect of sqlparser-rs (ADR 0007).

use std::any::TypeId;

use sqlparser::ast::{Expr, Ident, ObjectName, TrimWhereField};
use sqlparser::dialect::{Dialect, GenericDialect, Precedence};
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::Token;

/// The name sqlparser cannot give an expression prefix, which marks the
/// lower bound of `BETWEEN SYMMETRIC`: see [`FlinkDialect::parse_infix`].
///
/// A prefix that sqlparser reads itself starts with `_`, as in `_utf8'x'`.
pub(crate) const SYMMETRIC: &str = "SYMMETRIC";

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

    /// `TRIM` with Calcite's grammar, which sqlparser reads only in part,
    /// and `SUBSTR`, which Flink calls as a plain function.
    fn parse_prefix(&self, parser: &mut Parser<'_>) -> Option<Result<Expr, ParserError>> {
        if parser.peek_nth_token_ref(1).token != Token::LParen {
            return None;
        }
        let next = parser.peek_token_ref();
        match &next.token {
            Token::Word(w) if w.quote_style.is_none() && w.keyword == Keyword::TRIM => {
                Some(trim(parser))
            }
            Token::Word(w) if w.quote_style.is_none() && w.keyword == Keyword::SUBSTR => {
                let name = ObjectName::from(vec![Ident::with_span(next.span, w.value.clone())]);
                parser.next_token();
                Some(parser.parse_function(name))
            }
            _ => None,
        }
    }

    /// `[NOT] BETWEEN SYMMETRIC` and `[NOT] BETWEEN ASYMMETRIC`, which
    /// sqlparser does not read. sqlparser's tree has no place for
    /// `SYMMETRIC`, so the lower bound is wrapped in a prefix named
    /// `SYMMETRIC`, which the converter takes off again.
    fn parse_infix(
        &self,
        parser: &mut Parser<'_>,
        expr: &Expr,
        _precedence: u8,
    ) -> Option<Result<Expr, ParserError>> {
        let negated = keyword(&parser.peek_token_ref().token) == Some(Keyword::NOT);
        let at = usize::from(negated);
        if keyword(&parser.peek_nth_token_ref(at).token) != Some(Keyword::BETWEEN) {
            return None;
        }
        let symmetric = match keyword(&parser.peek_nth_token_ref(at + 1).token) {
            Some(Keyword::SYMMETRIC) => true,
            Some(Keyword::ASYMMETRIC) => false,
            _ => return None,
        };
        for _ in 0..=at {
            parser.next_token();
        }
        let word = parser.next_token();
        Some(between(
            parser,
            expr,
            negated,
            symmetric.then_some(word.span),
        ))
    }
}

/// The keyword of `token`, if it is a keyword written without quotes.
fn keyword(token: &Token) -> Option<Keyword> {
    match token {
        Token::Word(w) if w.quote_style.is_none() => Some(w.keyword),
        _ => None,
    }
}

/// The bounds of `BETWEEN [A]SYMMETRIC`, after that word, read as sqlparser
/// reads them after `BETWEEN`.
fn between(
    parser: &mut Parser<'_>,
    expr: &Expr,
    negated: bool,
    symmetric: Option<sqlparser::tokenizer::Span>,
) -> Result<Expr, ParserError> {
    let precedence = FlinkDialect.prec_value(Precedence::Between);
    let low = parser.parse_subexpr(precedence)?;
    parser.expect_keyword_is(Keyword::AND)?;
    let high = parser.parse_subexpr(precedence)?;
    let low = match symmetric {
        Some(span) => Expr::Prefixed {
            prefix: Ident::with_span(span, SYMMETRIC),
            value: Box::new(low),
        },
        None => low,
    };
    Ok(Expr::Between {
        expr: Box::new(expr.clone()),
        negated,
        low: Box::new(low),
        high: Box::new(high),
    })
}

/// Calcite's `TRIM`: `TRIM([[BOTH | LEADING | TRAILING] [characters]
/// FROM] x)`, and `TRIM(side x)`, which trims spaces from that side.
/// `FROM` needs a side or characters before it.
fn trim(parser: &mut Parser<'_>) -> Result<Expr, ParserError> {
    parser.next_token();
    parser.expect_token(&Token::LParen)?;
    let side = parser
        .parse_one_of_keywords(&[Keyword::BOTH, Keyword::LEADING, Keyword::TRAILING])
        .map(|side| match side {
            Keyword::LEADING => TrimWhereField::Leading,
            Keyword::TRAILING => TrimWhereField::Trailing,
            _ => TrimWhereField::Both,
        });
    let (characters, expr) = if side.is_some() && parser.parse_keyword(Keyword::FROM) {
        (None, parser.parse_expr()?)
    } else {
        let first = parser.parse_expr()?;
        if parser.parse_keyword(Keyword::FROM) {
            (Some(first), parser.parse_expr()?)
        } else {
            (None, first)
        }
    };
    parser.expect_token(&Token::RParen)?;
    Ok(Expr::Trim {
        expr: Box::new(expr),
        trim_where: side,
        trim_what: characters.map(Box::new),
        trim_characters: None,
    })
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
