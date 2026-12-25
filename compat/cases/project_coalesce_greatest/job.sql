-- COALESCE, IFNULL, GREATEST and LEAST: Flink's common type of the
-- arguments, NULLs, and the order GREATEST and LEAST use for floats (Java's
-- compareTo: NaN above everything, -0.0 below 0.0). Each result is cast to
-- STRING.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '2'
);

CREATE TABLE sink (
  i INT,
  coalesce_int STRING,
  coalesce_bigint STRING,
  coalesce_decimals STRING,
  coalesce_strings STRING,
  coalesce_float_double STRING,
  ifnull_int STRING,
  ifnull_bigint STRING,
  greatest_int STRING,
  least_int STRING,
  greatest_with_null STRING,
  greatest_int_decimal STRING,
  greatest_float_double STRING,
  greatest_nan STRING,
  least_nan STRING,
  greatest_zeros STRING,
  least_zeros STRING,
  greatest_float_zeros STRING,
  least_float_zeros STRING,
  greatest_strings STRING,
  least_strings STRING,
  greatest_booleans BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(COALESCE(NULLIF(i, 0), 100) AS STRING),
  CAST(COALESCE(NULLIF(i, 0), NULLIF(i, 1), CAST(i AS BIGINT) * 1000) AS STRING),
  CAST(COALESCE(CAST(NULLIF(i, 0) AS DECIMAL(4, 1)), 2.25) AS STRING),
  CAST(COALESCE(CASE WHEN i > 0 THEN 'ab' END, 'c') AS STRING),
  CAST(COALESCE(CAST(NULLIF(i, 0) AS FLOAT), CAST(i AS DOUBLE) / 4) AS STRING),
  CAST(IFNULL(NULLIF(i, 0), 7) AS STRING),
  CAST(IFNULL(CAST(NULLIF(i, 0) AS BIGINT), 7) AS STRING),
  CAST(GREATEST(i, 0) AS STRING),
  CAST(LEAST(i, 0) AS STRING),
  CAST(GREATEST(i, NULLIF(i, 1), -1) AS STRING),
  CAST(GREATEST(i, 1.5) AS STRING),
  CAST(GREATEST(CAST(i AS FLOAT), CAST(i AS DOUBLE) / 4) AS STRING),
  CAST(GREATEST(CAST(i AS DOUBLE) / CAST(0 AS DOUBLE), 1.5e0) AS STRING),
  CAST(LEAST(CAST(i AS DOUBLE) / CAST(0 AS DOUBLE), 1.5e0) AS STRING),
  CAST(GREATEST(CAST(i AS DOUBLE), -CAST(i AS DOUBLE)) AS STRING),
  CAST(LEAST(CAST(i AS DOUBLE), -CAST(i AS DOUBLE)) AS STRING),
  CAST(GREATEST(-CAST(i AS FLOAT), CAST(i AS FLOAT)) AS STRING),
  CAST(LEAST(-CAST(i AS FLOAT), CAST(i AS FLOAT)) AS STRING),
  CAST(GREATEST(CAST(i AS STRING), CAST('0' AS STRING)) AS STRING),
  CAST(LEAST(CAST(i AS STRING), CAST('0' AS STRING)) AS STRING),
  GREATEST(i > 0, i < -1)
FROM source;
