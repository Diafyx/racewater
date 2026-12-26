-- CAST from strings: spaces around a number are skipped, a fraction cast to
-- an integer is dropped, DOUBLE and DECIMAL take an exponent, DECIMAL
-- rounds HALF_UP, and BOOLEAN takes 1, 0, yes and F in any case.
CREATE TABLE source (
  i INT,
  s STRING
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '2',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '5'
);

CREATE TABLE sink (
  i INT,
  s_tinyint TINYINT,
  i_smallint SMALLINT,
  padded_int INT,
  fraction_int INT,
  padded_bigint BIGINT,
  s_double DOUBLE,
  exponent_double DOUBLE,
  string_float FLOAT,
  s_float FLOAT,
  s_decimal DECIMAL(4, 2),
  padded_decimal DECIMAL(3, 0),
  half_up_decimal DECIMAL(3, 2),
  exponent_decimal DECIMAL(4, 1),
  digit_boolean BOOLEAN,
  yes_boolean BOOLEAN,
  f_boolean BOOLEAN,
  null_int INT
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(s AS TINYINT),
  CAST(CAST(i AS STRING) AS SMALLINT),
  CAST(' 12 ' AS INT) + i,
  CAST('1.9' AS INT) + i,
  CAST(' -7 ' AS BIGINT) * i,
  CAST(s AS DOUBLE) / 4,
  CAST(' 1e2 ' AS DOUBLE) + i,
  CAST('1.5' AS FLOAT) + i,
  CAST(s AS FLOAT) / 10,
  CAST(s AS DECIMAL(4, 2)),
  CAST(' 2.5 ' AS DECIMAL(3, 0)),
  CAST('0.125' AS DECIMAL(3, 2)),
  CAST('-1.5E1' AS DECIMAL(4, 1)),
  CAST(CAST(i * i % 2 AS STRING) AS BOOLEAN),
  CAST('yes' AS BOOLEAN),
  CAST('F' AS BOOLEAN),
  CAST(CAST(NULL AS STRING) AS INT)
FROM source;
