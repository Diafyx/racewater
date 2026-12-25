-- AND, OR, NOT, IS NULL and = over every pair of TRUE, FALSE and NULL. The
-- subquery makes a and b from i: a DECIMAL(1, 0) cast of 18 overflows to
-- NULL, so (i % 3) * 9 gives FALSE, TRUE, NULL, and (i / 3) * 9 the same
-- for each group of three rows.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '0',
  'fields.i.end' = '8'
);

CREATE TABLE sink (
  i INT,
  a BOOLEAN,
  b BOOLEAN,
  a_and_b BOOLEAN,
  a_or_b BOOLEAN,
  not_a BOOLEAN,
  a_is_null BOOLEAN,
  and_is_not_null BOOLEAN,
  a_eq_b BOOLEAN,
  a_ne_b BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  a,
  b,
  a AND b,
  a OR b,
  NOT a,
  a IS NULL,
  (a AND b) IS NOT NULL,
  a = b,
  a <> b
FROM (
  SELECT
    i,
    CAST((i % 3) * 9 AS DECIMAL(1, 0)) > 0 AS a,
    CAST((i / 3) * 9 AS DECIMAL(1, 0)) > 0 AS b
  FROM source
);
