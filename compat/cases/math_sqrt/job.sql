-- SQRT, which Flink computes as POWER(x, 0.5) with Math.pow: SQRT(-0.0) is
-- 0.0 and SQRT(-Infinity) is Infinity. The case math_power_sqrt has POWER
-- too.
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
  sqrt_i STRING,
  sqrt_zero STRING,
  sqrt_special STRING,
  sqrt_decimal STRING,
  sqrt_thousands STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(SQRT(i) AS STRING),
  CAST(SQRT(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(SQRT(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(SQRT(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING),
  CAST(SQRT(CAST(i AS DOUBLE) * 1000 + 5000) AS STRING)
FROM source;
