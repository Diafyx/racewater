-- EXP, LN, LOG, LOG10 and LOG2 on integers, DECIMAL and the special DOUBLE
-- values. Flink computes them with java.lang.Math on DOUBLE values; LOG2(x)
-- is LN(x) / LN(2) and LOG(b, x) is LN(x) / LN(b), with no check of the
-- base, so LOG(1, 8) is Infinity. Logarithms of zero and of negative numbers
-- are -Infinity and NaN, not errors.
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
  exp_i STRING,
  exp_decimal STRING,
  exp_special STRING,
  exp_huge STRING,
  ln_i STRING,
  ln_special STRING,
  ln_zero STRING,
  log_i STRING,
  log10_i STRING,
  log2_i STRING,
  log_base_2 STRING,
  log_of_8 STRING,
  log_decimal STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(EXP(i) AS STRING),
  CAST(EXP(CAST(i AS DECIMAL(5, 2)) / 4) AS STRING),
  CAST(EXP(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(EXP(i * 1000) AS STRING),
  CAST(LN(i) AS STRING),
  CAST(LN(CAST(i AS DOUBLE) / 0e0) AS STRING),
  CAST(LN(-(CAST(i AS DOUBLE) * 0e0)) AS STRING),
  CAST(LOG(i) AS STRING),
  CAST(LOG10(i * 10) AS STRING),
  CAST(LOG2(i * 2) AS STRING),
  CAST(LOG(2, i) AS STRING),
  CAST(LOG(i, 8) AS STRING),
  CAST(LOG(CAST(i AS DECIMAL(5, 2)) / 4 + 1, CAST(i AS DECIMAL(5, 2)) + 4) AS STRING)
FROM source;
