//! The Flink types racewater supports, and the Arrow type of each.
//!
//! A type as written ([`ast::DataType`]) leaves out lengths and precisions;
//! [`SqlType::resolve`] fills them in with Flink's defaults and checks the
//! limits Flink checks.

use std::fmt;

use arrow_schema::DataType as ArrowType;

use crate::ast;
use crate::error::Error;
use crate::span::Span;

/// The largest precision of `DECIMAL`.
pub const MAX_DECIMAL_PRECISION: u8 = 38;

/// The largest length of `CHAR` and `VARCHAR`. `STRING` is
/// `VARCHAR(2147483647)`.
pub const MAX_LENGTH: u32 = 2_147_483_647;

/// The precision of `DECIMAL` written without one.
const DEFAULT_DECIMAL_PRECISION: u8 = 10;

/// A Flink type with every length and precision known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SqlType {
    /// `BOOLEAN`.
    Boolean,
    /// `TINYINT`, 1 byte.
    TinyInt,
    /// `SMALLINT`, 2 bytes.
    SmallInt,
    /// `INT`, 4 bytes.
    Int,
    /// `BIGINT`, 8 bytes.
    BigInt,
    /// `FLOAT`, 4 bytes.
    Float,
    /// `DOUBLE`, 8 bytes.
    Double,
    /// `DECIMAL(precision, scale)`.
    Decimal {
        /// The number of digits, 1 to 38.
        precision: u8,
        /// The digits after the point, 0 to the precision.
        scale: u8,
    },
    /// `CHAR(length)`: strings padded to the length.
    Char(u32),
    /// `VARCHAR(length)`. `STRING` is `VARCHAR(2147483647)`.
    Varchar(u32),
}

impl SqlType {
    /// The type `written` means in Flink, or why racewater does not take it.
    ///
    /// `span` is where the type is written. Flink's defaults: `DECIMAL` is
    /// `DECIMAL(10, 0)`, `DECIMAL(p)` is `DECIMAL(p, 0)`, `CHAR` is
    /// `CHAR(1)`, and `VARCHAR` is `VARCHAR(2147483647)`, as `STRING`.
    ///
    /// # Errors
    ///
    /// A precision, scale or length that Flink rejects, and the ones Flink
    /// treats in a special way that racewater does not follow yet: a
    /// `DECIMAL` precision above 38, which Flink lowers to 38 without a
    /// message, and a length of 0.
    pub fn resolve(written: ast::DataType, span: Span) -> Result<Self, Error> {
        match written {
            ast::DataType::Boolean => Ok(Self::Boolean),
            ast::DataType::TinyInt => Ok(Self::TinyInt),
            ast::DataType::SmallInt => Ok(Self::SmallInt),
            ast::DataType::Int => Ok(Self::Int),
            ast::DataType::BigInt => Ok(Self::BigInt),
            ast::DataType::Float => Ok(Self::Float),
            ast::DataType::Double => Ok(Self::Double),
            ast::DataType::Decimal { precision, scale } => decimal(precision, scale, span),
            ast::DataType::Char(length) => Ok(Self::Char(self::length("CHAR", length, 1, span)?)),
            ast::DataType::Varchar(length) => Ok(Self::Varchar(self::length(
                "VARCHAR", length, MAX_LENGTH, span,
            )?)),
            ast::DataType::String => Ok(Self::Varchar(MAX_LENGTH)),
        }
    }

    /// The Arrow type that holds values of this type.
    ///
    /// `CHAR` and `VARCHAR` both use `Utf8`: the length is a rule for
    /// casts, and the values carry their padding.
    #[must_use]
    pub fn arrow(self) -> ArrowType {
        match self {
            Self::Boolean => ArrowType::Boolean,
            Self::TinyInt => ArrowType::Int8,
            Self::SmallInt => ArrowType::Int16,
            Self::Int => ArrowType::Int32,
            Self::BigInt => ArrowType::Int64,
            Self::Float => ArrowType::Float32,
            Self::Double => ArrowType::Float64,
            Self::Decimal { precision, scale } => {
                // The scale is at most 38, so it always fits.
                ArrowType::Decimal128(precision, scale.cast_signed())
            }
            Self::Char(_) | Self::Varchar(_) => ArrowType::Utf8,
        }
    }
}

/// Flink's name for the type, as it prints it.
impl fmt::Display for SqlType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Boolean => f.write_str("BOOLEAN"),
            Self::TinyInt => f.write_str("TINYINT"),
            Self::SmallInt => f.write_str("SMALLINT"),
            Self::Int => f.write_str("INT"),
            Self::BigInt => f.write_str("BIGINT"),
            Self::Float => f.write_str("FLOAT"),
            Self::Double => f.write_str("DOUBLE"),
            Self::Decimal { precision, scale } => write!(f, "DECIMAL({precision}, {scale})"),
            Self::Char(length) => write!(f, "CHAR({length})"),
            Self::Varchar(MAX_LENGTH) => f.write_str("STRING"),
            Self::Varchar(length) => write!(f, "VARCHAR({length})"),
        }
    }
}

fn decimal(precision: Option<u64>, scale: Option<u64>, span: Span) -> Result<SqlType, Error> {
    let precision = precision.unwrap_or(DEFAULT_DECIMAL_PRECISION.into());
    let scale = scale.unwrap_or(0);
    if precision == 0 {
        return Err(Error::invalid(
            span,
            "the precision of DECIMAL must be between 1 and 38",
        ));
    }
    let Ok(precision @ 1..=MAX_DECIMAL_PRECISION) = u8::try_from(precision) else {
        return Err(Error::not_supported(
            span,
            format!("DECIMAL({precision}): Flink lowers a precision above 38 to 38"),
        ));
    };
    match u8::try_from(scale) {
        Ok(scale) if scale <= precision => Ok(SqlType::Decimal { precision, scale }),
        _ => Err(Error::invalid(
            span,
            format!("the scale of DECIMAL must be between 0 and the precision {precision}"),
        )),
    }
}

fn length(name: &str, length: Option<u64>, default: u32, span: Span) -> Result<u32, Error> {
    match length {
        None => Ok(default),
        Some(0) => Err(Error::not_supported(span, format!("{name}(0)"))),
        Some(length) => match u32::try_from(length) {
            Ok(length) if length <= MAX_LENGTH => Ok(length),
            _ => Err(Error::invalid(
                span,
                format!("the length of {name} must be between 1 and {MAX_LENGTH}"),
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use arrow_schema::DataType as ArrowType;

    use super::{MAX_LENGTH, SqlType};
    use crate::ast::DataType;
    use crate::error::ErrorKind;
    use crate::span::{Location, Span};

    fn span() -> Span {
        Span::new(Location::new(2, 5), Location::new(2, 9))
    }

    fn resolve(written: DataType) -> SqlType {
        SqlType::resolve(written, span()).unwrap()
    }

    fn reject(written: DataType) -> (ErrorKind, String) {
        let error = SqlType::resolve(written, span()).unwrap_err();
        assert_eq!(error.span(), span());
        (error.kind(), error.message().to_owned())
    }

    #[test]
    fn each_type_has_its_arrow_type_and_name() {
        let cases = [
            (DataType::Boolean, ArrowType::Boolean, "BOOLEAN"),
            (DataType::TinyInt, ArrowType::Int8, "TINYINT"),
            (DataType::SmallInt, ArrowType::Int16, "SMALLINT"),
            (DataType::Int, ArrowType::Int32, "INT"),
            (DataType::BigInt, ArrowType::Int64, "BIGINT"),
            (DataType::Float, ArrowType::Float32, "FLOAT"),
            (DataType::Double, ArrowType::Float64, "DOUBLE"),
            (
                DataType::Decimal {
                    precision: Some(12),
                    scale: Some(3),
                },
                ArrowType::Decimal128(12, 3),
                "DECIMAL(12, 3)",
            ),
            (DataType::Char(Some(5)), ArrowType::Utf8, "CHAR(5)"),
            (DataType::Varchar(Some(20)), ArrowType::Utf8, "VARCHAR(20)"),
            (DataType::String, ArrowType::Utf8, "STRING"),
        ];
        for (written, arrow, name) in cases {
            let resolved = resolve(written);
            assert_eq!(resolved.arrow(), arrow, "{name}");
            assert_eq!(resolved.to_string(), name);
        }
    }

    #[test]
    fn left_out_lengths_and_precisions_take_flinks_defaults() {
        let decimal = |precision, scale| DataType::Decimal { precision, scale };
        assert_eq!(
            resolve(decimal(None, None)),
            SqlType::Decimal {
                precision: 10,
                scale: 0
            }
        );
        assert_eq!(
            resolve(decimal(Some(7), None)),
            SqlType::Decimal {
                precision: 7,
                scale: 0
            }
        );
        assert_eq!(resolve(DataType::Char(None)), SqlType::Char(1));
        assert_eq!(
            resolve(DataType::Varchar(None)),
            SqlType::Varchar(MAX_LENGTH)
        );
        assert_eq!(resolve(DataType::Varchar(None)).to_string(), "STRING");
    }

    #[test]
    fn the_limits_themselves_are_taken() {
        let decimal = |precision, scale| DataType::Decimal {
            precision: Some(precision),
            scale: Some(scale),
        };
        assert_eq!(
            resolve(decimal(38, 38)),
            SqlType::Decimal {
                precision: 38,
                scale: 38
            }
        );
        assert_eq!(resolve(decimal(1, 0)).arrow(), ArrowType::Decimal128(1, 0));
        assert_eq!(
            resolve(DataType::Char(Some(MAX_LENGTH.into()))),
            SqlType::Char(MAX_LENGTH)
        );
        assert_eq!(
            resolve(DataType::Varchar(Some(MAX_LENGTH.into()))),
            SqlType::Varchar(MAX_LENGTH)
        );
    }

    #[test]
    fn decimal_limits_are_checked() {
        let decimal = |precision, scale| DataType::Decimal { precision, scale };
        assert_eq!(
            reject(decimal(Some(0), None)),
            (
                ErrorKind::Invalid,
                "the precision of DECIMAL must be between 1 and 38".to_owned()
            )
        );
        assert_eq!(
            reject(decimal(Some(39), Some(2))),
            (
                ErrorKind::NotSupported,
                "DECIMAL(39): Flink lowers a precision above 38 to 38".to_owned()
            )
        );
        assert_eq!(reject(decimal(Some(300), None)).0, ErrorKind::NotSupported);
        assert_eq!(
            reject(decimal(Some(5), Some(6))),
            (
                ErrorKind::Invalid,
                "the scale of DECIMAL must be between 0 and the precision 5".to_owned()
            )
        );
        assert_eq!(reject(decimal(Some(5), Some(1000))).0, ErrorKind::Invalid);
    }

    #[test]
    fn string_lengths_are_checked() {
        assert_eq!(
            reject(DataType::Char(Some(0))),
            (ErrorKind::NotSupported, "CHAR(0)".to_owned())
        );
        assert_eq!(
            reject(DataType::Varchar(Some(0))),
            (ErrorKind::NotSupported, "VARCHAR(0)".to_owned())
        );
        let too_long = u64::from(MAX_LENGTH) + 1;
        assert_eq!(
            reject(DataType::Char(Some(too_long))),
            (
                ErrorKind::Invalid,
                "the length of CHAR must be between 1 and 2147483647".to_owned()
            )
        );
        assert_eq!(
            reject(DataType::Varchar(Some(u64::MAX))),
            (
                ErrorKind::Invalid,
                "the length of VARCHAR must be between 1 and 2147483647".to_owned()
            )
        );
    }
}
