-- Comparisons of CHAR with VARCHAR, and of CHAR values of two lengths,
-- where trailing spaces may or may not count. A string literal is a CHAR
-- of its length.
CREATE TABLE source (
  s STRING
) WITH (
  'connector' = 'datagen',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '3'
);

CREATE TABLE sink (
  s STRING,
  varchar_eq_literal BOOLEAN,
  char_eq_varchar BOOLEAN,
  char_eq_literal BOOLEAN,
  char_eq_padded_literal BOOLEAN,
  char3_eq_char5 BOOLEAN,
  char_lt_varchar BOOLEAN,
  varchar_lt_literal BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  s = '1',
  CAST(s AS CHAR(3)) = s,
  CAST(s AS CHAR(3)) = '1',
  CAST(s AS CHAR(3)) = '1  ',
  CAST(s AS CHAR(3)) = CAST(s AS CHAR(5)),
  CAST(s AS CHAR(3)) < CAST(s AS VARCHAR(5)),
  s < '2'
FROM source;
