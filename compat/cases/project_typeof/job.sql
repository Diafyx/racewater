-- TYPEOF prints Flink's type of its argument, with NOT NULL where the value
-- can never be NULL. racewater does not track that yet, so this case
-- records Flink's text, and the types Flink gives where racewater does not
-- follow yet: FLOAT with DOUBLE in CASE, IF and +, DECIMAL with FLOAT in
-- COALESCE and GREATEST, and IFNULL of a nullable INT and a DECIMAL.
-- TRY_CAST is a reserved word in Flink, so no column is named after it.
CREATE TABLE source (
  i INT,
  n INT NOT NULL
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-1',
  'fields.i.end' = '1',
  'fields.n.kind' = 'sequence',
  'fields.n.start' = '1',
  'fields.n.end' = '3'
);

CREATE TABLE sink (
  i INT,
  nullable_int STRING,
  not_null_int STRING,
  char_literal STRING,
  varchar_cast STRING,
  decimal_literal STRING,
  boolean_literal STRING,
  char_cast STRING,
  string_cast STRING,
  case_chars STRING,
  case_float_double STRING,
  case_double_float STRING,
  if_float_double STRING,
  plus_float_double STRING,
  coalesce_decimal_float STRING,
  greatest_decimal_float STRING,
  ifnull_nullable STRING,
  coalesce_nullable_not_null STRING,
  try_cast_bigint STRING,
  in_list STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  TYPEOF(i),
  TYPEOF(n),
  TYPEOF('ab'),
  TYPEOF(CAST(i AS VARCHAR(5))),
  TYPEOF(2.5),
  TYPEOF(TRUE),
  TYPEOF(CAST(i AS CHAR(3))),
  TYPEOF(CAST(i AS STRING)),
  TYPEOF(CASE WHEN i > 0 THEN 'a' ELSE 'bc' END),
  TYPEOF(CASE WHEN i > 0 THEN CAST(n AS FLOAT) ELSE CAST(n AS DOUBLE) END),
  TYPEOF(CASE WHEN i > 0 THEN CAST(n AS DOUBLE) ELSE CAST(n AS FLOAT) END),
  TYPEOF(IF(i > 0, CAST(n AS FLOAT), CAST(n AS DOUBLE))),
  TYPEOF(CAST(n AS FLOAT) + CAST(n AS DOUBLE)),
  TYPEOF(COALESCE(CAST(i AS DECIMAL(5, 2)), CAST(n AS FLOAT))),
  TYPEOF(GREATEST(CAST(n AS DECIMAL(5, 2)), CAST(n AS FLOAT))),
  TYPEOF(IFNULL(i, 2.5)),
  TYPEOF(COALESCE(i, n)),
  TYPEOF(TRY_CAST(n AS BIGINT)),
  TYPEOF(i IN (1, 2))
FROM source;
