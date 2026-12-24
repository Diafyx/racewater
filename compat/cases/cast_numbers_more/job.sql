-- More CASTs: BOOLEAN to numbers and strings, DOUBLE and FLOAT to strings
-- (only from 0.001 up to 10^7, where racewater's text is known to be Java
-- 17's: the shortest digits, with no exponent), DECIMAL and DOUBLE
-- to integers (truncated, then wrapped; DOUBLE saturates at INT's range
-- first), BIGINT to INT (wrapped), DECIMAL to DOUBLE and FLOAT, FLOAT to
-- DECIMAL (through the FLOAT's exact DOUBLE value), and numbers to CHAR
-- (padded) and VARCHAR (cut).
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-3',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  i INT,
  boolean_string STRING,
  boolean_int INT,
  boolean_double DOUBLE,
  boolean_tinyint TINYINT,
  double_large STRING,
  double_third STRING,
  double_thousandth STRING,
  float_tenth STRING,
  decimal_to_int INT,
  double_to_tinyint TINYINT,
  double_to_int INT,
  double_to_smallint SMALLINT,
  decimal_to_double DOUBLE,
  decimal_to_float FLOAT,
  int_to_char CHAR(4),
  string_to_varchar VARCHAR(2),
  decimal_string STRING,
  bigint_to_int INT,
  decimal_to_bigint BIGINT,
  float_to_decimal DECIMAL(12, 9),
  null_to_double DOUBLE
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(i > 0 AS STRING),
  CAST(i > 0 AS INT),
  CAST(i > 0 AS DOUBLE),
  CAST(i > 0 AS TINYINT),
  CAST(CAST(i AS DOUBLE) * 3333333 AS STRING),
  CAST(CAST(i AS DOUBLE) / 3 AS STRING),
  CAST(CAST(i AS DOUBLE) / 1000 AS STRING),
  CAST(CAST(i AS FLOAT) / 10 AS STRING),
  CAST(CAST(i AS DECIMAL(4, 1)) * 1.7 AS INT),
  CAST(CAST(i AS DOUBLE) * 100 AS TINYINT),
  CAST(CAST(i AS DOUBLE) * 1e10 AS INT),
  CAST(CAST(i AS DOUBLE) * 1e10 AS SMALLINT),
  CAST(CAST(i AS DECIMAL(5, 1)) / 4 AS DOUBLE),
  CAST(CAST(i AS DECIMAL(5, 1)) / 3 AS FLOAT),
  CAST(i AS CHAR(4)),
  CAST(CAST(i * 1000 AS STRING) AS VARCHAR(2)),
  CAST(CAST(i AS DECIMAL(5, 2)) AS STRING),
  CAST(CAST(i AS BIGINT) * 3000000000 AS INT),
  CAST(CAST(i AS DECIMAL(20, 0)) * 4000000000000000000 AS BIGINT),
  CAST(CAST(i AS FLOAT) / 10 AS DECIMAL(12, 9)),
  CAST(CAST(NULL AS INT) AS DOUBLE)
FROM source;
