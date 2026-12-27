-- OVERLAY forms where Flink's result differs from standard SQL: FOR 0 and a
-- negative length drop the rest of the string, as does an empty replacement
-- without FOR; a start of 0 or past the end gives the string unchanged; and a
-- start inside an emoji cuts it in two.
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
  for_zero STRING,
  for_negative STRING,
  empty_replacement STRING,
  from_zero STRING,
  from_past_end STRING,
  half_emoji STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  OVERLAY(CONCAT('abcdef', s) PLACING 'X' FROM 2 FOR 0),
  OVERLAY(CONCAT('abcdef', s) PLACING 'X' FROM 2 FOR -1),
  OVERLAY(CONCAT('abc', s) PLACING SUBSTRING(s FROM 5) FROM 2),
  OVERLAY(CONCAT('abc', s) PLACING 'X' FROM 0),
  OVERLAY(CONCAT('abc', s) PLACING 'X' FROM 6),
  OVERLAY(CONCAT(CAST('a😀b' AS VARCHAR(10)), s) PLACING 'X' FROM 3)
FROM source;
