-- SPLIT_INDEX with an empty separator, which commons-lang splits at
-- whitespace, and REPLACE of the empty string, which Java puts the
-- replacement around. racewater rejects them until this recording shows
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
  split_empty_separator STRING,
  replace_empty STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  SPLIT_INDEX(CONCAT('a b ', s), SUBSTRING(s FROM 5), 1),
  REPLACE(CONCAT('ab', s), SUBSTRING(s FROM 5), '-')
FROM source;
