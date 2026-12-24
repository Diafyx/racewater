-- TRIM, LTRIM, RTRIM and BTRIM. Without characters they remove spaces, also
-- the padding of a CHAR, and the result is a VARCHAR of the string's length
-- (STRING for BTRIM). With characters, they remove every leading or trailing
-- character found anywhere in them, an emoji too, and can leave the empty
-- string.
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
  trim_char VARCHAR(5),
  trim_both_set STRING,
  trim_leading STRING,
  trim_trailing STRING,
  trim_space STRING,
  trim_to_empty STRING,
  trim_unicode STRING,
  ltrim_default STRING,
  rtrim_char VARCHAR(4),
  ltrim_set STRING,
  rtrim_set STRING,
  btrim_default STRING,
  btrim_set STRING,
  trim_null STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  TRIM(CAST(s AS CHAR(5))),
  TRIM(BOTH 'xy' FROM CONCAT('xyx', s, 'yy')),
  TRIM(LEADING 'x' FROM CONCAT('xx', s, 'x')),
  TRIM(TRAILING 'x' FROM CONCAT('xx', s, 'x')),
  TRIM(BOTH ' ' FROM CONCAT('  ', s, ' ')),
  TRIM(BOTH '0123456789' FROM s),
  TRIM(BOTH '😀' FROM CONCAT(CAST('😀' AS VARCHAR(10)), s, CAST('😀😀' AS VARCHAR(10)))),
  LTRIM(CONCAT('  ', s, ' ')),
  RTRIM(CAST(s AS CHAR(4))),
  LTRIM(CONCAT('aab', s), 'a'),
  RTRIM(CONCAT(s, 'aba'), 'ab'),
  BTRIM(CONCAT(' ', s, ' ')),
  BTRIM(CONCAT('-+', s, '+-'), '+-'),
  TRIM(CAST(NULL AS STRING))
FROM source;
