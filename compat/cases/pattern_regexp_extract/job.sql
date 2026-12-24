-- REGEXP_EXTRACT gives a group of the first match, the whole match by
-- default. It gives NULL when nothing matches, when the group did not take
-- part, and for a group number below 0 or past the last group. A BIGINT
-- group number is cut to an INT first: 4294967298 is group 2. Named groups
-- are numbered with the others.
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
  second_group STRING,
  whole_match STRING,
  group_not_taking_part STRING,
  group_past_last STRING,
  negative_group STRING,
  bigint_group STRING,
  no_match STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  REGEXP_EXTRACT(CONCAT('ab', s, 'cd'), '([a-z]+)(\d)', 2),
  REGEXP_EXTRACT(CONCAT('ab', s), 'b\d'),
  REGEXP_EXTRACT(CONCAT('ab', s), '(x)?b', 1),
  REGEXP_EXTRACT(CONCAT('ab', s), '(b)', 2),
  REGEXP_EXTRACT(CONCAT('ab', s), '(b)', -1),
  REGEXP_EXTRACT(CONCAT('ab', s), '(?<x>a)(b)', CAST(4294967298 AS BIGINT)),
  REGEXP_EXTRACT(CONCAT('ab', s), 'z')
FROM source;
