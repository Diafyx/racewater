-- PRINTF with %d, %x, %s and %%, flags and widths, an emoji (a width counts
-- UTF-16 units) and a BOOLEAN. No sink column is named after a type: DECIMAL
-- and BOOLEAN are SQL keywords in Flink.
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
  fmt_decimal STRING,
  fmt_widths STRING,
  fmt_zeros STRING,
  fmt_plus STRING,
  fmt_hex STRING,
  fmt_strings STRING,
  fmt_boolean STRING,
  fmt_percent STRING,
  fmt_unicode_width STRING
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
  PRINTF('%s %s', i, i = 1),
  PRINTF('100%% %s', CONCAT('é😀', s)),
  PRINTF('%4s|', CONCAT('😀', s))
FROM source;
