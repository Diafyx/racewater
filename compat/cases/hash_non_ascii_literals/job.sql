-- Hashes, HEX and TO_BASE64 of string literals written with characters
-- outside ASCII: U+00E9, U+4E2D and U+1F600 (outside the BMP). Each works
-- on the UTF-8 bytes of the text.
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
  hex_text STRING,
  to_base64_text STRING,
  md5_emoji CHAR(32),
  sha1_text CHAR(40),
  sha2_text VARCHAR(128)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  HEX('é中😀'),
  TO_BASE64('é中😀'),
  MD5('😀'),
  SHA1('é中😀'),
  SHA2('é中😀', 384)
FROM source;
