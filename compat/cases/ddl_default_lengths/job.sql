-- The lengths Flink gives CHAR and VARCHAR written without one: CHAR is
-- CHAR(1) and VARCHAR is VARCHAR(2147483647), the same as STRING. The
-- source column is a plain VARCHAR, and casts to plain CHAR and VARCHAR
-- show the lengths: a five-character string stays whole in VARCHAR and is
-- cut to one character in CHAR.
CREATE TABLE source (
  n BIGINT,
  s VARCHAR
) WITH (
  'connector' = 'datagen',
  'fields.n.kind' = 'sequence',
  'fields.n.start' = '12345',
  'fields.n.end' = '12347',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '100001',
  'fields.s.end' = '100003'
);

CREATE TABLE sink (
  s VARCHAR,
  n_to_varchar VARCHAR,
  n_to_char CHAR
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  CAST(n AS VARCHAR),
  CAST(n AS CHAR)
FROM source;
