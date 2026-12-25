-- DECIMAL rounding is HALF_UP (halves away from zero), and a DECIMAL
-- result with more digits than its precision is NULL, not an error: in
-- casts from DECIMAL, DOUBLE and INT, and in arithmetic whose precision is
-- cut to 38. Each result is cast to STRING, so the sink keeps the scale.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-3',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  i INT,
  eighth_to_scale_2 STRING,
  half_to_scale_0 STRING,
  double_eighth_to_scale_2 STRING,
  int_overflow STRING,
  times_overflow STRING,
  plus_overflow STRING,
  divide_scale_10 STRING,
  divide_by_three STRING,
  plus_cut_to_38 STRING,
  times_cut_to_38 STRING,
  null_times STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(CAST(CAST(i AS DECIMAL(5, 2)) / 8 AS DECIMAL(5, 2)) AS STRING),
  CAST(CAST(CAST(i AS DECIMAL(3, 1)) + 0.5 AS DECIMAL(2, 0)) AS STRING),
  CAST(CAST(CAST(i AS DOUBLE) / 8 AS DECIMAL(4, 2)) AS STRING),
  CAST(CAST(i * 1000 AS DECIMAL(4, 1)) AS STRING),
  CAST(CAST(i AS DECIMAL(38, 0)) * CAST('99999999999999999999999999999999999999' AS DECIMAL(38, 0)) AS STRING),
  CAST(CAST('99999999999999999999999999999999999999' AS DECIMAL(38, 0)) + CAST(i AS DECIMAL(38, 0)) AS STRING),
  CAST(CAST(1 AS DECIMAL(38, 10)) / CAST(i * i + 2 AS DECIMAL(5, 0)) AS STRING),
  CAST(CAST(i AS DECIMAL(10, 2)) / 3 AS STRING),
  CAST(CAST(i AS DECIMAL(38, 10)) + CAST(i AS BIGINT) AS STRING),
  CAST(CAST(i AS DECIMAL(20, 10)) * CAST(i AS DECIMAL(20, 10)) AS STRING),
  CAST(CAST(NULL AS DECIMAL(5, 2)) * 2 AS STRING)
FROM source;
