-- [NOT] IN with NULLs and values of narrower types, [NOT] BETWEEN with
-- ASYMMETRIC, SYMMETRIC and NULL bounds, IS [NOT] DISTINCT FROM, and
-- IS [NOT] TRUE / FALSE / UNKNOWN.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  i INT,
  in_list BOOLEAN,
  not_in_list BOOLEAN,
  in_with_null BOOLEAN,
  not_in_with_null BOOLEAN,
  null_in BOOLEAN,
  null_not_in BOOLEAN,
  in_narrower BOOLEAN,
  bigint_in BOOLEAN,
  double_in BOOLEAN,
  between_asymmetric BOOLEAN,
  between_reversed BOOLEAN,
  between_symmetric BOOLEAN,
  not_between_symmetric BOOLEAN,
  between_keyword BOOLEAN,
  between_null_low BOOLEAN,
  between_null_high BOOLEAN,
  distinct_nulls BOOLEAN,
  not_distinct_from_null BOOLEAN,
  distinct_from_one BOOLEAN,
  not_distinct_self BOOLEAN,
  is_true BOOLEAN,
  is_not_true BOOLEAN,
  is_false BOOLEAN,
  is_not_false BOOLEAN,
  is_unknown BOOLEAN,
  is_not_unknown BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  i IN (1, 2),
  i NOT IN (1, 2),
  i IN (1, CAST(NULL AS INT)),
  i NOT IN (1, CAST(NULL AS INT)),
  NULLIF(i, 0) IN (0, 1),
  NULLIF(i, 0) NOT IN (0, 1),
  i IN (CAST(1 AS TINYINT), CAST(3 AS SMALLINT)),
  CAST(i AS BIGINT) IN (1, 2),
  CAST(i AS DOUBLE) IN (1, 2.5e0),
  i BETWEEN -1 AND 1,
  i BETWEEN 2 AND -1,
  i BETWEEN SYMMETRIC 2 AND -1,
  i NOT BETWEEN SYMMETRIC 2 AND -1,
  i BETWEEN ASYMMETRIC 0 AND 2,
  i BETWEEN CAST(NULL AS INT) AND 1,
  i BETWEEN 0 AND NULLIF(i, 2),
  NULLIF(i, 0) IS DISTINCT FROM NULLIF(i, 1),
  NULLIF(i, 0) IS NOT DISTINCT FROM CAST(NULL AS INT),
  i IS DISTINCT FROM 1,
  NULLIF(i, 0) IS NOT DISTINCT FROM NULLIF(i, 0),
  (NULLIF(i, 0) > 0) IS TRUE,
  (NULLIF(i, 0) > 0) IS NOT TRUE,
  (NULLIF(i, 0) > 0) IS FALSE,
  (NULLIF(i, 0) > 0) IS NOT FALSE,
  (NULLIF(i, 0) > 0) IS UNKNOWN,
  (NULLIF(i, 0) > 0) IS NOT UNKNOWN
FROM source;
