-- ASCII of a string that starts with a character outside ASCII (Flink
-- gives its first UTF-8 byte as a negative number), CHR of a negative
-- number (Flink gives the empty string), and ELT with a BIGINT index past
-- the end. racewater rejects them until this recording shows what the job
-- prints; ELT's index here stays past the end, where Flink gives NULL
-- before it casts the index to an Integer.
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
  ascii_latin1 INT,
  chr_negative STRING,
  elt_bigint STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  ASCII(CONCAT('é', s)),
  CHR(i - 4),
  ELT(CAST(i AS BIGINT) + 5, s)
FROM source;
