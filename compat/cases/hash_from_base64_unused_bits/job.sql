-- FROM_BASE64 of text whose last character sets bits that the decoded
-- bytes do not use ('QR==' and 'QR', where 'QQ==' is the usual text for
-- 'A'). Java's documentation does not say whether its decoder accepts
-- them.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '1'
);

CREATE TABLE sink (
  i INT,
  padded STRING,
  unpadded STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  FROM_BASE64('QR=='),
  FROM_BASE64('QR')
FROM source;
