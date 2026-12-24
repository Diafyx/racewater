//! Flink's hashing and encoding functions of strings: `MD5`, `SHA1`,
//! `SHA224`, `SHA256`, `SHA384`, `SHA512`, `SHA2`, `TO_BASE64`,
//! `FROM_BASE64` and `HEX`, with the result type Flink 2.3.1 gives each and
//! the result its Java code computes.
//!
//! Each function works on the UTF-8 bytes of the string, as Flink's
//! `BinaryStringData.toBytes()` and `String.getBytes(UTF_8)` give them. A
//! CHAR(n) value keeps its padding spaces, so they are hashed too. Hashes
//! are written in lower case hexadecimal (Flink's `EncodingUtils.hex`),
//! `HEX` in upper case (`SqlFunctionUtils.hex(String)`), and `TO_BASE64`
//! with the standard alphabet and `=` padding (Java's basic encoder).
//!
//! `FROM_BASE64` decodes as Java's basic decoder: a character outside the
//! alphabet, a wrong number of `=` or a last group of one character fails
//! the job. A last character with bits that the bytes do not use is read
//! as if those bits were zero, as Flink was recorded to do ('QR==' and
//! 'QR' give 'A'). Data after the padding, which Java's documentation
//! leaves open, is not supported yet. Flink keeps the decoded bytes even
//! when they are not valid UTF-8, which a racewater string cannot hold, so
//! such a row is not supported either, until racewater has the BYTES type.
//!
//! `SHA2` with a length that is a column of a source table asks Java on
//! each row for the algorithm `"SHA-" + length`: 1 gives SHA-1, as Flink
//! was recorded to do. Any length other than 1, 224, 256, 384 and 512 is
//! not supported yet, and so is a length that is neither a literal nor a
//! source column, which Flink may fold to a literal while planning.
//!
//! The forms that take bytes (BINARY and VARBINARY) wait for the BYTES type.
//! `HEX` of an integer is a math function.

use std::fmt;

use base64::Engine;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use md5::Md5;
use racewater_sql::ast::{Expr, Ident};
use racewater_sql::types::{MAX_LENGTH, SqlType};
use racewater_sql::{Error, Span};
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};

use crate::error::EvalError;
use crate::expr::{ColumnLookup, ExprKind, TypedExpr, Value, bind as bind_expr};
use crate::rules;

#[cfg(test)]
mod tests;

/// A hashing or encoding function of Flink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashFunction {
    /// `MD5(s)`: CHAR(32).
    Md5,
    /// `SHA1(s)`: CHAR(40).
    Sha1,
    /// `SHA224(s)`: CHAR(56).
    Sha224,
    /// `SHA256(s)`: CHAR(64).
    Sha256,
    /// `SHA384(s)`: CHAR(96).
    Sha384,
    /// `SHA512(s)`: CHAR(128).
    Sha512,
    /// `SHA2(s, bits)`, with 224, 256, 384 or 512 bits (or 1, for SHA-1,
    /// when the length is a source column): VARCHAR(128).
    Sha2,
    /// `TO_BASE64(s)`: STRING.
    ToBase64,
    /// `FROM_BASE64(s)`: STRING.
    FromBase64,
    /// `HEX(s)` of a string: STRING.
    Hex,
}

/// Each function by its name in upper case.
const NAMES: [(&str, HashFunction); 10] = [
    ("MD5", HashFunction::Md5),
    ("SHA1", HashFunction::Sha1),
    ("SHA224", HashFunction::Sha224),
    ("SHA256", HashFunction::Sha256),
    ("SHA384", HashFunction::Sha384),
    ("SHA512", HashFunction::Sha512),
    ("SHA2", HashFunction::Sha2),
    ("TO_BASE64", HashFunction::ToBase64),
    ("FROM_BASE64", HashFunction::FromBase64),
    ("HEX", HashFunction::Hex),
];

/// Java's basic Base64 decoder, once the padding is checked and taken off:
/// no padding, and unused bits in the last character are ignored, as Flink
/// was recorded to do.
const DECODER: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

impl HashFunction {
    /// The function's name in SQL, in upper case.
    #[must_use]
    pub fn name(self) -> &'static str {
        NAMES
            .iter()
            .find(|(_, f)| *f == self)
            .map_or("", |(name, _)| name)
    }

    /// The type of the result, from `FlinkSqlOperatorTable`: the hashes
    /// are `CHAR` of their length, `SHA2` is `VARCHAR(128)`, the others
    /// `VARCHAR` with no length, which is STRING.
    fn result_type(self) -> SqlType {
        match self {
            Self::Md5 => SqlType::Char(32),
            Self::Sha1 => SqlType::Char(40),
            Self::Sha224 => SqlType::Char(56),
            Self::Sha256 => SqlType::Char(64),
            Self::Sha384 => SqlType::Char(96),
            Self::Sha512 => SqlType::Char(128),
            Self::Sha2 => SqlType::Varchar(128),
            Self::ToBase64 | Self::FromBase64 | Self::Hex => SqlType::Varchar(MAX_LENGTH),
        }
    }
}

/// The function's name in SQL, in upper case.
impl fmt::Display for HashFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Writes `NAME(arg, arg)`.
pub(crate) fn write_call(
    f: &mut fmt::Formatter<'_>,
    function: HashFunction,
    args: &[TypedExpr],
) -> fmt::Result {
    write!(f, "{function}(")?;
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{arg}")?;
    }
    f.write_str(")")
}

fn is_string(ty: SqlType) -> bool {
    matches!(ty, SqlType::Char(_) | SqlType::Varchar(_))
}

/// The typed call of a hashing or encoding function, or `None` when `name`
/// is not one, or is `HEX` of something other than a string (the math
/// functions have `HEX` of an integer).
///
/// # Errors
///
/// What Flink rejects, such as a wrong number of arguments or an argument
/// that is not a string, and what racewater does not follow yet: `SHA2`
/// with a literal length other than 224, 256, 384 or 512, on which Flink
/// fails the job when it starts, or with a length that is neither a literal
/// nor a column of a source table.
pub(crate) fn bind(
    name: &Ident,
    args: &[Expr],
    span: Span,
    columns: &dyn ColumnLookup,
) -> Result<Option<TypedExpr>, Error> {
    if name.quoted {
        return Ok(None);
    }
    let upper = name.value.to_ascii_uppercase();
    let Some((_, function)) = NAMES.iter().find(|(n, _)| *n == upper) else {
        return Ok(None);
    };
    let function = *function;
    let count = if function == HashFunction::Sha2 { 2 } else { 1 };
    if args.len() != count {
        let noun = if count == 1 { "argument" } else { "arguments" };
        return Err(Error::invalid(
            span,
            format!("{function} takes {count} {noun}, not {}", args.len()),
        ));
    }
    let bound = args
        .iter()
        .map(|arg| bind_expr(arg, columns))
        .collect::<Result<Vec<_>, _>>()?;
    let first = bound[0].data_type;
    if !is_string(first) {
        if function == HashFunction::Hex {
            return Ok(None);
        }
        return Err(Error::invalid(
            span,
            format!("{function} takes a string, not {first}"),
        ));
    }
    if function == HashFunction::Sha2 {
        check_bits(&bound[1], span, columns)?;
    }
    Ok(Some(TypedExpr {
        kind: ExprKind::Hash {
            function,
            args: bound,
        },
        data_type: function.result_type(),
    }))
}

/// Checks the length of `SHA2`: an integer, as Flink requires, and a
/// literal 224, 256, 384 or 512, a `NULL` literal (which gives `NULL`), or
/// a column that comes straight from a source table.
///
/// Flink checks a literal length when the job starts, and fails the job
/// for any other value. A length that is not a literal becomes Java's
/// algorithm name `"SHA-" + bits` on each row (`StringCallGen.generateSha2`),
/// which [`sha2`] follows. Any other length is not supported: a constant
/// such as `CAST(256 AS BIGINT)`, or a subquery's column that is one, Flink
/// computes while planning and may then take as a literal, where 1 fails
/// the job instead of giving SHA-1.
fn check_bits(bits: &TypedExpr, span: Span, columns: &dyn ColumnLookup) -> Result<(), Error> {
    let ty = bits.data_type;
    if !rules::is_integer(ty) {
        return Err(Error::invalid(
            span,
            format!("SHA2 takes an integer length, not {ty}"),
        ));
    }
    match &bits.kind {
        ExprKind::Literal(None | Some(Value::Integer(224 | 256 | 384 | 512))) => Ok(()),
        ExprKind::Literal(Some(value)) => Err(Error::not_supported(
            span,
            format!(
                "SHA2 with the length {}: Flink fails the job when it starts, as it \
                 takes only 224, 256, 384 and 512",
                integer(value)
            ),
        )),
        _ if bits.is_constant() => Err(Error::not_supported(
            span,
            "SHA2 with a constant length that is not a literal: Flink computes it \
             while planning, and what it does then is not checked yet",
        )),
        ExprKind::Column(index) if columns.is_source_column(*index) => Ok(()),
        _ => Err(Error::not_supported(
            span,
            "SHA2 with a length that is not a column of a source table: Flink may \
             fold it to a literal while planning, and what it does then is not \
             checked yet",
        )),
    }
}

/// The values of `function` for the rows where `active` is true, from the
/// values of its operands, each with its type. A row with a `NULL` operand
/// is `NULL`.
pub(crate) fn evaluate(
    function: HashFunction,
    args: &[(Vec<Option<Value>>, SqlType)],
    active: &[bool],
) -> Result<Vec<Option<Value>>, EvalError> {
    active
        .iter()
        .enumerate()
        .map(|(row, &on)| {
            let mut values = Vec::with_capacity(args.len());
            for (column, _) in args {
                match &column[row] {
                    Some(value) if on => values.push(value),
                    _ => return Ok(None),
                }
            }
            compute(function, &values).map(|s| Some(Value::String(s)))
        })
        .collect()
}

/// One row of `function`.
fn compute(function: HashFunction, args: &[&Value]) -> Result<String, EvalError> {
    let bytes = text(args[0]).as_bytes();
    Ok(match function {
        HashFunction::Md5 => hex(&Md5::digest(bytes), false),
        HashFunction::Sha1 => hex(&Sha1::digest(bytes), false),
        HashFunction::Sha224 => hex(&Sha224::digest(bytes), false),
        HashFunction::Sha256 => hex(&Sha256::digest(bytes), false),
        HashFunction::Sha384 => hex(&Sha384::digest(bytes), false),
        HashFunction::Sha512 => hex(&Sha512::digest(bytes), false),
        HashFunction::Sha2 => sha2(integer(args[1]), bytes)?,
        HashFunction::ToBase64 => STANDARD.encode(bytes),
        HashFunction::FromBase64 => from_base64(bytes)?,
        HashFunction::Hex => hex(bytes, true),
    })
}

/// The text of a string operand; binding gives no other kind.
fn text(value: &Value) -> &str {
    match value {
        Value::String(s) => s,
        _ => "",
    }
}

/// The value of an integer operand; binding gives no other kind.
fn integer(value: &Value) -> i64 {
    match value {
        Value::Integer(i) => *i,
        _ => 0,
    }
}

/// `SHA2` of `bytes` with `bits` bits. A literal length is 224, 256, 384
/// or 512 here. A length from a source column is Java's algorithm
/// `"SHA-" + bits`,
/// so 1 is SHA-1, as Flink was recorded to give. Other lengths are not
/// supported: which algorithm names Java knows is not recorded.
fn sha2(bits: i64, bytes: &[u8]) -> Result<String, EvalError> {
    match bits {
        1 => Ok(hex(&Sha1::digest(bytes), false)),
        224 => Ok(hex(&Sha224::digest(bytes), false)),
        256 => Ok(hex(&Sha256::digest(bytes), false)),
        384 => Ok(hex(&Sha384::digest(bytes), false)),
        512 => Ok(hex(&Sha512::digest(bytes), false)),
        other => Err(EvalError::not_supported(format!(
            "SHA2 with the length {other}: Flink asks Java for the algorithm \
             SHA-{other}, and what it does then is not recorded yet"
        ))),
    }
}

/// The bytes as two hexadecimal digits each, in upper or lower case.
fn hex(bytes: &[u8], upper: bool) -> String {
    let digits: &[u8; 16] = if upper {
        b"0123456789ABCDEF"
    } else {
        b"0123456789abcdef"
    };
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(digits[usize::from(byte >> 4)]));
        text.push(char::from(digits[usize::from(byte & 0x0f)]));
    }
    text
}

fn is_base64(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/'
}

/// `FROM_BASE64` of `bytes`, as Java's basic decoder reads them.
///
/// Java's documentation says: a character outside the alphabet is an
/// error; `=` ends the data and is not required, but if it is there, the
/// last group must have the right number of them (two after two
/// characters, one after three). A last group of one character holds no
/// byte, which is an error too. Unused bits set in the last character are
/// ignored, as Flink was recorded to do.
fn from_base64(bytes: &[u8]) -> Result<String, EvalError> {
    let fails = |why: &str| Err(EvalError::job_fails(format!("FROM_BASE64: {why}")));
    let end = bytes.iter().position(|&b| b == b'=').unwrap_or(bytes.len());
    let (data, padding) = bytes.split_at(end);
    if data.iter().any(|&b| !is_base64(b)) {
        return fails("the input has a character outside the Base64 alphabet");
    }
    let left = data.len() % 4;
    if left == 1 {
        return fails("the last group has only one character");
    }
    if !padding.is_empty() {
        let needed = if left == 0 { 0 } else { 4 - left };
        if needed == 0 || padding.len() < needed || padding[..needed].iter().any(|&b| b != b'=') {
            return fails("the last group has the wrong number of '=' characters");
        }
        if padding.len() > needed {
            return Err(EvalError::not_supported(
                "FROM_BASE64 of an input with more after the padding: what Java \
                 does is not checked yet",
            ));
        }
    }
    let decoded = decode(data)?;
    String::from_utf8(decoded).map_err(|_| {
        EvalError::not_supported(
            "FROM_BASE64 that gives bytes that are not UTF-8 text: Flink keeps \
             them, and racewater has no BYTES type yet",
        )
    })
}

/// The bytes of Base64 `data` with no padding, whose characters and length
/// [`from_base64`] has checked, so the decoder accepts it.
fn decode(data: &[u8]) -> Result<Vec<u8>, EvalError> {
    DECODER
        .decode(data)
        .map_err(|error| EvalError::job_fails(format!("FROM_BASE64: {error}")))
}
