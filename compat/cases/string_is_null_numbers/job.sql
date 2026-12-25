-- IS_DIGIT and IS_DECIMAL of a number of each type, NULL in the second
-- row. Flink's generated code passes a default value of the type for NULL,
-- so a NULL is expected to give what the other rows give: IS_DIGIT TRUE for
-- the integer types, IS_DECIMAL TRUE except for a DECIMAL.
CREATE TABLE source (
  s STRING,
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '3',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  s STRING,
  digit_tinyint BOOLEAN,
  digit_smallint BOOLEAN,
  digit_int BOOLEAN,
  digit_bigint BOOLEAN,
  digit_float BOOLEAN,
  digit_double BOOLEAN,
  digit_decimal BOOLEAN,
  decimal_tinyint BOOLEAN,
  decimal_smallint BOOLEAN,
  decimal_int BOOLEAN,
  decimal_bigint BOOLEAN,
  decimal_float BOOLEAN,
  decimal_double BOOLEAN,
  decimal_decimal BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  IS_DIGIT(CAST(NULLIF(i, 2) AS TINYINT)),
  IS_DIGIT(CAST(NULLIF(i, 2) AS SMALLINT)),
  IS_DIGIT(NULLIF(i, 2)),
  IS_DIGIT(CAST(NULLIF(i, 2) AS BIGINT)),
  IS_DIGIT(CAST(NULLIF(i, 2) AS FLOAT)),
  IS_DIGIT(CAST(NULLIF(i, 2) AS DOUBLE)),
  IS_DIGIT(CAST(NULLIF(i, 2) AS DECIMAL(5, 2))),
  IS_DECIMAL(CAST(NULLIF(i, 2) AS TINYINT)),
  IS_DECIMAL(CAST(NULLIF(i, 2) AS SMALLINT)),
  IS_DECIMAL(NULLIF(i, 2)),
  IS_DECIMAL(CAST(NULLIF(i, 2) AS BIGINT)),
  IS_DECIMAL(CAST(NULLIF(i, 2) AS FLOAT)),
  IS_DECIMAL(CAST(NULLIF(i, 2) AS DOUBLE)),
  IS_DECIMAL(CAST(NULLIF(i, 2) AS DECIMAL(5, 2)))
FROM source;
