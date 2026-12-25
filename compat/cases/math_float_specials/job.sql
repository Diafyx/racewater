-- ABS, SIGN and CEILING on NaN, the infinities, both zeros and halves, for
-- DOUBLE, FLOAT and DECIMAL. x / 0e0 gives -Infinity, NaN or Infinity by the
-- sign of x, and -(x * 0e0) gives -0.0 for x >= 0 and 0.0 for x < 0.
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
  special STRING,
  abs_special STRING,
  sign_special STRING,
  ceiling_special STRING,
  zero STRING,
  abs_zero STRING,
  sign_zero STRING,
  ceiling_zero STRING,
  ceiling_half STRING,
  ceiling_float_half STRING,
  sign_float STRING,
  abs_float_special STRING,
  ceiling_decimal STRING,
  sign_decimal STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(CAST(i AS DOUBLE) / 0e0 AS STRING),
  CAST(ABS(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(SIGN(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(CEILING(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(-(CAST(i AS DOUBLE) * 0e0) AS STRING),
  CAST(ABS(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(SIGN(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(CEILING(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(CEILING(CAST(i AS DOUBLE) / 2) AS STRING),
  CAST(CEILING(CAST(i AS FLOAT) / 2) AS STRING),
  CAST(SIGN(CAST(i AS FLOAT) / 2) AS STRING),
  CAST(ABS(CAST(CAST(i AS DOUBLE) / 0e0 AS FLOAT)) AS STRING),
  CAST(CEILING(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING),
  CAST(SIGN(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING)
FROM source;
