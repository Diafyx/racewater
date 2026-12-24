//! Java regular expressions, translated to the syntax of Rust's `regex`
//! crate with the meaning Java gives them.
//!
//! Flink runs every pattern function with `java.util.regex.Pattern` (Java
//! 17). The translation follows the public documentation of that class
//! (its javadoc) only; no Java code was read or copied.
//!
//! What the translation keeps exact:
//!
//! - `\d`, `\s`, `\w`, `\h`, `\v` and the POSIX classes (`\p{Alpha}` and
//!   the like) are the sets the javadoc lists, ASCII for all but `\h` and
//!   `\v`. They are written out as ranges, so no Unicode table of Rust's
//!   is used.
//! - `.` matches any character but Java's line terminators: `\n`, `\r`,
//!   U+0085, U+2028 and U+2029; in `(?s)` and `(?s:...)` it matches any
//!   character.
//! - `^` matches at the start of the input only, and `$` and `\Z` at its
//!   end. Java's `$` also matches before a line terminator that ends the
//!   input: the translation reports [`Translated::end_anchor`], and the
//!   caller does not take such input.
//! - `\b` and `\B` are word boundaries, which Java 17 and Rust place alike
//!   in ASCII text. Outside ASCII they differ (Java 17 counts letters and
//!   digits as word characters there, unlike its `\w`): the translation
//!   reports [`Translated::word_boundary`], and the caller takes only ASCII
//!   input then.
//! - Escapes (`\t`, `\x41`, `\u0041`, `\x{1F600}`, `\0101`, `\.`), `\Q...\E`,
//!   classes with ranges, groups (capturing, named, non-capturing),
//!   alternation, and greedy and reluctant quantifiers.
//!
//! What it rejects as not supported, naming the construct: lookahead,
//! lookbehind, atomic groups, backreferences, possessive quantifiers, flags
//! other than `s`, Unicode properties and scripts (their tables depend on
//! the Unicode version), unions and intersections inside classes, `\G`,
//! `\R`, `\X`, `\N`, `\c`, and the forms whose Java meaning the javadoc does
//! not pin down, such as a quantifier on an assertion or a repeated part
//! that can match the empty string.
//!
//! What it reports as invalid, as Java's `Pattern.compile` throws
//! `PatternSyntaxException` for it: an unclosed or unmatched group or
//! class, a quantifier with nothing before it, a `{` that does not start a
//! repetition, a repetition range from high to low, a range from high to
//! low in a class, a backslash at the end or before a letter that is no
//! escape, and malformed octal, hexadecimal and Unicode escapes. The
//! `java-strings` CI job checks each of these claims against the Java of
//! the pinned Flink image (see `tests.rs`).

use std::fmt::Write as _;

/// The largest count of a repetition `{n,m}` racewater takes.
const MAX_REPETITION: u32 = 1000;

/// A Java pattern in Rust's syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Translated {
    /// The pattern in the syntax of Rust's `regex` crate.
    pub(crate) rust: String,
    /// For each capturing group, from group 1: whether it is inside a part
    /// that repeats, where Java and Rust may keep different iterations.
    pub(crate) repeated: Vec<bool>,
    /// The pattern has `$` or `\Z`.
    pub(crate) end_anchor: bool,
    /// The pattern has `\b` or `\B`.
    pub(crate) word_boundary: bool,
}

/// Why a Java pattern has no translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Rejected {
    /// Java's `Pattern.compile` rejects it too.
    Invalid(String),
    /// racewater does not translate it.
    NotSupported(String),
}

/// The Rust translation of the Java pattern `java`.
///
/// # Errors
///
/// [`Rejected::Invalid`] for a pattern Java rejects, and
/// [`Rejected::NotSupported`] for one racewater does not translate.
pub(crate) fn translate(java: &str) -> Result<Translated, Rejected> {
    let mut parser = Parser {
        chars: java.chars().collect(),
        pos: 0,
        out: String::new(),
        repeated: Vec::new(),
        end_anchor: false,
        word_boundary: false,
        dotall: false,
    };
    parser.alternation()?;
    if parser.pos < parser.chars.len() {
        // The alternation stops only at the end or at `)`.
        return Err(invalid("an unmatched closing ')'"));
    }
    Ok(Translated {
        rust: parser.out,
        repeated: parser.repeated,
        end_anchor: parser.end_anchor,
        word_boundary: parser.word_boundary,
    })
}

fn invalid(what: impl Into<String>) -> Rejected {
    Rejected::Invalid(what.into())
}

fn not_supported(what: impl Into<String>) -> Rejected {
    Rejected::NotSupported(what.into())
}

/// What one atom of a sequence is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A character, a class, a group: a quantifier may follow.
    Atom,
    /// A zero-width assertion such as `^`, `$` or `\b`.
    Assertion,
    /// A `\Q...\E` quotation: Java's meaning of a quantifier after it is
    /// not pinned down.
    Quote,
}

/// A parsed atom.
#[derive(Debug, Clone, Copy)]
struct Atom {
    kind: Kind,
    /// It can match the empty string.
    nullable: bool,
}

/// A set of characters: ranges, or all characters but those.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Set {
    ranges: Vec<(char, char)>,
    negated: bool,
}

/// What an escape stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Escape {
    Char(char),
    Set(Set),
}

/// A repetition: from `min` to `max` times (`None`: no limit).
#[derive(Debug, Clone, Copy)]
struct Repetition {
    min: u32,
    max: Option<u32>,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    out: String,
    repeated: Vec<bool>,
    end_anchor: bool,
    word_boundary: bool,
    /// `.` matches line terminators too.
    dotall: bool,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// `a|b|...` up to the end or a `)`; whether it can match the empty
    /// string.
    fn alternation(&mut self) -> Result<bool, Rejected> {
        let mut nullable = self.sequence()?;
        while self.eat('|') {
            self.out.push('|');
            nullable |= self.sequence()?;
        }
        Ok(nullable)
    }

    /// Atoms with their quantifiers, up to the end, a `|` or a `)`.
    fn sequence(&mut self) -> Result<bool, Rejected> {
        let mut nullable = true;
        while let Some(c) = self.peek()
            && c != '|'
            && c != ')'
        {
            let groups = self.repeated.len();
            self.pos += 1;
            let Some(atom) = self.atom(c)? else {
                // A flag group `(?s)`: nothing may repeat it.
                if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
                    return Err(not_supported("a quantifier after (?s)"));
                }
                continue;
            };
            let mut atom_nullable = atom.nullable;
            if let Some(repetition) = self.quantifier()? {
                match atom.kind {
                    Kind::Atom => {}
                    Kind::Assertion => {
                        return Err(not_supported("a quantifier on an assertion"));
                    }
                    Kind::Quote => return Err(not_supported("a quantifier after \\Q...\\E")),
                }
                if repetition.max != Some(1) && repetition.max != Some(0) {
                    if atom.nullable {
                        return Err(not_supported(
                            "a repeated part that can match the empty string",
                        ));
                    }
                    for repeated in &mut self.repeated[groups..] {
                        *repeated = true;
                    }
                }
                atom_nullable |= repetition.min == 0;
            }
            nullable &= atom_nullable;
        }
        Ok(nullable)
    }

    /// One atom that starts with `c`, which was read, or `None` for a flag
    /// group that sets `s` for the rest.
    fn atom(&mut self, c: char) -> Result<Option<Atom>, Rejected> {
        let atom = Atom {
            kind: Kind::Atom,
            nullable: false,
        };
        let assertion = Atom {
            kind: Kind::Assertion,
            nullable: true,
        };
        Ok(Some(match c {
            '(' => return self.group(),
            '[' => {
                let class = self.class()?;
                self.out.push_str(&class);
                atom
            }
            '\\' => return self.escape().map(Some),
            '.' => {
                self.out.push_str(if self.dotall {
                    "(?s:.)"
                } else {
                    "[^\\x{A}\\x{D}\\x{85}\\x{2028}\\x{2029}]"
                });
                atom
            }
            '^' => {
                self.out.push_str("\\A");
                assertion
            }
            '$' => {
                self.out.push_str("\\z");
                self.end_anchor = true;
                assertion
            }
            '*' | '+' | '?' => {
                return Err(invalid(format!(
                    "a dangling meta character '{c}' with nothing to repeat"
                )));
            }
            '{' => {
                self.pos -= 1;
                self.repetition()?;
                return Err(not_supported("a repetition with nothing to repeat"));
            }
            c => {
                push_char(&mut self.out, c);
                atom
            }
        }))
    }

    /// The quantifier after an atom, written to the output.
    fn quantifier(&mut self) -> Result<Option<Repetition>, Rejected> {
        let repetition = match self.peek() {
            Some('?') => Repetition {
                min: 0,
                max: Some(1),
            },
            Some('*') => Repetition { min: 0, max: None },
            Some('+') => Repetition { min: 1, max: None },
            Some('{') => {
                let repetition = self.repetition()?;
                self.write_quantifier(repetition);
                return self.after_quantifier(repetition).map(Some);
            }
            _ => return Ok(None),
        };
        self.pos += 1;
        self.write_quantifier(repetition);
        self.after_quantifier(repetition).map(Some)
    }

    fn write_quantifier(&mut self, repetition: Repetition) {
        match (repetition.min, repetition.max) {
            (0, Some(1)) => self.out.push('?'),
            (0, None) => self.out.push('*'),
            (1, None) => self.out.push('+'),
            (min, None) => {
                let _ = write!(self.out, "{{{min},}}");
            }
            (min, Some(max)) => {
                let _ = write!(self.out, "{{{min},{max}}}");
            }
        }
    }

    /// The reluctant `?` or possessive `+` after a quantifier.
    fn after_quantifier(&mut self, repetition: Repetition) -> Result<Repetition, Rejected> {
        if self.eat('+') {
            return Err(not_supported("a possessive quantifier"));
        }
        if self.eat('?') {
            self.out.push('?');
        }
        if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
            return Err(not_supported("a quantifier right after another"));
        }
        Ok(repetition)
    }

    /// `{n}`, `{n,}` or `{n,m}`, from its `{`.
    fn repetition(&mut self) -> Result<Repetition, Rejected> {
        let illegal =
            || invalid("an illegal repetition: a '{' that does not start {n}, {n,} or {n,m}");
        self.pos += 1;
        let min = self.count().ok_or_else(illegal)?;
        let max = if self.eat(',') {
            if self.peek() == Some('}') {
                None
            } else {
                Some(self.count().ok_or_else(illegal)?)
            }
        } else {
            Some(min)
        };
        if !self.eat('}') {
            return Err(illegal());
        }
        if let Some(max) = max
            && max < min
        {
            return Err(invalid(format!(
                "an illegal repetition range {{{min},{max}}}"
            )));
        }
        if min > MAX_REPETITION || max.is_some_and(|max| max > MAX_REPETITION) {
            return Err(not_supported(format!(
                "a repetition of more than {MAX_REPETITION}"
            )));
        }
        Ok(Repetition { min, max })
    }

    /// Decimal digits; `None` if there are none. A count past what a `u32`
    /// holds becomes `u32::MAX`, which is past the limit anyway.
    fn count(&mut self) -> Option<u32> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let digits: String = self.chars[start..self.pos].iter().collect();
        Some(digits.parse().unwrap_or(u32::MAX))
    }

    /// A group, from after its `(`.
    fn group(&mut self) -> Result<Option<Atom>, Rejected> {
        let at_start = self.pos == 1;
        if !self.eat('?') {
            self.repeated.push(false);
            self.out.push('(');
            return self.group_body(self.dotall).map(Some);
        }
        match self.next() {
            Some(':') => {
                self.out.push_str("(?:");
                self.group_body(self.dotall).map(Some)
            }
            Some('=') => Err(not_supported("lookahead (?=...)")),
            Some('!') => Err(not_supported("negative lookahead (?!...)")),
            Some('>') => Err(not_supported("an atomic group (?>...)")),
            Some('<') if self.peek() == Some('=') => Err(not_supported("lookbehind (?<=...)")),
            Some('<') if self.peek() == Some('!') => {
                Err(not_supported("negative lookbehind (?<!...)"))
            }
            Some('<') => {
                self.group_name()?;
                self.repeated.push(false);
                self.out.push('(');
                self.group_body(self.dotall).map(Some)
            }
            Some(c) if "idmsuxU-".contains(c) => {
                self.pos -= 1;
                self.flags(at_start)
            }
            Some(c) => Err(not_supported(format!("the group construct (?{c}"))),
            None => Err(not_supported("a group that starts with (? at the end")),
        }
    }

    /// The name of a named group, `name>`. Java takes an ASCII letter and
    /// then ASCII letters and digits; the name is not needed, since Java
    /// numbers named groups with the others.
    fn group_name(&mut self) -> Result<(), Rejected> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric()) {
            self.pos += 1;
        }
        let first_is_letter = self.chars.get(start).is_some_and(char::is_ascii_alphabetic);
        if self.pos == start || !first_is_letter || !self.eat('>') {
            return Err(not_supported(
                "a group name that is not an ASCII letter and then ASCII letters and digits",
            ));
        }
        Ok(())
    }

    /// The flags of `(?flags)` or `(?flags:...)`. Only `s` is taken: in
    /// `(?s:...)` and `(?-s:...)`, and as `(?s)` at the start of the
    /// pattern, where it covers the whole pattern.
    fn flags(&mut self, at_start: bool) -> Result<Option<Atom>, Rejected> {
        let start = self.pos;
        while self.peek().is_some_and(|c| "idmsuxU-".contains(c)) {
            self.pos += 1;
        }
        let flags: String = self.chars[start..self.pos].iter().collect();
        let dotall = match flags.as_str() {
            "s" => true,
            "-s" => false,
            _ => return Err(not_supported(format!("the flags (?{flags}"))),
        };
        match self.next() {
            Some(':') => {
                self.out.push_str("(?:");
                self.group_body(dotall).map(Some)
            }
            Some(')') if at_start && dotall => {
                self.dotall = true;
                Ok(None)
            }
            Some(')') => Err(not_supported(format!(
                "(?{flags}) other than (?s) at the start of the pattern"
            ))),
            _ => Err(not_supported(format!("the flags (?{flags}"))),
        }
    }

    /// The alternation of a group and its `)`, after the group's opening
    /// was written; `.` matches line terminators inside when `dotall`.
    fn group_body(&mut self, dotall: bool) -> Result<Atom, Rejected> {
        let saved = self.dotall;
        self.dotall = dotall;
        let nullable = self.alternation()?;
        self.dotall = saved;
        if !self.eat(')') {
            return Err(invalid("an unclosed group"));
        }
        self.out.push(')');
        Ok(Atom {
            kind: Kind::Atom,
            nullable,
        })
    }

    /// An escape outside a class, from after its backslash.
    fn escape(&mut self) -> Result<Atom, Rejected> {
        let atom = Atom {
            kind: Kind::Atom,
            nullable: false,
        };
        let assertion = Atom {
            kind: Kind::Assertion,
            nullable: true,
        };
        match self.peek() {
            Some(c @ ('b' | 'B')) => {
                self.pos += 1;
                if self.peek() == Some('{') {
                    return Err(not_supported(format!("\\{c}{{...}}")));
                }
                self.word_boundary = true;
                self.out.push_str(if c == 'b' { "\\b" } else { "\\B" });
                Ok(assertion)
            }
            Some('A') => {
                self.pos += 1;
                self.out.push_str("\\A");
                Ok(assertion)
            }
            Some('z') => {
                self.pos += 1;
                self.out.push_str("\\z");
                Ok(assertion)
            }
            Some('Z') => {
                self.pos += 1;
                self.out.push_str("\\z");
                self.end_anchor = true;
                Ok(assertion)
            }
            Some('Q') => {
                self.pos += 1;
                self.out.push_str("(?:");
                let mut empty = true;
                while let Some(c) = self.next() {
                    if c == '\\' && self.eat('E') {
                        break;
                    }
                    push_char(&mut self.out, c);
                    empty = false;
                }
                self.out.push(')');
                Ok(Atom {
                    kind: Kind::Quote,
                    nullable: empty,
                })
            }
            _ => {
                match self.escape_value()? {
                    Escape::Char(c) => push_char(&mut self.out, c),
                    Escape::Set(set) => push_set(&mut self.out, &set),
                }
                Ok(atom)
            }
        }
    }

    /// An escape that stands for a character or a set, from after its
    /// backslash. The assertions and `\Q` reach it only in a class: outside
    /// one, [`Parser::escape`] takes them first.
    fn escape_value(&mut self) -> Result<Escape, Rejected> {
        let Some(c) = self.next() else {
            return Err(invalid("a backslash at the end of the pattern"));
        };
        let set = |ranges: &[(char, char)], negated| {
            Ok(Escape::Set(Set {
                ranges: ranges.to_vec(),
                negated,
            }))
        };
        match c {
            '0' => self.octal().map(Escape::Char),
            '1'..='9' => Err(not_supported(format!("the backreference \\{c}"))),
            't' => Ok(Escape::Char('\t')),
            'n' => Ok(Escape::Char('\n')),
            'r' => Ok(Escape::Char('\r')),
            'f' => Ok(Escape::Char('\u{c}')),
            'a' => Ok(Escape::Char('\u{7}')),
            'e' => Ok(Escape::Char('\u{1b}')),
            'x' => self.hexadecimal().map(Escape::Char),
            'u' => self.unicode().map(Escape::Char),
            'd' | 'D' => set(DIGIT, c == 'D'),
            's' | 'S' => set(SPACE, c == 'S'),
            'w' | 'W' => set(WORD, c == 'W'),
            'h' | 'H' => set(HORIZONTAL, c == 'H'),
            'v' | 'V' => set(VERTICAL, c == 'V'),
            'p' | 'P' => self.property(c == 'P').map(Escape::Set),
            'b' | 'B' | 'A' | 'z' | 'Z' | 'Q' => {
                Err(not_supported(format!("\\{c} in a character class")))
            }
            'c' => Err(not_supported("the control character escape \\c")),
            'G' | 'E' | 'R' | 'X' | 'N' | 'k' => Err(not_supported(format!("the escape \\{c}"))),
            c if c.is_ascii_alphabetic() => {
                Err(invalid(format!("the illegal escape sequence \\{c}")))
            }
            c if c.is_ascii() => Ok(Escape::Char(c)),
            c => Err(not_supported(format!(
                "the escape \\{c} of a character outside ASCII"
            ))),
        }
    }

    /// `\0n`, `\0nn` or `\0mnn` (`m` at most 3), from after the `0`.
    fn octal(&mut self) -> Result<char, Rejected> {
        let digit = |c: Option<char>| c.and_then(|c| c.to_digit(8));
        let Some(first) = digit(self.peek()) else {
            return Err(invalid(
                "an illegal octal escape sequence: \\0 needs an octal digit",
            ));
        };
        self.pos += 1;
        let mut value = first;
        if let Some(second) = digit(self.peek()) {
            self.pos += 1;
            value = value * 8 + second;
            if first <= 3
                && let Some(third) = digit(self.peek())
            {
                self.pos += 1;
                value = value * 8 + third;
            }
        }
        // At most 0o377.
        Ok(char::from_u32(value).unwrap_or('\0'))
    }

    /// `\xhh` or `\x{h...h}`, from after the `x`.
    fn hexadecimal(&mut self) -> Result<char, Rejected> {
        let illegal = || invalid("an illegal hexadecimal escape sequence");
        if self.eat('{') {
            let start = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                self.pos += 1;
            }
            let digits: String = self.chars[start..self.pos].iter().collect();
            if digits.is_empty() || !self.eat('}') {
                return Err(illegal());
            }
            let value = u32::from_str_radix(&digits, 16).unwrap_or(u32::MAX);
            if value > 0x10_ffff {
                return Err(invalid("a hexadecimal code point past U+10FFFF"));
            }
            return code_point(value);
        }
        let value = self.hex_digits(2).ok_or_else(illegal)?;
        code_point(value)
    }

    /// `\uhhhh`, from after the `u`.
    fn unicode(&mut self) -> Result<char, Rejected> {
        let value = self
            .hex_digits(4)
            .ok_or_else(|| invalid("an illegal Unicode escape sequence"))?;
        code_point(value)
    }

    /// Exactly `count` hexadecimal digits.
    fn hex_digits(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let digit = self.peek()?.to_digit(16)?;
            self.pos += 1;
            value = value * 16 + digit;
        }
        Some(value)
    }

    /// `\p{Name}` or `\P{Name}`, from after the `p` or `P`: the POSIX
    /// classes, which are US-ASCII only in Java.
    fn property(&mut self, negated: bool) -> Result<Set, Rejected> {
        let letter = if negated { 'P' } else { 'p' };
        if !self.eat('{') {
            return Err(not_supported(format!(
                "\\{letter} without braces: a Unicode category"
            )));
        }
        let start = self.pos;
        while self.peek().is_some_and(|c| c != '}') {
            self.pos += 1;
        }
        let name: String = self.chars[start..self.pos].iter().collect();
        if !self.eat('}') {
            return Err(not_supported(format!(
                "\\{letter}{{ without its closing brace"
            )));
        }
        let ranges = POSIX
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, ranges)| *ranges)
            .ok_or_else(|| {
                not_supported(format!(
                    "the class \\{letter}{{{name}}}: only the POSIX classes are supported, since \
                     the others depend on Java's Unicode tables"
                ))
            })?;
        Ok(Set {
            ranges: ranges.to_vec(),
            negated,
        })
    }

    /// A class, from after its `[`, in Rust's syntax.
    fn class(&mut self) -> Result<String, Rejected> {
        let negated = self.eat('^');
        if self.peek() == Some(']') {
            return Err(not_supported("a character class that starts with ]"));
        }
        let mut out = String::from(if negated { "[^" } else { "[" });
        // The last item, if it is one character that may start a range.
        let mut single: Option<char> = None;
        let mut first = true;
        loop {
            let Some(c) = self.next() else {
                return Err(invalid("an unclosed character class"));
            };
            let item = match c {
                ']' => break,
                '[' => return Err(not_supported("a character class inside a character class")),
                '&' if self.peek() == Some('&') => {
                    return Err(not_supported("&& (an intersection) in a character class"));
                }
                '-' if first || self.peek() == Some(']') => {
                    // A literal `-`, which does not start a range.
                    push_char(&mut out, '-');
                    single = None;
                    first = false;
                    continue;
                }
                '-' => {
                    let Some(start) = single else {
                        return Err(not_supported(
                            "a - after a range or a class in a character class",
                        ));
                    };
                    let end = self.range_end()?;
                    if end < start {
                        return Err(invalid(format!("an illegal character range {start}-{end}")));
                    }
                    out.push('-');
                    push_char(&mut out, end);
                    single = None;
                    first = false;
                    continue;
                }
                '\\' => self.escape_value()?,
                c => Escape::Char(c),
            };
            first = false;
            match item {
                Escape::Char(c) => {
                    push_char(&mut out, c);
                    single = Some(c);
                }
                Escape::Set(set) => {
                    if negated && set.negated {
                        return Err(not_supported(
                            "a negated class escape inside a negated character class",
                        ));
                    }
                    push_set(&mut out, &set);
                    single = None;
                }
            }
        }
        out.push(']');
        Ok(out)
    }

    /// The character that ends a range in a class, after its `-`.
    fn range_end(&mut self) -> Result<char, Rejected> {
        match self.next() {
            Some('\\') => match self.escape_value()? {
                Escape::Char(c) => Ok(c),
                Escape::Set(_) => Err(not_supported("a range that ends with a class escape")),
            },
            Some('[') => Err(not_supported("a character class inside a character class")),
            Some(c) => Ok(c),
            // A `-` right before `]` is a literal, so the end is missing
            // only at the end of the pattern.
            None => Err(invalid("an unclosed character class")),
        }
    }
}

/// A character from an escape's code point.
fn code_point(value: u32) -> Result<char, Rejected> {
    char::from_u32(value).ok_or_else(|| {
        not_supported(format!(
            "the surrogate code point U+{value:04X} in an escape"
        ))
    })
}

/// `c` as a Rust pattern that matches only `c`: an ASCII letter or digit as
/// it is, any other character as `\x{...}`, which means the character in
/// and out of classes.
fn push_char(out: &mut String, c: char) {
    if c.is_ascii_alphanumeric() {
        out.push(c);
    } else {
        let _ = write!(out, "\\x{{{:X}}}", u32::from(c));
    }
}

/// `set` as a Rust class.
fn push_set(out: &mut String, set: &Set) {
    out.push_str(if set.negated { "[^" } else { "[" });
    for &(start, end) in &set.ranges {
        push_char(out, start);
        if end != start {
            out.push('-');
            push_char(out, end);
        }
    }
    out.push(']');
}

/// `\d`: `[0-9]`.
const DIGIT: &[(char, char)] = &[('0', '9')];

/// `\s`: `[ \t\n\x0B\f\r]`.
const SPACE: &[(char, char)] = &[(' ', ' '), ('\t', '\r')];

/// `\w`: `[a-zA-Z_0-9]`.
const WORD: &[(char, char)] = &[('a', 'z'), ('A', 'Z'), ('_', '_'), ('0', '9')];

/// `\h`: `[ \t\xA0\u1680\u180e\u2000-\u200a\u202f\u205f\u3000]`.
const HORIZONTAL: &[(char, char)] = &[
    (' ', ' '),
    ('\t', '\t'),
    ('\u{a0}', '\u{a0}'),
    ('\u{1680}', '\u{1680}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{2000}', '\u{200a}'),
    ('\u{202f}', '\u{202f}'),
    ('\u{205f}', '\u{205f}'),
    ('\u{3000}', '\u{3000}'),
];

/// `\v`: `[\n\x0B\f\r\x85\u2028\u2029]`.
const VERTICAL: &[(char, char)] = &[('\n', '\r'), ('\u{85}', '\u{85}'), ('\u{2028}', '\u{2029}')];

/// `\p{Punct}`: ``!"#$%&'()*+,-./:;<=>?@[\]^_`{|}~``.
const PUNCT: &[(char, char)] = &[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')];

/// The POSIX classes of Java's javadoc, US-ASCII only.
const POSIX: [(&str, &[(char, char)]); 13] = [
    ("Lower", &[('a', 'z')]),
    ("Upper", &[('A', 'Z')]),
    ("ASCII", &[('\0', '\u{7f}')]),
    ("Alpha", &[('a', 'z'), ('A', 'Z')]),
    ("Digit", DIGIT),
    ("Alnum", &[('a', 'z'), ('A', 'Z'), ('0', '9')]),
    ("Punct", PUNCT),
    (
        "Graph",
        &[
            ('a', 'z'),
            ('A', 'Z'),
            ('0', '9'),
            ('!', '/'),
            (':', '@'),
            ('[', '`'),
            ('{', '~'),
        ],
    ),
    (
        "Print",
        &[
            ('a', 'z'),
            ('A', 'Z'),
            ('0', '9'),
            ('!', '/'),
            (':', '@'),
            ('[', '`'),
            ('{', '~'),
            (' ', ' '),
        ],
    ),
    ("Blank", &[(' ', ' '), ('\t', '\t')]),
    ("Cntrl", &[('\0', '\u{1f}'), ('\u{7f}', '\u{7f}')]),
    ("XDigit", &[('0', '9'), ('a', 'f'), ('A', 'F')]),
    ("Space", SPACE),
];
