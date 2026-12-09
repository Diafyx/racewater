-- AND, OR and NOT with three-valued logic. v is NULL for ids 3 and 6: for
-- id 6, the OR is true although its left side is unknown.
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
WHERE (v = 1 OR id > 5) AND NOT (v = 2 AND id < 3);
