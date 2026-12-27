-- CASE and IF: the type of the result (Calcite's least restrictive type)
-- and its values, with NULLs, numbers of mixed types and strings of
-- different lengths. Strings of different lengths give VARCHAR, so a shorter
-- literal is not padded, but a CHAR value keeps its padding. Each result is
-- cast to STRING, so the sink keeps the value of the type Flink computed.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  i INT,
  searched STRING,
  simple STRING,
  same_length STRING,
  padded_char STRING,
  no_else STRING,
  null_condition STRING,
  null_then STRING,
  int_or_decimal STRING,
  bigint_or_tinyint STRING,
  double_or_int STRING,
  decimal_or_double STRING,
  decimals STRING,
  if_int_decimal STRING,
  if_strings STRING,
  if_null_condition STRING,
  if_booleans BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(CASE WHEN i < 0 THEN 'negative' WHEN i = 0 THEN 'zero' ELSE 'positive' END AS STRING),
  CAST(CASE i WHEN 1 THEN 'one' WHEN 2 THEN 'two' WHEN 3 THEN 'three' ELSE 'x' END AS STRING),
  CAST(CASE WHEN i > 0 THEN 'ab' ELSE 'cd' END AS STRING),
  CAST(CASE WHEN i > 0 THEN CAST(i AS CHAR(3)) ELSE 'none' END AS STRING),
  CAST(CASE WHEN i > 0 THEN i * 10 END AS STRING),
  CAST(CASE WHEN NULLIF(i, 0) > 0 THEN 'p' ELSE 'not p' END AS STRING),
  CAST(CASE WHEN i = 1 THEN NULL ELSE i END AS STRING),
  CAST(CASE WHEN i > 0 THEN i ELSE 2.5 END AS STRING),
  CAST(CASE WHEN i > 0 THEN CAST(i AS BIGINT) * 1000000000000 ELSE CAST(i AS TINYINT) END AS STRING),
  CAST(CASE WHEN i > 0 THEN CAST(i AS DOUBLE) / 4 ELSE i END AS STRING),
  CAST(CASE WHEN i > 0 THEN CAST(i AS DECIMAL(4, 1)) ELSE CAST(i AS DOUBLE) / 4 END AS STRING),
  CAST(CASE WHEN i > 0 THEN CAST(i AS DECIMAL(4, 1)) ELSE CAST(i AS DECIMAL(6, 3)) END AS STRING),
  CAST(IF(i > 0, i, CAST(i AS DECIMAL(5, 2))) AS STRING),
  CAST(IF(i > 0, 'yes', 'no') AS STRING),
  CAST(IF(NULLIF(i, 0) > 0, 'a', 'b') AS STRING),
  IF(i > 0, i > 1, i < -1)
FROM source;
