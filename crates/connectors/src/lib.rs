//! The connectors of racewater: the sources and sinks of Flink SQL tables.
//!
//! - [`datagen`]: the `datagen` source, as Arrow record batches of the rows
//!   Flink generates for sequence fields.
//! - [`print`](mod@print): the `print` sink, as the lines Flink prints for each row.
//!
//! Both read the table options as the `WITH` clause gives them, key and
//! value pairs such as `("connector", "datagen")`, and reject what racewater
//! does not support with an [`Error`] that names it.
//!
//! Columns are Arrow arrays, with these types for the Flink types:
//!
//! | Flink | Arrow |
//! | --- | --- |
//! | BOOLEAN | `Boolean` |
//! | TINYINT | `Int8` |
//! | SMALLINT | `Int16` |
//! | INT | `Int32` |
//! | BIGINT | `Int64` |
//! | FLOAT | `Float32` |
//! | DOUBLE | `Float64` |
//! | DECIMAL(p, s) | `Decimal128(p, s)` |
//! | CHAR(n), VARCHAR(n), STRING | `Utf8` |
//!
//! A column is nullable when its Arrow field is.

pub mod datagen;
mod error;
mod java;
mod options;
pub mod print;

pub use error::{Error, ErrorKind};
