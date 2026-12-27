//! The tokens of one statement, to find the exact span of a node.
//!
//! sqlparser's spans leave out the keywords and parentheses around some
//! nodes: the span of `TRIM(s)` is the span of `s`, and the span of
//! `a IS NULL` ends at `a`. The converter finds those parts here, from the
//! positions of the statement's tokens.

use sqlparser::tokenizer::{Token, TokenWithSpan};

use crate::span::{Location, Span};

/// The tokens of a statement that are not whitespace or comments, in order,
/// with their spans.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Tokens {
    tokens: Vec<(Token, Span)>,
}

impl Tokens {
    /// The tokens of `tokens` that are not whitespace or comments.
    pub(crate) fn new(tokens: &[TokenWithSpan]) -> Self {
        Self {
            tokens: tokens
                .iter()
                .filter(|t| !matches!(t.token, Token::Whitespace(_) | Token::EOF))
                .filter_map(|t| Some((t.token.clone(), Span::from_sqlparser(t.span)?)))
                .collect(),
        }
    }

    /// The index of the first token that starts at `at` or after it.
    fn index_at(&self, at: Location) -> usize {
        self.tokens.partition_point(|(_, span)| span.start < at)
    }

    /// The span of the token that ends just before `at`.
    pub(crate) fn previous(&self, at: Location) -> Option<Span> {
        let index = self.index_at(at).checked_sub(1)?;
        Some(self.tokens[index].1)
    }

    /// The span of the token that ends just before `at`, if it is `token`.
    pub(crate) fn before(&self, at: Location, token: &Token) -> Option<Span> {
        let index = self.index_at(at).checked_sub(1)?;
        let (found, span) = &self.tokens[index];
        (found == token).then_some(*span)
    }

    /// The text of the word that starts at `at`, as written.
    pub(crate) fn word_at(&self, at: Location) -> Option<&str> {
        match self.tokens.get(self.index_at(at))? {
            (Token::Word(w), span) if span.start == at => Some(&w.value),
            _ => None,
        }
    }

    /// The span of the token that starts just after `at`, if it is `token`.
    pub(crate) fn after(&self, at: Location, token: &Token) -> Option<Span> {
        let (found, span) = self.tokens.get(self.index_at(at))?;
        (found == token).then_some(*span)
    }

    /// The span of the first of the next `within` tokens after `at` that is
    /// the keyword `word`, written without quotes.
    pub(crate) fn word_after(&self, at: Location, word: &str, within: usize) -> Option<Span> {
        let start = self.index_at(at);
        self.tokens
            .iter()
            .skip(start)
            .take(within)
            .find(|(token, _)| is_word(token, word))
            .map(|(_, span)| *span)
    }

    /// The span of a call written as a word, then parentheses that hold
    /// `inside`: from the word to the closing parenthesis.
    ///
    /// The word is the token before the `(` that is still open at
    /// `inside.start`, and the call ends at the `)` that closes it.
    pub(crate) fn call(&self, inside: Span) -> Option<Span> {
        let mut depth = 0_usize;
        let mut open = None;
        for index in (0..self.index_at(inside.start)).rev() {
            match self.tokens[index].0 {
                Token::RParen => depth += 1,
                Token::LParen if depth == 0 => {
                    open = Some(index);
                    break;
                }
                Token::LParen => depth -= 1,
                _ => {}
            }
        }
        let open = open?;
        let word = self.tokens[open.checked_sub(1)?].1;
        let close = self.closing(open)?;
        Some(word.union(close))
    }

    /// The span of the `(` that starts just after `at` up to its `)`.
    pub(crate) fn parenthesized_after(&self, at: Location) -> Option<Span> {
        let open = self.index_at(at);
        let (Token::LParen, start) = self.tokens.get(open)? else {
            return None;
        };
        Some(start.union(self.closing(open)?))
    }

    /// The span of the `)` that closes the `(` at index `open`.
    fn closing(&self, open: usize) -> Option<Span> {
        let mut depth = 0_usize;
        for (token, span) in &self.tokens[open..] {
            match token {
                Token::LParen => depth += 1,
                Token::RParen if depth == 1 => return Some(*span),
                Token::RParen => depth -= 1,
                _ => {}
            }
        }
        None
    }
}

/// Whether `token` is the keyword `word`, written without quotes.
pub(crate) fn is_word(token: &Token, word: &str) -> bool {
    matches!(token, Token::Word(w) if w.quote_style.is_none() && w.value.eq_ignore_ascii_case(word))
}

#[cfg(test)]
mod tests {
    use sqlparser::tokenizer::{Token, Tokenizer};

    use super::Tokens;
    use crate::dialect::FlinkDialect;
    use crate::span::{Location, Span};

    fn tokens(sql: &str) -> Tokens {
        let all = Tokenizer::new(&FlinkDialect, sql)
            .tokenize_with_location()
            .unwrap_or_default();
        Tokens::new(&all)
    }

    fn at(column: u64) -> Location {
        Location::new(1, column)
    }

    fn span(start: u64, end: u64) -> Span {
        Span::new(at(start), at(end))
    }

    #[test]
    fn whitespace_and_comments_are_left_out() {
        let t = tokens("f ( /* c */ x )");
        assert_eq!(t.tokens.len(), 4);
        assert_eq!(t.before(at(13), &Token::LParen), Some(span(3, 4)));
        assert_eq!(t.before(at(13), &Token::RParen), None);
        assert_eq!(t.before(at(1), &Token::LParen), None);
        assert_eq!(t.after(at(14), &Token::RParen), Some(span(15, 16)));
        assert_eq!(t.after(at(14), &Token::LParen), None);
        assert_eq!(t.after(at(16), &Token::RParen), None);
    }

    #[test]
    fn the_token_before_and_the_word_at_a_position() {
        let t = tokens("NOT ceil(x)");
        assert_eq!(t.previous(at(9)), Some(span(5, 9)));
        assert_eq!(t.previous(at(1)), None);
        assert_eq!(t.word_at(at(5)), Some("ceil"));
        assert_eq!(t.word_at(at(9)), None);
        assert_eq!(t.word_at(at(6)), None);
        assert_eq!(t.word_at(at(20)), None);
    }

    #[test]
    fn words_are_found_within_a_few_tokens() {
        let t = tokens("a IS NOT `NULL` NULL");
        assert_eq!(t.word_after(at(2), "null", 4), Some(span(17, 21)));
        assert_eq!(t.word_after(at(2), "null", 3), None);
        assert_eq!(t.word_after(at(2), "not", 3), Some(span(6, 9)));
    }

    #[test]
    fn a_call_spans_its_word_and_parentheses() {
        // TRIM(BOTH (x) FROM f(s)) with `inside` at `f(s)`.
        let t = tokens("TRIM(BOTH (x) FROM f(s)) + 1");
        assert_eq!(t.call(span(20, 24)), Some(span(1, 25)));
        // The word before `(x)` is BOTH.
        assert_eq!(t.call(span(12, 13)), Some(span(6, 14)));
        // No open parenthesis before, or nothing before it.
        assert_eq!(tokens("a + b").call(span(5, 6)), None);
        assert_eq!(tokens("(a)").call(span(2, 3)), None);
        // Never closed.
        assert_eq!(tokens("f(a").call(span(3, 4)), None);
    }

    #[test]
    fn parentheses_after_a_position() {
        let t = tokens("a IN (1, (2)) x");
        assert_eq!(t.parenthesized_after(at(5)), Some(span(6, 14)));
        assert_eq!(t.parenthesized_after(at(14)), None);
        assert_eq!(t.parenthesized_after(at(16)), None);
    }
}
