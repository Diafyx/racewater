-- CHAR_LENGTH counts code points, with the padding of a CHAR and one for an
-- emoji, and 0 for the empty string. UPPER, LOWER and INITCAP of ASCII text:
-- LOWER of a CHAR keeps its padding, and INITCAP starts a word after any
-- character that is not an ASCII letter or digit, and leaves letters outside
-- ASCII as they are.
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
  length_s INT,
  length_char INT,
  length_unicode INT,
  length_empty INT,
  upper_s STRING,
  lower_char CHAR(6),
  initcap_s STRING,
  initcap_accents STRING,
  upper_null STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  CHAR_LENGTH(s),
  CHAR_LENGTH(CAST(s AS CHAR(4))),
  CHARACTER_LENGTH(CONCAT(CAST('a😀' AS VARCHAR(10)), s)),
  CHAR_LENGTH(SUBSTRING(s FROM 5)),
  UPPER(CONCAT('ab', s, 'Cd')),
  LOWER(CAST(CONCAT('X', s) AS CHAR(6))),
  INITCAP(CONCAT('hello wORLD-', s, 'x')),
  INITCAP(CONCAT(CAST('éa ñb' AS VARCHAR(10)), s)),
  UPPER(CAST(NULL AS STRING))
FROM source;
