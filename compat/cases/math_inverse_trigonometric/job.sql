-- ASIN, ACOS, ATAN and ATAN2, with PI() and E(). Flink computes them with
-- java.lang.Math on DOUBLE values, which gives fdlibm's results for these.
-- ATAN2(y, x) takes y first. The cases math_trigonometric and
-- math_hyperbolic_angles have the other functions.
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
  asin_quarter STRING,
  acos_quarter STRING,
  asin_i STRING,
  acos_i STRING,
  atan_i STRING,
  atan_special STRING,
  atan2_i STRING,
  atan2_zero STRING,
  atan2_huge STRING,
  atan2_special STRING,
  atan2_decimal STRING,
  pi STRING,
  e STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(ASIN(CAST(i AS DOUBLE) / 4) AS STRING),
  CAST(ACOS(CAST(i AS DOUBLE) / 4) AS STRING),
  CAST(ASIN(i) AS STRING),
  CAST(ACOS(i) AS STRING),
  CAST(ATAN(i) AS STRING),
  CAST(ATAN(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(ATAN2(i, 2) AS STRING),
  CAST(ATAN2(-(CAST(i AS DOUBLE) * 0e0), -1) AS STRING),
  CAST(ATAN2(1e300, i) AS STRING),
  CAST(ATAN2(CAST(i AS DOUBLE) / 0e0, i - 1) AS STRING),
  CAST(ATAN2(CAST(i AS DECIMAL(5, 2)), CAST(2 AS DECIMAL(5, 2))) AS STRING),
  CAST(PI() AS STRING),
  CAST(E() AS STRING)
FROM source;
