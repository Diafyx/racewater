-- TO_BASE64, FROM_BASE64 and HEX of strings, of NULL (row 2) and of CHAR(5)
-- values with their padding. Base64 uses the standard alphabet with '='
-- padding; FROM_BASE64 also reads text without the padding. HEX is upper
-- case. U+1F600 (outside the BMP) and U+00E9 come from Base64 text, so the
-- job file stays ASCII.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  v STRING,
  to_base64_v STRING,
  round_trip STRING,
  hex_v STRING,
  hex_padded STRING,
  to_base64_padded STRING,
  from_base64_padded STRING,
  from_base64_unpadded STRING,
  emoji_hex STRING,
  emoji_md5 CHAR(32),
  emoji_to_base64 STRING,
  accent_hex STRING,
  accent_sha256 CHAR(64)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  v,
  TO_BASE64(v),
  FROM_BASE64(TO_BASE64(v)),
  HEX(v),
  HEX(CAST(v AS CHAR(5))),
  TO_BASE64(CAST(v AS CHAR(5))),
  FROM_BASE64('Zm9vYmE='),
  FROM_BASE64('Zm9vYmE'),
  HEX(FROM_BASE64('8J+YgA==')),
  MD5(FROM_BASE64('8J+YgA==')),
  TO_BASE64(FROM_BASE64('8J+YgA')),
  HEX(FROM_BASE64('w6k=')),
  SHA256(FROM_BASE64('w6k='))
FROM (SELECT CAST(NULLIF(i, 2) AS STRING) AS v FROM source);
