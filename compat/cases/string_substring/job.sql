-- SUBSTRING, SUBSTR, LEFT and RIGHT count code points from 1: an emoji is
-- one. A start past the end and a length of 0 give the empty string, a length
-- past the end stops at the end, the padding of a CHAR counts, and the result
-- is a VARCHAR of the string's length. LEFT of a negative length is empty, and
-- RIGHT longer than the string is the whole string.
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
  from_for STRING,
  from_only STRING,
  from_column STRING,
  comma_char VARCHAR(4),
  substr_unicode STRING,
  past_end STRING,
  long_length STRING,
  zero_length STRING,
  left_s STRING,
  left_negative STRING,
  left_char VARCHAR(4),
  right_s STRING,
  right_long STRING,
  right_unicode STRING,
  substring_null STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  SUBSTRING(CONCAT('abcdef', s) FROM 2 FOR 3),
  SUBSTRING(CONCAT('abcdef', s) FROM 5),
  SUBSTRING(CONCAT('abc', s), i),
  SUBSTRING(CAST(s AS CHAR(4)), 1, 2),
  SUBSTR(CONCAT(CAST('a😀b' AS VARCHAR(10)), s), 2, 2),
  SUBSTR(s, 3),
  SUBSTRING(s FROM 1 FOR 10),
  SUBSTRING(s FROM 1 FOR 0),
  LEFT(CONCAT('abc', s), 2),
  LEFT(s, -1),
  LEFT(CAST(s AS CHAR(4)), 3),
  RIGHT(CONCAT('abc', s), 2),
  RIGHT(s, 5),
  RIGHT(CONCAT(CAST('a😀' AS VARCHAR(10)), s), 2),
  SUBSTRING(CAST(NULL AS STRING) FROM 1)
FROM source;
