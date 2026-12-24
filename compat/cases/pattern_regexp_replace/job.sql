-- REGEXP_REPLACE replaces every match, and takes the replacement as plain
-- text: $1 and the backslash are not special. After an empty match the
-- search moves on one character, the padding of a CHAR counts, and a NULL
-- replacement gives NULL.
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
  every_match STRING,
  group_reference_plain STRING,
  backslash_plain STRING,
  empty_matches STRING,
  char_padding STRING,
  null_replacement STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  REGEXP_REPLACE(CONCAT('a', s, 'b', s), '\d', 'x'),
  REGEXP_REPLACE(CONCAT('a', s), '(\d)', '<$1>'),
  REGEXP_REPLACE(CONCAT('a', s), '\d', '\'),
  REGEXP_REPLACE(CONCAT('ab', s), 'b*', '-'),
  REGEXP_REPLACE(CAST(s AS CHAR(3)), ' ', '_'),
  REGEXP_REPLACE(CONCAT('a', s), '\d', CAST(NULL AS STRING))
FROM source;
