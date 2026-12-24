-- Patterns that Java does not compile: REGEXP gives FALSE and the other
-- regular expression functions give NULL, for an unclosed group, a reversed
-- repetition, an unclosed class, a dangling quantifier, an unknown escape,
-- an unmatched closing parenthesis and a code point past U+10FFFF.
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
  regexp_unclosed_group BOOLEAN,
  regexp_reversed_repetition BOOLEAN,
  replace_unclosed_class STRING,
  extract_dangling_quantifier STRING,
  count_unknown_escape INT,
  instr_unmatched_parenthesis INT,
  substr_code_point_too_large STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  REGEXP(s, '('),
  REGEXP(s, '1{2,1}'),
  REGEXP_REPLACE(s, '[1', 'x'),
  REGEXP_EXTRACT(s, '*'),
  REGEXP_COUNT(s, '\y'),
  REGEXP_INSTR(s, '1)'),
  REGEXP_SUBSTR(s, '\x{110000}')
FROM source;
