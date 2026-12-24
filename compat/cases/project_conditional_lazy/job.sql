-- CASE and IF compute only the branch a row takes: a division by zero, or a
-- cast that fails, in a branch that a row does not take does not fail the
-- job. Each result is cast to STRING.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '2'
);

CREATE TABLE sink (
  i INT,
  case_division STRING,
  simple_case_modulo STRING,
  if_division STRING,
  later_condition STRING,
  case_failing_cast STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(CASE WHEN i = 0 THEN 0 ELSE 10 / i END AS STRING),
  CAST(CASE i WHEN 0 THEN -1 ELSE 7 % i END AS STRING),
  CAST(IF(i <> 0, 10 / i, -1) AS STRING),
  CAST(CASE WHEN i = 0 THEN 0 WHEN 10 / i > 2 THEN 1 ELSE 2 END AS STRING),
  CAST(CASE WHEN i BETWEEN -1 AND 1 THEN CAST(CAST(i * 100 AS STRING) AS TINYINT) ELSE CAST(0 AS TINYINT) END AS STRING)
FROM source;
