-- LPAD with a negative length and RPAD with an empty pad, where Flink's
-- Java gives NULL. racewater rejects them until this recording shows what
-- the job prints.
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
  lpad_negative STRING,
  rpad_empty_pad STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  LPAD(s, i - 2, 'x'),
  RPAD(s, 2, SUBSTRING(s FROM 5))
FROM source;
