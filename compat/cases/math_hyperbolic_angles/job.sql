-- SINH, COSH, TANH, DEGREES and RADIANS on integers, DECIMAL and the special
-- DOUBLE values. Flink computes them with java.lang.Math on DOUBLE values.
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
  sinh_i STRING,
  cosh_i STRING,
  tanh_i STRING,
  sinh_zero STRING,
  cosh_special STRING,
  tanh_special STRING,
  tanh_decimal STRING,
  degrees_i STRING,
  degrees_pi STRING,
  radians_i STRING,
  radians_right_angles STRING,
  radians_decimal STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(SINH(i) AS STRING),
  CAST(COSH(i) AS STRING),
  CAST(TANH(i) AS STRING),
  CAST(SINH(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(COSH(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(TANH(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(TANH(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING),
  CAST(DEGREES(i) AS STRING),
  CAST(DEGREES(PI()) AS STRING),
  CAST(RADIANS(i) AS STRING),
  CAST(RADIANS(i * 90) AS STRING),
  CAST(RADIANS(CAST(i AS DECIMAL(5, 2)) * 45) AS STRING)
FROM source;
