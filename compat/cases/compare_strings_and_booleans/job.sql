-- Comparisons of VARCHAR with VARCHAR, CHAR with CHAR of the same length,
-- and BOOLEAN with BOOLEAN (FALSE is below TRUE), and with NULL. Strings
-- compare character by character: '14' is below '5'.
CREATE TABLE source (
  i INT,
  s STRING
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '2',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '5'
);

CREATE TABLE sink (
  i INT,
  s STRING,
  varchar_eq BOOLEAN,
  varchar_lt BOOLEAN,
  char_eq BOOLEAN,
  char_ge BOOLEAN,
  boolean_eq BOOLEAN,
  boolean_lt BOOLEAN,
  boolean_ne_false BOOLEAN,
  boolean_gt BOOLEAN,
  null_eq_varchar BOOLEAN,
  null_eq_boolean BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  s,
  CAST(i + 3 AS STRING) = s,
  CAST(i * 7 AS STRING) < s,
  CAST(s AS CHAR(3)) = CAST(CAST(i + 3 AS STRING) AS CHAR(3)),
  CAST(s AS CHAR(3)) >= CAST(CAST(i * 7 AS STRING) AS CHAR(3)),
  (i > 0) = (i >= 1),
  (i > 0) < (i > -1),
  (i > 0) <> FALSE,
  (i < 0) > (i > 0),
  CAST(NULL AS STRING) = s,
  CAST(NULL AS BOOLEAN) = (i > 0)
FROM source;
