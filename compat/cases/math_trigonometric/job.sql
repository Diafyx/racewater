-- SIN, COS, TAN, COT, ASIN, ACOS, ATAN and ATAN2, with PI() and E(). Flink
-- computes them with java.lang.Math on DOUBLE values; COT(x) is
-- 1.0 / TAN(x), so COT(0) is Infinity and COT(-0.0) is -Infinity.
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
  sin_i STRING,
  cos_i STRING,
  tan_i STRING,
  cot_i STRING,
  sin_zero STRING,
  cot_zero STRING,
  sin_special STRING,
  sin_decimal STRING,
  asin_quarter STRING,
  acos_quarter STRING,
  asin_i STRING,
  atan_i STRING,
  atan2_i STRING,
  atan2_zero STRING,
  atan2_decimal STRING,
  pi STRING,
  e STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(SIN(i) AS STRING),
  CAST(COS(i) AS STRING),
  CAST(TAN(i) AS STRING),
  CAST(COT(i) AS STRING),
  CAST(SIN(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(COT(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(SIN(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(SIN(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING),
  CAST(ASIN(CAST(i AS DOUBLE) / 4) AS STRING),
  CAST(ACOS(CAST(i AS DOUBLE) / 4) AS STRING),
  CAST(ASIN(i) AS STRING),
  CAST(ATAN(i) AS STRING),
  CAST(ATAN2(i, 2) AS STRING),
  CAST(ATAN2(-(CAST(i AS DOUBLE) * 0e0), -1) AS STRING),
  CAST(ATAN2(CAST(i AS DECIMAL(5, 2)), CAST(2 AS DECIMAL(5, 2))) AS STRING),
  CAST(PI() AS STRING),
  CAST(E() AS STRING)
FROM source;
