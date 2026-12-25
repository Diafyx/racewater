-- IS_ALPHA and IS_DIGIT of letters and digits outside ASCII, which Java
-- reads with its Unicode tables. string_is_quirks recorded TRUE for both;
-- racewater rejects them until it has Java's tables.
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
  alpha_latin1 BOOLEAN,
  digit_arabic BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  IS_ALPHA(CONCAT('é', TRANSLATE(s, '123', 'abc'))),
  IS_DIGIT(CONCAT('٣', s))
FROM source;
