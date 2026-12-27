-- LOWER of a Greek capital sigma, which Java's String.toLowerCase turns into
-- a final sigma at the end of a word and into the other sigma elsewhere.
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
  sigma_end STRING,
  sigma_before_space STRING,
  sigma_start STRING,
  sigma_alone STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  LOWER(CONCAT(CAST('ΟΔΟΣ' AS VARCHAR(10)), s)),
  LOWER(CONCAT(CAST('ΟΔΟΣ Α' AS VARCHAR(10)), s)),
  LOWER(CONCAT(CAST('ΣΑ' AS VARCHAR(10)), s)),
  LOWER(CONCAT(CAST('Σ' AS VARCHAR(10)), s))
FROM source;
