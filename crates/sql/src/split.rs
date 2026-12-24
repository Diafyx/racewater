//! Splits a SQL file into statements and parses each one with sqlparser.
//!
//! sqlparser stops at the first error in a file. To report every statement,
//! the file is tokenized once, cut at each `;` that ends a statement, and
//! every statement is parsed on its own. The tokens keep their positions in
//! the file, so errors point into the file.

use sqlparser::ast::Statement;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Token, TokenWithSpan, Tokenizer};

use crate::dialect::FlinkDialect;
use crate::error::Error;
use crate::span::{Location, Span};
use crate::tokens::{Tokens, is_word};

/// One statement of the file as sqlparser read it, with its span and its
/// tokens, or why it could not be read.
pub(crate) type Parsed = Result<(Statement, Span, Tokens), Error>;

/// Parses every statement of `sql`. Empty statements are skipped. If the
/// file cannot be tokenized at all, the result is that one error.
pub(crate) fn parse_statements(sql: &str) -> Vec<Parsed> {
    let tokens = match Tokenizer::new(&FlinkDialect, sql).tokenize_with_location() {
        Ok(tokens) => tokens,
        Err(error) => {
            let at = Location::new(error.location.line, error.location.column);
            return vec![Err(Error::not_supported(
                Span::new(at, at),
                format!(
                    "racewater cannot read this text (sqlparser: {})",
                    error.message
                ),
            ))];
        }
    };
    split(tokens).into_iter().map(parse_one).collect()
}

fn is_blank(token: &Token) -> bool {
    matches!(token, Token::Whitespace(_))
}

/// Cuts the tokens at each `;` that ends a statement. The `;` between
/// `EXECUTE STATEMENT SET BEGIN` and its `END` belong to the statement set.
/// Statements of only whitespace and comments are dropped.
fn split(tokens: Vec<TokenWithSpan>) -> Vec<Vec<TokenWithSpan>> {
    let mut statements = Vec::new();
    let mut current: Vec<TokenWithSpan> = Vec::new();
    let mut in_block = false;
    for token in tokens {
        match &token.token {
            Token::SemiColon if !in_block => {
                statements.push(std::mem::take(&mut current));
                continue;
            }
            Token::EOF => continue,
            t if is_word(t, "BEGIN") => {
                let words: Vec<&Token> = current
                    .iter()
                    .map(|t| &t.token)
                    .filter(|t| !is_blank(t))
                    .collect();
                in_block = words.len() >= 3
                    && is_word(words[words.len() - 3], "EXECUTE")
                    && is_word(words[words.len() - 2], "STATEMENT")
                    && is_word(words[words.len() - 1], "SET");
            }
            t if is_word(t, "END") => in_block = false,
            _ => {}
        }
        current.push(token);
    }
    statements.push(current);
    statements
        .into_iter()
        .filter(|s| s.iter().any(|t| !is_blank(&t.token)))
        .collect()
}

/// The span from the first to the last token that is not whitespace.
fn statement_span(tokens: &[TokenWithSpan]) -> Span {
    let mut solid = tokens.iter().filter(|t| !is_blank(&t.token));
    let first = solid.next().map(|t| t.span);
    let last = solid.next_back().map(|t| t.span).or(first);
    match (
        first.and_then(Span::from_sqlparser),
        last.and_then(Span::from_sqlparser),
    ) {
        (Some(first), Some(last)) => first.union(last),
        _ => Span::new(Location::new(1, 1), Location::new(1, 1)),
    }
}

/// sqlparser ends its messages with " at Line: L, Column: C". The error
/// carries the position itself.
fn without_position(message: &str) -> &str {
    message
        .find(" at Line: ")
        .map_or(message, |at| &message[..at])
}

fn parse_one(tokens: Vec<TokenWithSpan>) -> Parsed {
    let span = statement_span(&tokens);
    let kept = Tokens::new(&tokens);
    let mut parser = Parser::new(&FlinkDialect).with_tokens_with_locations(tokens);
    let result = parser
        .parse_statement()
        .and_then(|statement| match parser.peek_token().token {
            Token::EOF => Ok(statement),
            found => Err(ParserError::ParserError(format!(
                "Expected: end of statement, found: {found}"
            ))),
        });
    result
        .map(|statement| (statement, span, kept))
        .map_err(|error| {
            // The parser stops at the token it could not read.
            let at = Span::from_sqlparser(parser.peek_token().span).unwrap_or(span);
            let message = match &error {
                ParserError::ParserError(m) | ParserError::TokenizerError(m) => without_position(m),
                ParserError::RecursionLimitExceeded => "the statement is nested too deeply",
            };
            Error::not_supported(
                at,
                format!("racewater cannot parse this statement (sqlparser: {message})"),
            )
        })
}

#[cfg(test)]
mod tests {
    use sqlparser::tokenizer::{Token, TokenWithSpan};

    use super::{parse_statements, split, statement_span};
    use crate::span::{Location, Span};

    #[test]
    fn an_end_of_file_token_is_not_part_of_a_statement() {
        let tokens = vec![
            TokenWithSpan::wrap(Token::make_keyword("SELECT")),
            TokenWithSpan::wrap(Token::EOF),
        ];
        let statements = split(tokens);
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].len(), 1);
    }

    #[test]
    fn tokens_without_positions_start_the_file() {
        let start = Location::new(1, 1);
        assert_eq!(statement_span(&[]), Span::new(start, start));
    }

    #[test]
    fn a_statement_nested_too_deeply_is_one_error() {
        let sql = format!("SELECT {}1{}", "(".repeat(100), ")".repeat(100));
        let parsed = parse_statements(&sql);
        assert_eq!(parsed.len(), 1);
        let error = parsed[0].clone().unwrap_err();
        assert_eq!(
            error.message(),
            "racewater cannot parse this statement (sqlparser: the statement is nested too deeply)"
        );
    }

    fn spans(sql: &str) -> Vec<Span> {
        parse_statements(sql)
            .into_iter()
            .map(|parsed| parsed.map_or_else(|e| e.span(), |(_, span, _)| span))
            .collect()
    }

    fn span(a: (u64, u64), b: (u64, u64)) -> Span {
        Span::new(Location::new(a.0, a.1), Location::new(b.0, b.1))
    }

    #[test]
    fn splits_at_semicolons_and_skips_empty_statements() {
        let sql = "SET 'a' = '1';\n\n-- note\n;SELECT 1;\n  SELECT 2  ";
        let parsed = parse_statements(sql);
        assert_eq!(parsed.len(), 3);
        assert!(parsed.iter().all(Result::is_ok));
        assert_eq!(
            spans(sql),
            [
                span((1, 1), (1, 14)),
                span((4, 2), (4, 10)),
                span((5, 3), (5, 11))
            ]
        );
    }

    #[test]
    fn comments_only_is_no_statement() {
        assert_eq!(parse_statements("-- nothing\n/* here */\n").len(), 0);
        assert_eq!(parse_statements("").len(), 0);
    }

    #[test]
    fn an_error_does_not_hide_the_next_statement() {
        let parsed = parse_statements("SELECT FROM WHERE;\nSELECT 1");
        assert_eq!(parsed.len(), 2);
        let error = parsed[0].clone().unwrap_err();
        assert!(
            error
                .message()
                .starts_with("racewater cannot parse this statement (sqlparser: "),
            "{error}"
        );
        assert!(!error.message().contains(" at Line: "), "{error}");
        assert_eq!(error.span().start.line, 1);
        assert!(parsed[1].is_ok());
    }

    #[test]
    fn statement_set_keeps_its_inner_semicolons() {
        let sql = "EXECUTE STATEMENT SET BEGIN\nINSERT INTO a SELECT 1;\nINSERT INTO b SELECT 2;\nEND;\nSELECT 3";
        let parsed = parse_statements(sql);
        assert_eq!(parsed.len(), 2);
        // sqlparser does not read statement sets yet: the error is at BEGIN.
        assert_eq!(spans(sql)[0].start, Location::new(1, 23));
        // Not a statement set: the semicolons split as usual.
        assert_eq!(parse_statements("BEGIN; SELECT 1; END").len(), 3);
    }

    #[test]
    fn trailing_tokens_are_an_error() {
        let parsed = parse_statements("SELECT 1 2");
        let error = parsed[0].clone().unwrap_err();
        assert!(error.message().contains("end of statement"), "{error}");
        assert_eq!(error.span().start, Location::new(1, 10));
    }

    #[test]
    fn text_that_cannot_be_tokenized_is_one_error() {
        let parsed = parse_statements("SELECT 1;\nSELECT 'open");
        assert_eq!(parsed.len(), 1);
        let error = parsed[0].clone().unwrap_err();
        assert!(
            error
                .message()
                .starts_with("racewater cannot read this text"),
            "{error}"
        );
        assert_eq!(error.span().start.line, 2);
    }
}
