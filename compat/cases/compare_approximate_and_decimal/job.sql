-- Comparisons of FLOAT, DOUBLE and DECIMAL. A DECIMAL compared with a
-- DOUBLE by <= is compared as two doubles with Java's Double.compare, which
-- puts 0.0 above -0.0 (i = 0 in decimal_le_minus_x). = casts both sides to
-- their common type first: a FLOAT = DOUBLE compares two FLOATs, so
-- tenth_float_eq_double is TRUE. NaN equals nothing. x / 0 is a DOUBLE
-- division by zero: Infinity, -Infinity or NaN, not an error.
CREATE TABLE source (
  i INT,
  x DOUBLE
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2',
  'fields.i.end' = '2',
  'fields.x.kind' = 'sequence',
  'fields.x.start' = '-2',
  'fields.x.end' = '2'
);

CREATE TABLE sink (
  i INT,
  double_gt_decimal BOOLEAN,
  float_eq_double BOOLEAN,
  tenth_float_eq_double BOOLEAN,
  decimal_eq_double BOOLEAN,
  decimal_lt_decimal BOOLEAN,
  decimal_eq_int BOOLEAN,
  decimal_le_minus_x BOOLEAN,
  infinity_gt_zero BOOLEAN,
  eq_nan BOOLEAN,
  float_infinity_lt_zero BOOLEAN,
  x_div_zero STRING,
  null_eq_double BOOLEAN,
  decimal_gt_null BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  x / 4 > 0.25,
  CAST(x AS FLOAT) = x,
  CAST(x / 10 AS FLOAT) = x / 10,
  CAST(i AS DECIMAL(5, 2)) / 4 = x / 4,
  CAST(i AS DECIMAL(5, 2)) < 1.5,
  CAST(i AS DECIMAL(3, 1)) = i,
  CAST(i AS DECIMAL(3, 1)) <= -x,
  x / 0 > 0,
  x / 0 = CAST('NaN' AS DOUBLE),
  CAST(x AS FLOAT) / 0 < 0,
  CAST(x / 0 AS STRING),
  CAST(NULL AS DOUBLE) = x,
  CAST(i AS DECIMAL(3, 1)) > CAST(NULL AS DOUBLE)
FROM source;
