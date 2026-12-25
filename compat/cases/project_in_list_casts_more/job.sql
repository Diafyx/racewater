-- IN casts each value of the list to the type of the value looked for
-- (Calcite's convertInToOr), unless both have the same type name. This case
-- records the number casts racewater does not follow yet: an integer to
-- DECIMAL (1000 does not fit DECIMAL(3, 1)), a DOUBLE or FLOAT to INT, an
-- integer to FLOAT or DOUBLE where the value changes (2^24 + 1 and
-- 2^53 + 1), a DECIMAL to FLOAT or DOUBLE, and a FLOAT or DOUBLE to DECIMAL.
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
  dec_in_ints BOOLEAN,
  dec_in_int_overflow BOOLEAN,
  dec_in_int_overflow_run BOOLEAN,
  int_in_double BOOLEAN,
  int_in_double_run BOOLEAN,
  int_in_huge_double BOOLEAN,
  int_in_float BOOLEAN,
  float_in_int BOOLEAN,
  double_in_bigint BOOLEAN,
  float_in_dec BOOLEAN,
  double_in_dec BOOLEAN,
  dec_in_float BOOLEAN,
  dec_in_double BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(i AS DECIMAL(3, 1)) IN (1, 2),
  CAST(i AS DECIMAL(3, 1)) IN (1000),
  CAST(i AS DECIMAL(3, 1)) IN (i * 1000),
  i IN (1.5e0),
  i IN (CAST(i AS DOUBLE) + 0.5),
  i IN (1e10),
  i IN (CAST(1.5 AS FLOAT)),
  CAST(i AS FLOAT) + 16777216 IN (16777217),
  CAST(i AS DOUBLE) + 9007199254740992 IN (9007199254740993),
  CAST(i AS FLOAT) / 10 IN (0.1),
  CAST(i AS DOUBLE) / 10 IN (0.1),
  CAST(i AS DECIMAL(3, 1)) IN (CAST(1.96 AS FLOAT)),
  CAST(i AS DECIMAL(3, 1)) IN (1.96e0)
FROM source;
