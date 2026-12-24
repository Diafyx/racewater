-- IS_DECIMAL of text that only Java's Double.parseDouble reads (spaces
-- around it, NaN, a d suffix, a hexadecimal float) and of a DECIMAL,
-- IS_DIGIT of a NULL number, and IS_ALPHA and IS_DIGIT of letters and
-- digits outside ASCII. racewater rejects them until this recording shows
-- what the job prints.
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
  decimal_spaces BOOLEAN,
  decimal_nan BOOLEAN,
  decimal_suffix BOOLEAN,
  decimal_hex BOOLEAN,
  decimal_of_decimal BOOLEAN,
  digit_null BOOLEAN,
  alpha_latin1 BOOLEAN,
  digit_arabic BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  IS_DECIMAL(CONCAT(' ', s, ' ')),
  IS_DECIMAL(CONCAT('NaN', SUBSTRING(s FROM 5))),
  IS_DECIMAL(CONCAT(s, 'd')),
  IS_DECIMAL(CONCAT('0x1p', s)),
  IS_DECIMAL(CAST(i AS DECIMAL(5, 2))),
  IS_DIGIT(NULLIF(i, 2)),
  IS_ALPHA(CONCAT('é', TRANSLATE(s, '123', 'abc'))),
  IS_DIGIT(CONCAT('٣', s))
FROM source;
