-- IN casts each value of the list to the type of the value looked for
-- (Calcite's convertInToOr), unless both have the same type name: 1.5 to
-- INT, 257 to TINYINT, a DOUBLE to FLOAT. racewater does not follow these
-- casts yet; this case records what Flink does.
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
  int_in_decimals BOOLEAN,
  tinyint_in_int BOOLEAN,
  float_in_double BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  i,
  i IN (1.5, 3),
  CAST(i AS TINYINT) IN (257),
  CAST(i AS FLOAT) / 10 IN (0.1e0)
FROM source;
