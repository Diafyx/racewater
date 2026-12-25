-- URL_DECODE of a % without two hexadecimal digits and of bytes that are
-- not UTF-8, where Flink catches Java's error or gets a replacement
-- character. racewater rejects them until this recording shows what the
-- job prints.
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
  decode_short STRING,
  decode_not_hex STRING,
  decode_not_utf8 STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  URL_DECODE(CONCAT('100%', s)),
  URL_DECODE(CONCAT('%zz', s)),
  URL_DECODE(CONCAT('%FF', s))
FROM source;
