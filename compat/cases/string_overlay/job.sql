-- OVERLAY counts UTF-16 units from 1, as a Java string does, so an emoji
-- takes two positions. Without FOR, the length is the replacement's; a length
-- past the end replaces the rest. The result is a VARCHAR of the two lengths
-- together.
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
  overlay_for STRING,
  overlay_no_for STRING,
  overlay_last STRING,
  overlay_long STRING,
  overlay_char VARCHAR(7),
  overlay_column STRING,
  overlay_unicode STRING,
  overlay_after_unicode STRING,
  overlay_null STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  OVERLAY(CONCAT('abcdef', s) PLACING 'XY' FROM 2 FOR 3),
  OVERLAY(CONCAT('abcdef', s) PLACING 'XY' FROM 3),
  OVERLAY(CONCAT('abc', s) PLACING 'XYZ' FROM 4 FOR 1),
  OVERLAY(CONCAT('abc', s) PLACING 'X' FROM 2 FOR 10),
  OVERLAY(CAST(s AS CHAR(5)) PLACING 'ab' FROM 2),
  OVERLAY(CONCAT('abcdef', s) PLACING s FROM i FOR 1),
  OVERLAY(CONCAT(CAST('a😀b' AS VARCHAR(10)), s) PLACING 'X' FROM 2 FOR 2),
  OVERLAY(CONCAT(CAST('a😀b' AS VARCHAR(10)), s) PLACING 'X' FROM 4),
  OVERLAY(s PLACING CAST(NULL AS STRING) FROM 1)
FROM source;
