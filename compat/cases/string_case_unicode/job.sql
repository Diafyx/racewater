-- UPPER and LOWER outside ASCII, which Flink gives to Java's
-- String.toUpperCase and toLowerCase: ß becomes SS (longer than the CHAR(4) it
-- came from), accented letters change, an emoji stays, and the lower case of
-- İ is i with a combining dot above.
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
  upper_sharp_s STRING,
  upper_accents STRING,
  lower_accents STRING,
  lower_dotted_i STRING,
  upper_char CHAR(4)
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  UPPER(CONCAT(CAST('straße' AS VARCHAR(10)), s)),
  UPPER(CONCAT(CAST('éa😀ñ' AS VARCHAR(10)), s)),
  LOWER(CONCAT(CAST('ÉÀÑ' AS VARCHAR(10)), s)),
  LOWER(CONCAT(CAST('İX' AS VARCHAR(10)), s)),
  UPPER(CAST(CONCAT('ß', s) AS CHAR(4)))
FROM source;
