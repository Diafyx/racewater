-- ASCII gives the code of the first character, and 0 for the empty
-- string. CHR takes the code modulo 256 as a Latin-1 character (256 gives
-- U+0000, counted here by CHAR_LENGTH). STARTSWITH and ENDSWITH, with an
-- empty prefix and a CHAR's padding. ELT picks a value from 1, NULL past
-- the end, with CHAR(n) for values that are all CHAR(n) and VARCHAR of the
-- longest otherwise.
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
  ascii_s INT,
  ascii_unicode INT,
  ascii_empty INT,
  chr_letter STRING,
  chr_modulo STRING,
  chr_latin1 STRING,
  chr_zero_length INT,
  starts_s BOOLEAN,
  starts_empty BOOLEAN,
  starts_other BOOLEAN,
  ends_unicode BOOLEAN,
  ends_char BOOLEAN,
  elt_char CHAR(2),
  elt_string STRING,
  elt_varchar VARCHAR(4),
  elt_null STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  ASCII(s),
  ASCII(CONCAT('a😀', s)),
  ASCII(SUBSTRING(s FROM 5)),
  CHR(i + 96),
  CHR(i + 352),
  CHR(i + 232),
  CHAR_LENGTH(CHR(i * 256)),
  STARTSWITH(CONCAT('ab', s), 'ab'),
  STARTSWITH(s, SUBSTRING(s FROM 5)),
  STARTSWITH(s, '2'),
  ENDSWITH(CONCAT('😀', s), s),
  ENDSWITH(CAST(s AS CHAR(3)), ' '),
  ELT(i, 'ab', 'cd'),
  ELT(i, s, CONCAT('x', s), 'y'),
  ELT(1, CAST(s AS CHAR(3)), 'abcd'),
  ELT(CAST(NULL AS INT), s)
FROM source;
