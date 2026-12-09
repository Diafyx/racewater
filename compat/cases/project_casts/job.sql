-- CAST between the v0.1.0 types: widening, narrowing with overflow,
-- truncation of fractions, numbers to BOOLEAN and strings, strings to
-- numbers, and strings cut or padded to a length.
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
  s STRING,
  to_bigint BIGINT,
  to_float FLOAT,
  to_double DOUBLE,
  to_decimal DECIMAL(5, 1),
  to_boolean BOOLEAN,
  to_string STRING,
  to_tinyint_overflow TINYINT,
  third_to_int INT,
  s_to_int INT,
  s_to_char CHAR(3),
  i_to_varchar VARCHAR(1)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  s,
  CAST(i AS BIGINT),
  CAST(i AS FLOAT),
  CAST(i AS DOUBLE),
  CAST(i AS DECIMAL(5, 1)),
  CAST(i AS BOOLEAN),
  CAST(i AS STRING),
  CAST(i * 100 AS TINYINT),
  CAST(CAST(i AS DOUBLE) / 3 AS INT),
  CAST(s AS INT),
  CAST(s AS CHAR(3)),
  CAST(i AS VARCHAR(1))
FROM source;
