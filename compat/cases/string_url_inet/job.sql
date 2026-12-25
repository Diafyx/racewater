-- URL_ENCODE and URL_DECODE with UTF-8, a space as +, and an emoji.
-- INET_ATON reads one to four parts (a.b is a.0.0.b) and gives NULL for a
-- part above 255 or text that is not an address; INET_NTOA gives NULL for a
-- negative number.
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
  encode_s STRING,
  encode_unicode STRING,
  decode_s STRING,
  decode_unicode STRING,
  decode_encode STRING,
  aton_four BIGINT,
  aton_two BIGINT,
  aton_above BIGINT,
  aton_text BIGINT,
  ntoa_i STRING,
  ntoa_loopback STRING,
  ntoa_negative STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  URL_ENCODE(CONCAT('a b&~', s)),
  URL_ENCODE(CONCAT('é😀', s)),
  URL_DECODE(CONCAT('a+b%2F', s)),
  URL_DECODE(CONCAT('%C3%A9', s)),
  URL_DECODE(URL_ENCODE(CONCAT('😀 ', s))),
  INET_ATON(CONCAT('127.0.0.', s)),
  INET_ATON(CONCAT('10.', s)),
  INET_ATON(CONCAT('1.2.3.25', s, '6')),
  INET_ATON(CONCAT('a', s)),
  INET_NTOA(i),
  INET_NTOA(CAST(i AS BIGINT) + 2130706432),
  INET_NTOA(i - 2)
FROM source;
