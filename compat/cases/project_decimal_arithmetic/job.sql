-- DECIMAL arithmetic. Each result is cast to STRING, so the sink keeps the
-- precision and scale Flink computed.
CREATE TABLE source (
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '4'
);

CREATE TABLE sink (
  d DECIMAL(10, 2),
  d_plus STRING,
  d_minus STRING,
  d_times STRING,
  d_div STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  d,
  CAST(d + 0.105 AS STRING),
  CAST(d - 10 AS STRING),
  CAST(d * 1.25 AS STRING),
  CAST(d / 3 AS STRING)
FROM (SELECT CAST(i AS DECIMAL(10, 2)) AS d FROM source);
