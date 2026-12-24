-- REGEXP_COUNT counts the matches, also empty ones, REGEXP_INSTR gives
-- where the first match starts, from 1 and in characters (0 when there is
-- none), and REGEXP_SUBSTR gives the text of the first match (NULL when
-- there is none).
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
  count_digits INT,
  count_empty_matches INT,
  instr_digit INT,
  instr_after_non_ascii INT,
  instr_no_match INT,
  substr_digits STRING,
  substr_no_match STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  REGEXP_COUNT(CONCAT(s, 'a', s, 'b', s), '\d'),
  REGEXP_COUNT(CONCAT('ab', s), 'x*'),
  REGEXP_INSTR(CONCAT('ab', s), '\d'),
  REGEXP_INSTR(CONCAT('éé', s), '\d'),
  REGEXP_INSTR(CONCAT('ab', s), 'z'),
  REGEXP_SUBSTR(CONCAT('ab', s, s), '\d+'),
  REGEXP_SUBSTR(CONCAT('ab', s), 'z')
FROM source;
