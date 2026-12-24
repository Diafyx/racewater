-- SIMILAR TO matches the whole string. Flink turns the pattern into a Java
-- pattern: `_` and `%` as in LIKE, POSIX classes inside brackets, and
-- most other characters as they are, so `.` is any character but a line
-- terminator, while `$` and the backslash are plain. The padding of a
-- CHAR counts. Strings with a line break are only matched, never printed.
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
  posix_digit BOOLEAN,
  alternation BOOLEAN,
  range_repeated BOOLEAN,
  braces BOOLEAN,
  dot_any_char BOOLEAN,
  dot_no_line_break BOOLEAN,
  percent_line_break BOOLEAN,
  char_padding BOOLEAN,
  dollar_plain BOOLEAN,
  backslash_plain BOOLEAN,
  not_similar BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  CONCAT('ab', s) SIMILAR TO 'ab[[:DIGIT:]]',
  CONCAT('ab', s) SIMILAR TO '(ab|cd)_',
  CONCAT('a', s, s) SIMILAR TO 'a[1-2]+',
  CONCAT('xx', s) SIMILAR TO 'x{1,2}[[:digit:]]?',
  CONCAT('a.', s) SIMILAR TO 'a._',
  CONCAT('a
', s) SIMILAR TO 'a._',
  CONCAT('a
', s) SIMILAR TO 'a%',
  CAST(s AS CHAR(3)) SIMILAR TO '[[:ALNUM:]] *',
  CONCAT(s, '$') SIMILAR TO '_$',
  CONCAT(s, '\') SIMILAR TO '_\',
  CONCAT('x', s) NOT SIMILAR TO 'x[13]'
FROM source;
