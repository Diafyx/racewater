-- PRINTF with %d, %x, %s and %%, flags and widths, an emoji (a width counts
-- UTF-16 units) and a BOOLEAN. racewater runs it once the Java results in
-- crates/functions/src/string_extras/java17.txt are recorded.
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
  decimal STRING,
  widths STRING,
  zeros STRING,
  plus STRING,
  hex STRING,
  strings STRING,
  boolean STRING,
  percent STRING,
  unicode_width STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  PRINTF('%d items', i),
  PRINTF('%5d|%-5d|', i, i),
  PRINTF('%05d', i - 5),
  PRINTF('%+d', i),
  PRINTF('%x|%#x|%#06x', i + 9, i + 9, i + 253),
  PRINTF('%s|%5s|%-5s|', s, s, s),
  PRINTF('%s %s', i, s = '1'),
  PRINTF('100%% %s', CONCAT('é😀', s)),
  PRINTF('%4s|', CONCAT('😀', s))
FROM source;
