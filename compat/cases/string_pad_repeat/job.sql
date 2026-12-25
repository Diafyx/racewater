-- LPAD and RPAD count code points, cut a longer string, and repeat the pad
-- (an emoji is one code point); a length of 0 gives the empty string, and
-- a CHAR keeps its padding. REPEAT gives the empty string for a count of 0
-- or less. REPLACE replaces each match from the left, REVERSE reverses the
-- code points.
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
  lpad_s STRING,
  rpad_unicode STRING,
  lpad_cut STRING,
  rpad_zero STRING,
  lpad_char STRING,
  repeat_i STRING,
  repeat_unicode STRING,
  repeat_negative STRING,
  replace_s STRING,
  replace_unicode STRING,
  reverse_unicode STRING,
  reverse_char STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  LPAD(s, 4, 'ab'),
  RPAD(CONCAT('😀', s), 4, 'é'),
  LPAD(CONCAT('hello', s), 3, 'x'),
  RPAD(s, 0, 'x'),
  LPAD(CAST(s AS CHAR(3)), 5, '.'),
  REPEAT(s, i),
  REPEAT(CONCAT('😀', s), 2),
  REPEAT(s, i - 2),
  REPLACE(CONCAT('aaa', s, 'a'), 'aa', 'xy'),
  REPLACE(CONCAT('😀', s, '😀'), '😀', 'e'),
  REVERSE(CONCAT('ab😀', s)),
  REVERSE(CAST(s AS CHAR(3)))
FROM source;
