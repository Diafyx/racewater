-- More comparisons of CHAR with VARCHAR and of CHAR values of two lengths:
-- <>, <=, >, >= and the ordering of CHAR(3) with CHAR(5), on values that
-- differ only in trailing spaces. If trailing spaces count, as they do for
-- = in compare_char_varchar, the CHAR(3) value '1  ' is above the VARCHAR
-- '1' and below the CHAR(5) value '1    '.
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
  char_ne_varchar BOOLEAN,
  varchar_ne_literal BOOLEAN,
  char_gt_varchar BOOLEAN,
  varchar_le_char BOOLEAN,
  varchar_ge_char BOOLEAN,
  char3_lt_char5 BOOLEAN,
  char3_ge_literal BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  CAST(s AS CHAR(3)) <> s,
  s <> '1',
  CAST(s AS CHAR(3)) > s,
  s <= CAST(s AS CHAR(3)),
  s >= CAST(s AS CHAR(3)),
  CAST(s AS CHAR(3)) < CAST(s AS CHAR(5)),
  CAST(s AS CHAR(3)) >= '1'
FROM source;
