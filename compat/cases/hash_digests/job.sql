-- MD5, SHA1, SHA224, SHA256, SHA384 and SHA512 of STRING values, of NULL
-- (row 2), and of CHAR(5) values, whose padding spaces are hashed too.
-- Hashes are lower case hexadecimal, of the type CHAR of their length.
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
  md5_v CHAR(32),
  sha1_v CHAR(40),
  sha224_v CHAR(56),
  sha256_v CHAR(64),
  sha384_v CHAR(96),
  sha512_v CHAR(128),
  md5_padded CHAR(32),
  sha1_padded CHAR(40)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  v,
  MD5(v),
  SHA1(v),
  SHA224(v),
  SHA256(v),
  SHA384(v),
  SHA512(v),
  MD5(CAST(v AS CHAR(5))),
  SHA1(CAST(v AS CHAR(5)))
FROM (SELECT CAST(NULLIF(i, 2) AS STRING) AS v FROM source);
