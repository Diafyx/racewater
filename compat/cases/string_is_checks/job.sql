-- IS_ALPHA, IS_DIGIT and IS_DECIMAL of ASCII text, the empty string (FALSE),
-- NULL text (FALSE), an emoji (FALSE), a CHAR's padding and numbers: a
-- number is never alpha, an integer is a digit and any number a decimal.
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
  alpha_mixed BOOLEAN,
  alpha_letters BOOLEAN,
  alpha_empty BOOLEAN,
  alpha_null BOOLEAN,
  alpha_unicode BOOLEAN,
  alpha_int BOOLEAN,
  digit_s BOOLEAN,
  digit_char BOOLEAN,
  digit_int BOOLEAN,
  digit_decimal BOOLEAN,
  digit_double BOOLEAN,
  decimal_s BOOLEAN,
  decimal_exponent BOOLEAN,
  decimal_points BOOLEAN,
  decimal_letter BOOLEAN,
  decimal_empty BOOLEAN,
  decimal_int BOOLEAN,
  decimal_double BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  IS_ALPHA(CONCAT('ab', s)),
  IS_ALPHA(TRANSLATE(s, '123', 'abc')),
  IS_ALPHA(SUBSTRING(s FROM 5)),
  IS_ALPHA(CAST(NULL AS STRING)),
  IS_ALPHA(CONCAT('a😀', s)),
  IS_ALPHA(i),
  IS_DIGIT(CONCAT(s, '0')),
  IS_DIGIT(CAST(s AS CHAR(3))),
  IS_DIGIT(i),
  IS_DIGIT(i + 0.5),
  IS_DIGIT(CAST(i AS DOUBLE)),
  IS_DECIMAL(s),
  IS_DECIMAL(CONCAT('-', s, '.5e3')),
  IS_DECIMAL(CONCAT(s, '.2.3')),
  IS_DECIMAL(CONCAT('x', s)),
  IS_DECIMAL(SUBSTRING(s FROM 5)),
  IS_DECIMAL(i),
  IS_DECIMAL(CAST(i AS DOUBLE))
FROM source;
