-- SHA2 with a length from a column: Flink asks Java for the algorithm
-- "SHA-" + length on each row, so 1 may give SHA-1. Only the lengths 1,
-- 224, 256, 384 and 512 reach SHA2, because WHERE drops the other rows
-- before the select list is computed.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '512'
);

CREATE TABLE sink (
  i INT,
  sha2_i VARCHAR(128)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  SHA2(CAST(i AS STRING), i)
FROM source
WHERE i = 1 OR i = 224 OR i = 256 OR i = 384 OR i = 512;
