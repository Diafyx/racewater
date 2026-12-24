-- OVERLAY that cuts an emoji so that only its second half is left, as a
-- Java string can hold it. Flink then stores what its UTF-8 encoding gives
-- for half a character.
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
  second_half STRING,
  second_half_empty STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  OVERLAY(CONCAT(CAST('a😀b' AS VARCHAR(10)), s) PLACING 'X' FROM 2 FOR 1),
  OVERLAY(CONCAT(CAST('a😀b' AS VARCHAR(10)), s) PLACING '' FROM 2 FOR 1)
FROM source;
