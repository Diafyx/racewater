-- CASE, IN, BETWEEN SYMMETRIC, COALESCE and IS DISTINCT FROM in WHERE: only
-- the rows where the condition is TRUE are kept.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '0',
  'fields.i.end' = '9'
);

CREATE TABLE sink (
  i INT,
  label STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CASE WHEN i % 3 = 0 THEN 'fizz' ELSE CAST(i AS STRING) END
FROM source
WHERE CASE WHEN i % 2 = 0 THEN i IN (0, 4, 8) ELSE i BETWEEN SYMMETRIC 7 AND 3 END
  AND COALESCE(NULLIF(i, 5), -1) IS DISTINCT FROM -1;
