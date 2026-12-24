-- TRANSLATE maps code points, the first mapping of a character wins, and a
-- character with no counterpart is removed; a NULL from leaves the string
-- as it is and a NULL to removes each character of from. SPLIT_INDEX keeps
-- empty tokens, takes a character code as the separator, and gives NULL
-- for an index past the end, a negative index, a code above 255 and the
-- empty string.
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
  translate_s STRING,
  translate_first STRING,
  translate_remove STRING,
  translate_unicode STRING,
  translate_null_from STRING,
  translate_null_to STRING,
  translate_empty STRING,
  split_last STRING,
  split_empty_token STRING,
  split_code STRING,
  split_unicode STRING,
  split_index_i STRING,
  split_negative STRING,
  split_code_300 STRING,
  split_empty STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  TRANSLATE(CONCAT('hello', s), 'lo', 'L0'),
  TRANSLATE(CONCAT('hello', s), 'lol', 'xyz'),
  TRANSLATE(CONCAT('hello', s), 'lo1', 'L'),
  TRANSLATE(CONCAT('a😀', s), '😀a', 'xé'),
  TRANSLATE(s, CAST(NULL AS STRING), 'x'),
  TRANSLATE(CONCAT('ab', s), 'b', CAST(NULL AS STRING)),
  TRANSLATE(SUBSTRING(s FROM 5), 'a', 'b'),
  SPLIT_INDEX(CONCAT('a,b,,', s), ',', 3),
  SPLIT_INDEX(CONCAT('a,b,,', s), ',', 2),
  SPLIT_INDEX(CONCAT('a.b.', s), 46, 2),
  SPLIT_INDEX(CONCAT('a😀', s), '😀', 1),
  SPLIT_INDEX(CONCAT('a-', s), '-', i),
  SPLIT_INDEX(s, ',', -1),
  SPLIT_INDEX(s, 300, 0),
  SPLIT_INDEX(SUBSTRING(s FROM 5), ',', 0)
FROM source;
