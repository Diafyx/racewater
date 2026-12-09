-- Integer arithmetic at the edge of each type's range. Each result is cast
-- to STRING, so the sink keeps the value of the type Flink computed.
CREATE TABLE source (
  t TINYINT,
  i INT,
  b BIGINT
) WITH (
  'connector' = 'datagen',
  'fields.t.kind' = 'sequence',
  'fields.t.start' = '125',
  'fields.t.end' = '127',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '2147483645',
  'fields.i.end' = '2147483647',
  'fields.b.kind' = 'sequence',
  'fields.b.start' = '9223372036854775805',
  'fields.b.end' = '9223372036854775807'
);

CREATE TABLE sink (
  t TINYINT,
  t_plus_one STRING,
  i INT,
  i_plus_one STRING,
  i_times_two STRING,
  b BIGINT,
  b_plus_one STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  t,
  CAST(t + CAST(1 AS TINYINT) AS STRING),
  i,
  CAST(i + 1 AS STRING),
  CAST(i * 2 AS STRING),
  b,
  CAST(b + 1 AS STRING)
FROM source;
