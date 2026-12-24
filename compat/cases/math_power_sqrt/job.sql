-- POWER and SQRT. Flink computes POWER with Math.pow, and SQRT(x) as
-- POWER(x, 0.5): SQRT(-0.0) is 0.0 and SQRT(-Infinity) is Infinity. In
-- Java, 1 or -1 to an infinite power is NaN.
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
  square STRING,
  inverse STRING,
  decimal_half STRING,
  decimal_base STRING,
  two_to_the STRING,
  special_squared STRING,
  zero_inverse STRING,
  to_infinity STRING,
  sqrt_i STRING,
  sqrt_zero STRING,
  sqrt_special STRING,
  sqrt_decimal STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(POWER(i, 2) AS STRING),
  CAST(POWER(i, -1) AS STRING),
  CAST(POWER(i, 0.5) AS STRING),
  CAST(POWER(CAST(i AS DECIMAL(5, 2)) / 4, i) AS STRING),
  CAST(POWER(2, i * 3) AS STRING),
  CAST(POWER(CAST(i AS DOUBLE) / 0e0, 2) AS STRING),
  CAST(POWER(-(CAST(i AS DOUBLE) * 0e0), -1) AS STRING),
  CAST(POWER(i, CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(SQRT(i) AS STRING),
  CAST(SQRT(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(SQRT(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(SQRT(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING)
FROM source;
