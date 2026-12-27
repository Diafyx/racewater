-- SUBSTRING from position 0, which Flink takes as position 1, from a
-- negative position, which Flink counts from the end, and with a negative
-- length, which gives NULL in Flink.
CREATE TABLE source (
  s STRING,
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '3',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '0'
);

CREATE TABLE sink (
  s STRING,
  zero_start STRING,
  negative_start STRING,
  before_start STRING,
  negative_length STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  SUBSTRING(CONCAT('abc', s) FROM 0 FOR 2),
  SUBSTRING(CONCAT('abc', s), -2),
  SUBSTR(s, -5, 2),
  SUBSTRING(CONCAT('abc', s) FROM 1 FOR i)
FROM source;
