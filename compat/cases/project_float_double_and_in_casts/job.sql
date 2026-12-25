-- CASE and IF of a FLOAT and a DOUBLE: Calcite keeps the type that comes
-- first, so FLOAT then DOUBLE is FLOAT (the DOUBLE branch is rounded to a
-- FLOAT) and DOUBLE then FLOAT is DOUBLE (0.1 as FLOAT then prints as
-- 0.10000000149011612). And IN casts each value of the list to the type of
-- the value looked for while the job runs: an INT to TINYINT keeps the
-- lowest 8 bits, a DECIMAL to INT drops the fraction. Each result is cast to
-- STRING. The last three columns look for a DOUBLE literal among FLOAT
-- values 1 + i * 2^-23: the first two literals round to a different FLOAT
-- through DOUBLE (to the halfway point, then to even) than straight from
-- their decimal digits, and the third is exactly halfway between two FLOATs.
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
  case_float_double STRING,
  case_double_float STRING,
  if_float_double STRING,
  if_double_float STRING,
  tinyint_in_int BOOLEAN,
  int_in_decimal BOOLEAN,
  float_in_above_tie BOOLEAN,
  float_in_below_tie BOOLEAN,
  float_in_exact_tie BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(CASE WHEN i > 0 THEN CAST(0.1 AS FLOAT) ELSE CAST(i AS DOUBLE) / 10 END AS STRING),
  CAST(CASE WHEN i > 0 THEN CAST(i AS DOUBLE) / 10 ELSE CAST(0.1 AS FLOAT) END AS STRING),
  CAST(IF(i > 0, CAST(0.1 AS FLOAT), CAST(i AS DOUBLE) / 10) AS STRING),
  CAST(IF(i > 0, CAST(i AS DOUBLE) / 10, CAST(0.1 AS FLOAT)) AS STRING),
  CAST(i AS TINYINT) IN (i + 256),
  i IN (CAST(i AS DECIMAL(3, 1)) + 0.5),
  CAST(i AS FLOAT) / 8388608 + 1 IN (1.0000000596046448e0),
  CAST(i AS FLOAT) / 8388608 + 1 IN (1.0000001788139343e0),
  CAST(i AS FLOAT) / 8388608 + 1 IN (1.000000059604644775390625e0)
FROM source;
