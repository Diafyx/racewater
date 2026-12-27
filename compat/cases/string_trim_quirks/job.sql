-- TRIM with characters that start with a space. Flink takes them for a
-- single space when they are UTF-8 bytes whose first byte is a space, as the
-- result of CONCAT is, and for a set of characters when they are a Java
-- string other than one space, as a literal may be.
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
  chars_column STRING,
  chars_literal STRING,
  ltrim_chars_column STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  TRIM(BOTH CONCAT(' ', s) FROM CONCAT(s, ' x ', s)),
  TRIM(BOTH ' x' FROM CONCAT('x ', s, ' x')),
  LTRIM(CONCAT(' ', s, 'x'), CONCAT(' ', s))
FROM source;
