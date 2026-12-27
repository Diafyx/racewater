-- String concatenation. || adds the lengths of its operands: CHAR(3) || CHAR(3)
-- is CHAR(6), with the padding of the left side in the middle, and VARCHAR(5)
-- || CHAR(3) is VARCHAR(8). CONCAT is NULL if any argument is NULL; CONCAT_WS
-- is NULL if the separator is, leaves out the other NULL arguments, and gives
-- the empty string when all of them are NULL.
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
  char_concat CHAR(6),
  varchar_concat VARCHAR(8),
  string_concat STRING,
  null_concat STRING,
  concat_function STRING,
  concat_null STRING,
  concat_ws_skips_null STRING,
  concat_ws_null_separator STRING,
  concat_ws_all_null STRING,
  concat_unicode STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  CAST(s AS CHAR(3)) || 'ab ',
  CAST(s AS VARCHAR(5)) || 'abc',
  s || '-' || s,
  s || CAST(NULL AS STRING),
  CONCAT('x', s, CAST(s AS CHAR(2))),
  CONCAT(s, CAST(NULL AS STRING)),
  CONCAT_WS('-', s, CAST(NULL AS STRING), 'z'),
  CONCAT_WS(CAST(NULL AS STRING), s),
  CONCAT_WS(',', CAST(NULL AS STRING)),
  CONCAT(CAST('a😀' AS VARCHAR(10)), s)
FROM source;
