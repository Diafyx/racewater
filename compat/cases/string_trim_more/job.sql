-- TRIM, LTRIM, RTRIM and BTRIM with characters that start with a space.
-- A literal is a Java string, so it is a set of characters unless it is one
-- space; a CONCAT result is UTF-8 bytes, whose first byte being a space
-- makes Flink trim only spaces. Also a plain column and || as the
-- characters, where it is not known which of the two Flink holds.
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
  ltrim_literal STRING,
  rtrim_literal STRING,
  trim_leading_literal STRING,
  trim_trailing_literal STRING,
  trim_both_literal STRING,
  rtrim_concat STRING,
  trim_leading_concat STRING,
  trim_trailing_concat STRING,
  btrim_literal STRING,
  trim_column STRING,
  trim_concat_operator STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  LTRIM(CONCAT(' x', s, ' x'), ' x'),
  RTRIM(CONCAT('x ', s, 'x x'), ' x'),
  TRIM(LEADING ' x' FROM CONCAT('x ', s, ' x')),
  TRIM(TRAILING ' x' FROM CONCAT('x ', s, ' x')),
  TRIM(BOTH ' x' FROM CONCAT('x ', s, ' x')),
  RTRIM(CONCAT(s, ' ', s), CONCAT(' ', s)),
  TRIM(LEADING CONCAT(' ', s) FROM CONCAT(s, ' ', s)),
  TRIM(TRAILING CONCAT(' ', s) FROM CONCAT(s, ' ', s)),
  BTRIM(CONCAT('x ', s, ' x'), ' x'),
  TRIM(BOTH s FROM CONCAT(s, s, 'a', s)),
  TRIM(BOTH ' ' || s FROM CONCAT(s, ' a ', s))
FROM source;
