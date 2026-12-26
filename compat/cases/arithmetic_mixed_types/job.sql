-- Arithmetic across types: an integer with FLOAT is FLOAT (so BIGINT
-- 8000002 plus 0.1 as FLOAT is 8000002.0), FLOAT plus DOUBLE is FLOAT
-- (the left type wins, as both have precision 15 in Calcite), DECIMAL with
-- DOUBLE is DOUBLE, and DECIMAL with an integer or DECIMAL
-- follows Flink's precision and scale rules. DECIMAL(5, 0) % INT is INT, so
-- adding INT's largest value wraps around. With a NULL operand the result
-- is NULL. Each result is cast to STRING, so the sink keeps the computed
-- value and scale. FLOAT and DOUBLE values stay from 0.001 up to 10^7.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-1',
  'fields.i.end' = '2'
);

CREATE TABLE sink (
  i INT,
  int_plus_float STRING,
  bigint_plus_float STRING,
  float_plus_double STRING,
  decimal_plus_double STRING,
  decimal_times_decimal STRING,
  decimal_mod_decimal STRING,
  decimal_mod_int STRING,
  int_mod_decimal STRING,
  decimal_plus_int STRING,
  decimal_minus_decimal STRING,
  int_div_decimal STRING,
  null_times_double STRING,
  null_decimal_plus STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(i + CAST(0.1 AS FLOAT) AS STRING),
  CAST(CAST(i AS BIGINT) * 4000001 + CAST(0.1 AS FLOAT) AS STRING),
  CAST(CAST(0.1 AS FLOAT) + CAST(i AS DOUBLE) AS STRING),
  CAST(1.5 + CAST(i AS DOUBLE) AS STRING),
  CAST(CAST(i AS DECIMAL(5, 2)) * CAST(i AS DECIMAL(4, 3)) AS STRING),
  CAST(CAST(i AS DECIMAL(5, 2)) * 2.5 % 1.5 AS STRING),
  CAST(CAST(i AS DECIMAL(5, 0)) % 2 + 2147483647 AS STRING),
  CAST(i % CAST(3 AS DECIMAL(5, 0)) AS STRING),
  CAST(CAST(i AS DECIMAL(5, 2)) + i AS STRING),
  CAST(CAST(i AS DECIMAL(5, 2)) - 0.005 AS STRING),
  CAST(i / 3.0 AS STRING),
  CAST(CAST(NULL AS DOUBLE) * i AS STRING),
  CAST(CAST(NULL AS DECIMAL(5, 2)) + i AS STRING)
FROM source;
