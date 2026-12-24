-- POSITION, LOCATE and INSTR count code points from 1 and give 0 when the
-- string is not found. An empty string is found at 1, the padding of a CHAR
-- counts, and LOCATE searches from its third argument.
CREATE TABLE source (
  s STRING,
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '3',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  s STRING,
  position_found INT,
  position_missing INT,
  position_padding INT,
  position_unicode INT,
  position_empty INT,
  locate_s INT,
  locate_from INT,
  locate_from_column INT,
  locate_past_end INT,
  locate_unicode INT,
  instr_s INT,
  instr_unicode INT,
  position_null INT
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  POSITION(s IN CONCAT('ab', s, 'c', s)),
  POSITION('z' IN s),
  POSITION(' ' IN CAST(s AS CHAR(3))),
  POSITION(s IN CONCAT(CAST('😀😀' AS VARCHAR(10)), s)),
  POSITION(SUBSTRING(s FROM 5) IN s),
  LOCATE('b', CONCAT('abab', s)),
  LOCATE('b', CONCAT('abab', s), 3),
  LOCATE('b', CONCAT('abab', s), i),
  LOCATE(s, s, 5),
  LOCATE('b', CONCAT(CAST('😀b😀b' AS VARCHAR(10)), s), 3),
  INSTR(CONCAT('abc', s), 'c'),
  INSTR(CONCAT(CAST('😀' AS VARCHAR(10)), s), s),
  POSITION(CAST(NULL AS STRING) IN s)
FROM source;
