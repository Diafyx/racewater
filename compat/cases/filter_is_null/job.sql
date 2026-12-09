-- IS NULL and IS NOT NULL are never unknown. v is NULL for ids 3 and 6.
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
  v INT,
  v_is_null BOOLEAN,
  v_is_not_null BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT id, v, v IS NULL, v IS NOT NULL
FROM (SELECT id, NULLIF(id % 3, 0) AS v FROM source)
WHERE v IS NULL OR id = 1;
