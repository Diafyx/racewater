-- SHA2 with each length it takes (224, 256, 384 and 512), of STRING values,
-- of NULL (row 2) and of CHAR(5) values with their padding; a NULL length
-- gives NULL. Other literal lengths make Flink fail the job when it starts,
-- so no case can record them.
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
  sha2_224 VARCHAR(128),
  sha2_256 VARCHAR(128),
  sha2_384 VARCHAR(128),
  sha2_512 VARCHAR(128),
  sha2_padded VARCHAR(128),
  sha2_null_length VARCHAR(128),
  sha2_constant VARCHAR(128)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  v,
  SHA2(v, 224),
  SHA2(v, 256),
  SHA2(v, 384),
  SHA2(v, 512),
  SHA2(CAST(v AS CHAR(5)), 256),
  SHA2(v, CAST(NULL AS INT)),
  SHA2('abc', 512)
FROM (SELECT CAST(NULLIF(i, 2) AS STRING) AS v FROM source);
