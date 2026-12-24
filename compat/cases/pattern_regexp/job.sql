-- REGEXP looks for a Java pattern anywhere in the string. `.` is any
-- character but a line terminator unless (?s) is set, \d, \s and \w are
-- ASCII, \b is a word boundary, and Java's escapes \Q...\E, \x, \u and
-- \0 octal work as Java documents them. Strings with a line break are only
-- matched, never printed.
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
  found BOOLEAN,
  dot_no_line_break BOOLEAN,
  dotall BOOLEAN,
  start_anchor BOOLEAN,
  quote_and_end_anchor BOOLEAN,
  ranges BOOLEAN,
  ascii_space BOOLEAN,
  ascii_word BOOLEAN,
  word_boundary BOOLEAN,
  code_points BOOLEAN,
  negated_class BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  REGEXP(CONCAT('ab', s), 'b[12]'),
  REGEXP(CONCAT('a
b', s), 'a.b'),
  REGEXP(CONCAT('a
b', s), '(?s)a.b'),
  REGEXP(CONCAT('x', s, 'y'), '^x\d'),
  REGEXP(CONCAT('a.', s), '\Qa.\E\d$'),
  REGEXP(CONCAT('Ab', s), '[A-Z][a-z]\d'),
  REGEXP(CONCAT('a b', s), 'a\sb'),
  REGEXP(CONCAT('caf', s, 'é'), 'f\d\w'),
  REGEXP(CONCAT('a b', s), '\bb'),
  REGEXP(s, '\x31|\u0033|\060'),
  REGEXP(s, '[^\d]')
FROM source;
