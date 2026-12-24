-- ROUND rounds halves away from zero and TRUNCATE drops digits, for
-- integers, DECIMAL, DOUBLE and FLOAT, with positive, zero and negative
-- digits. An integer result wraps around as Java's intValue does; a DECIMAL
-- gets a type of its own and is NULL when the result does not fit it. A
-- DOUBLE goes through BigDecimal.valueOf, so -0.0 becomes 0.0 and 2.675
-- rounds to 2.68. Each result is cast to STRING, so the sink keeps the scale.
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
  round_int STRING,
  truncate_int STRING,
  round_tinyint_wraps STRING,
  round_bigint_wraps STRING,
  round_decimal_1 STRING,
  round_decimal_0 STRING,
  round_decimal_minus_1 STRING,
  round_decimal_overflow STRING,
  truncate_decimal_1 STRING,
  truncate_decimal_minus_1 STRING,
  round_double_1 STRING,
  round_double_0 STRING,
  round_double_digits STRING,
  round_negative_zero STRING,
  truncate_double_1 STRING,
  truncate_negative_zero STRING,
  round_float_1 STRING,
  truncate_float_2 STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(ROUND(i * 5, -1) AS STRING),
  CAST(TRUNCATE(i * 5, -1) AS STRING),
  CAST(ROUND(CAST(i AS TINYINT) + CAST(124 AS TINYINT), -1) AS STRING),
  CAST(ROUND(CAST(i AS BIGINT) + 9223372036854775804, -1) AS STRING),
  CAST(ROUND(CAST(i AS DECIMAL(5, 2)) / 4, 1) AS STRING),
  CAST(ROUND(CAST(i AS DECIMAL(5, 2)) / 2) AS STRING),
  CAST(ROUND(CAST(i AS DECIMAL(5, 2)) * 5, -1) AS STRING),
  CAST(ROUND(CAST(i AS DECIMAL(38, 0)) + CAST('99999999999999999999999999999999999995' AS DECIMAL(38, 0)), -1) AS STRING),
  CAST(TRUNCATE(CAST(i AS DECIMAL(5, 2)) / 4, 1) AS STRING),
  CAST(TRUNCATE(CAST(i AS DECIMAL(5, 2)) * 5, -1) AS STRING),
  CAST(ROUND(CAST(i AS DOUBLE) / 4, 1) AS STRING),
  CAST(ROUND(CAST(i AS DOUBLE) / 2) AS STRING),
  CAST(ROUND(CAST(i AS DOUBLE) * 0.001e0 + 2.675e0, 2) AS STRING),
  CAST(ROUND(-(CAST(i AS DOUBLE) * 0e0), 1) AS STRING),
  CAST(TRUNCATE(CAST(i AS DOUBLE) / 4, 1) AS STRING),
  CAST(TRUNCATE(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(ROUND(CAST(i AS FLOAT) / 4, 1) AS STRING),
  CAST(TRUNCATE(CAST(i AS FLOAT) / 10, 2) AS STRING)
FROM source;
