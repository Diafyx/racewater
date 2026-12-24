-- LOCATE from position 0 or below, where Flink searches from the start, and
-- of an empty string from a position past 1, where Flink gives 1.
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
  from_zero INT,
  from_negative INT,
  empty_from_past INT
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  LOCATE('b', CONCAT('abab', s), 0),
  LOCATE('b', CONCAT('abab', s), -3),
  LOCATE(SUBSTRING(s FROM 5), s, 3)
FROM source;
