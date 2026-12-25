-- A string literal is a CHAR of its length in UTF-16 code units, so a
-- character outside the Basic Multilingual Plane (here U+1F600) counts
-- twice. A CAST of a literal to the CHAR of that length keeps the value;
-- other CASTs cut and pad it, counting characters. The sink columns have
-- the query's types, so Flink adds no cast: if it typed the literals by
-- characters, the CHAR columns would show other padding. This file is
-- UTF-8.
CREATE TABLE source (
  s STRING
) WITH (
  'connector' = 'datagen',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '1'
);

CREATE TABLE sink (
  s STRING,
  as_written CHAR(3),
  same_length CHAR(2),
  one_longer CHAR(3),
  two_to_char3 CHAR(3),
  cut_to_varchar2 VARCHAR(2),
  same_length_eq_literal BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  '😀a',
  CAST('😀' AS CHAR(2)),
  CAST('😀' AS CHAR(3)),
  CAST('😀😀' AS CHAR(3)),
  CAST('😀ab' AS VARCHAR(2)),
  CAST('😀' AS CHAR(2)) = '😀'
FROM source;
