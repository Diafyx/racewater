-- TRY_CAST gives NULL where CAST would fail the job (a string that is not a
-- number or a BOOLEAN, or is out of range), and the CAST's value elsewhere.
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
  string_to_tinyint STRING,
  string_to_boolean BOOLEAN,
  string_to_decimal STRING,
  not_a_number STRING,
  string_to_double STRING,
  int_to_tinyint STRING,
  double_to_decimal STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(TRY_CAST(CAST(i * 100 AS STRING) AS TINYINT) AS STRING),
  TRY_CAST(CASE WHEN i > 0 THEN 'yes' WHEN i = 0 THEN 'no' ELSE 'maybe' END AS BOOLEAN),
  CAST(TRY_CAST(CAST(i * 5 AS STRING) AS DECIMAL(1, 0)) AS STRING),
  CAST(TRY_CAST(CASE WHEN i = 0 THEN 'x' ELSE CAST(i AS STRING) END AS INT) AS STRING),
  CAST(TRY_CAST(CAST(i AS STRING) AS DOUBLE) AS STRING),
  CAST(TRY_CAST(i * 100 AS TINYINT) AS STRING),
  CAST(TRY_CAST(CAST(i AS DOUBLE) / 4 AS DECIMAL(3, 2)) AS STRING)
FROM source;
