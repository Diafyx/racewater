-- Division and modulo of integers, with negative operands. Each result is
-- cast to STRING, so the sink keeps the value of the type Flink computed.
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
  i_div_two STRING,
  i_mod_two STRING,
  i_div_minus_two STRING,
  i_mod_minus_two STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  CAST(i / 2 AS STRING),
  CAST(i % 2 AS STRING),
  CAST(i / -2 AS STRING),
  CAST(i % -2 AS STRING)
FROM source;
