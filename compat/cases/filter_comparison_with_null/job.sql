-- A comparison with NULL is unknown, and WHERE keeps only the rows where
-- the condition is true. v is NULL for ids 3 and 6.
CREATE TABLE source (
  id INT
) WITH (
  'connector' = 'datagen',
  'fields.id.kind' = 'sequence',
  'fields.id.start' = '1',
  'fields.id.end' = '6'
);

CREATE TABLE sink (
  id INT,
  v INT
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT id, v
FROM (SELECT id, NULLIF(id % 3, 0) AS v FROM source)
WHERE v <> 2;
