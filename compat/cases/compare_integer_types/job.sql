-- Comparisons between the integer types, and with NULL. The SMALLINT cast
-- wraps around for i = 2 and i = -2, so its comparison with the INT value
-- shows both widths.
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
  tinyint_lt BOOLEAN,
  smallint_ge BOOLEAN,
  int_eq BOOLEAN,
  int_ne BOOLEAN,
  bigint_gt BOOLEAN,
  bigint_le BOOLEAN,
  tinyint_eq_bigint BOOLEAN,
  smallint_lt_int BOOLEAN,
  eq_null BOOLEAN,
  null_lt BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(i AS TINYINT) < CAST(1 AS TINYINT),
  CAST(i AS SMALLINT) >= 0,
  i = 0,
  i <> 0,
  CAST(i AS BIGINT) > 1,
  CAST(i AS BIGINT) <= -1,
  CAST(i AS TINYINT) = CAST(i AS BIGINT),
  CAST(i * 20000 AS SMALLINT) < i * 20000,
  i = CAST(NULL AS INT),
  CAST(NULL AS BIGINT) < i
FROM source;
