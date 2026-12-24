-- LIKE matches the whole string. `_` is one character but not a line
-- terminator, `%` is any text, line terminators too, and the padding of a
-- CHAR counts. Without ESCAPE, characters with a meaning in Java patterns
-- and the backslash are plain; with ESCAPE, the escape character makes
-- `_`, `%` and itself plain. Strings with a line break are made in the
-- query and only matched, never printed.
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
  one_char BOOLEAN,
  any_text BOOLEAN,
  one_char_no_line_break BOOLEAN,
  any_text_with_line_break BOOLEAN,
  char_padding BOOLEAN,
  char_padding_any_text BOOLEAN,
  java_specials_plain BOOLEAN,
  dot_plain BOOLEAN,
  backslash_plain BOOLEAN,
  escaped_percent BOOLEAN,
  escaped_underscore BOOLEAN,
  escaped_escape BOOLEAN,
  not_like BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  CONCAT('a', s, 'b') LIKE 'a_b',
  CONCAT('x', s, 'y') LIKE 'x%',
  CONCAT('a
', s) LIKE 'a__',
  CONCAT('a
', s) LIKE 'a%',
  CAST(s AS CHAR(3)) LIKE '1',
  CAST(s AS CHAR(3)) LIKE '1%',
  CONCAT('a.+(', s, ')') LIKE 'a.+(_)',
  CONCAT('ax', s) LIKE 'a._',
  CONCAT('a\', s) LIKE 'a\_',
  CONCAT('a%', s) LIKE 'a!%_' ESCAPE '!',
  CONCAT('ax', s) LIKE 'a!__' ESCAPE '!',
  CONCAT('a!', s) LIKE 'a!!%' ESCAPE '!',
  CONCAT('x', s) NOT LIKE '%2'
FROM source;
