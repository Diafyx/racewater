-- Integer arithmetic with Flink's result types, made visible by overflow:
-- SMALLINT * SMALLINT is SMALLINT and wraps around; BIGINT % INT and
-- TINYINT % INT are INT, so adding INT's largest value wraps; INT %
-- TINYINT is TINYINT. Negating TINYINT -128, and INT's smallest value
-- divided by -1, wrap around too. With a NULL operand the result is NULL.
-- Each result is cast to STRING, so the sink keeps the computed value.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  i INT,
  smallint_times STRING,
  tinyint_div STRING,
  bigint_mod_int STRING,
  tinyint_mod_int STRING,
  int_mod_tinyint STRING,
  negate_tinyint STRING,
  int_min_div STRING,
  bigint_min_mod STRING,
  bigint_times STRING,
  smallint_minus STRING,
  null_plus STRING,
  div_null STRING,
  negate_null STRING,
  null_mod STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(CAST(i * 100 AS SMALLINT) * CAST(i * 100 AS SMALLINT) AS STRING),
  CAST(CAST(-128 AS TINYINT) / CAST(-i AS TINYINT) AS STRING),
  CAST(CAST(i AS BIGINT) % 5 + 2147483647 AS STRING),
  CAST(CAST(i AS TINYINT) % 100 + 2147483647 AS STRING),
  CAST(i % CAST(100 AS TINYINT) + CAST(127 AS TINYINT) AS STRING),
  CAST(-CAST(i - 129 AS TINYINT) AS STRING),
  CAST((-2147483647 - i) / -1 AS STRING),
  CAST((-9223372036854775807 - CAST(i AS BIGINT)) % -1 AS STRING),
  CAST(CAST(i AS BIGINT) * 4611686018427387904 AS STRING),
  CAST(CAST(i AS SMALLINT) - CAST(32767 AS SMALLINT) - CAST(3 AS SMALLINT) AS STRING),
  CAST(CAST(NULL AS INT) + i AS STRING),
  CAST(i / CAST(NULL AS INT) AS STRING),
  CAST(-CAST(NULL AS BIGINT) AS STRING),
  CAST(CAST(NULL AS TINYINT) % i AS STRING)
FROM source;
