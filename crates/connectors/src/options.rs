//! The table options of a connector, as the `WITH` clause gives them.

use std::collections::BTreeMap;

use arrow_schema::DataType;

use crate::Error;

/// The options of one table, taken out one by one as the connector reads
/// them, so that the options nobody read can be rejected at the end.
pub(crate) struct Options<'a> {
    left: BTreeMap<&'a str, &'a str>,
}

impl<'a> Options<'a> {
    /// Reads the key and value pairs. A key given twice is rejected.
    pub(crate) fn new<K: AsRef<str>, V: AsRef<str>>(pairs: &'a [(K, V)]) -> Result<Self, Error> {
        let mut left = BTreeMap::new();
        for (key, value) in pairs {
            let key = key.as_ref();
            if left.insert(key, value.as_ref()).is_some() {
                return Err(Error::not_supported(format!("option '{key}' given twice")));
            }
        }
        Ok(Self { left })
    }

    /// Takes the value of `key` out, if it is there.
    pub(crate) fn take(&mut self, key: &str) -> Option<&'a str> {
        self.left.remove(key)
    }

    /// Checks that `connector` is `name`.
    pub(crate) fn take_connector(&mut self, name: &str) -> Result<(), Error> {
        match self.take("connector") {
            Some(value) if value == name => Ok(()),
            Some(value) => Err(Error::not_supported(format!(
                "connector '{value}' where the '{name}' connector was expected"
            ))),
            None => Err(Error::not_supported(format!(
                "a table without the 'connector' option where the '{name}' connector was expected"
            ))),
        }
    }

    /// The first option, in key order, that was not taken out, if any.
    pub(crate) fn first_left(&self) -> Option<&'a str> {
        self.left.keys().next().copied()
    }
}

/// The Flink name of the SQL type that racewater maps to `data_type`.
///
/// CHAR, VARCHAR and STRING all map to `Utf8`, so `Utf8` is named STRING.
pub(crate) fn flink_type(data_type: &DataType) -> String {
    match data_type {
        DataType::Boolean => "BOOLEAN".to_owned(),
        DataType::Int8 => "TINYINT".to_owned(),
        DataType::Int16 => "SMALLINT".to_owned(),
        DataType::Int32 => "INT".to_owned(),
        DataType::Int64 => "BIGINT".to_owned(),
        DataType::Float32 => "FLOAT".to_owned(),
        DataType::Float64 => "DOUBLE".to_owned(),
        DataType::Decimal128(precision, scale) => format!("DECIMAL({precision}, {scale})"),
        DataType::Utf8 => "STRING".to_owned(),
        other => format!("Arrow type {other}"),
    }
}

#[cfg(test)]
mod tests {
    use arrow_schema::DataType;

    use super::{Options, flink_type};

    #[test]
    fn a_key_given_twice_is_rejected() {
        let pairs = [("connector", "print"), ("connector", "print")];
        let error = Options::new(&pairs).err().unwrap();
        assert_eq!(error.message(), "option 'connector' given twice");
    }

    #[test]
    fn options_are_taken_out_once() {
        let pairs = [("b", "2"), ("a", "1")];
        let mut options = Options::new(&pairs).unwrap();
        assert_eq!(options.first_left(), Some("a"));
        assert_eq!(options.take("a"), Some("1"));
        assert_eq!(options.take("a"), None);
        assert_eq!(options.first_left(), Some("b"));
    }

    #[test]
    fn the_connector_must_match() {
        let pairs = [("connector", "datagen")];
        assert!(
            Options::new(&pairs)
                .unwrap()
                .take_connector("datagen")
                .is_ok()
        );
        let error = Options::new(&pairs)
            .unwrap()
            .take_connector("print")
            .unwrap_err();
        assert_eq!(
            error.message(),
            "connector 'datagen' where the 'print' connector was expected"
        );
        let none: [(&str, &str); 0] = [];
        let error = Options::new(&none)
            .unwrap()
            .take_connector("print")
            .unwrap_err();
        assert_eq!(
            error.message(),
            "a table without the 'connector' option where the 'print' connector was expected"
        );
    }

    #[test]
    fn flink_type_names() {
        let names = [
            (DataType::Boolean, "BOOLEAN"),
            (DataType::Int8, "TINYINT"),
            (DataType::Int16, "SMALLINT"),
            (DataType::Int32, "INT"),
            (DataType::Int64, "BIGINT"),
            (DataType::Float32, "FLOAT"),
            (DataType::Float64, "DOUBLE"),
            (DataType::Decimal128(10, 2), "DECIMAL(10, 2)"),
            (DataType::Utf8, "STRING"),
            (DataType::Date32, "Arrow type Date32"),
        ];
        for (data_type, name) in names {
            assert_eq!(flink_type(&data_type), name);
        }
    }
}
