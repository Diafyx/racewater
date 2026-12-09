-- The datagen source with a sequence field of each v0.1.0 type that has a
-- sequence generator. BOOLEAN has none, so the query computes it.
CREATE TABLE source (
  f_tinyint TINYINT,
  f_smallint SMALLINT,
  f_int INT,
  f_bigint BIGINT,
  f_float FLOAT,
  f_double DOUBLE,
  f_decimal DECIMAL(10, 2),
  f_char CHAR(5),
  f_varchar VARCHAR(10),
  f_string STRING
) WITH (
  'connector' = 'datagen',
  'fields.f_tinyint.kind' = 'sequence',
  'fields.f_tinyint.start' = '1',
  'fields.f_tinyint.end' = '5',
  'fields.f_smallint.kind' = 'sequence',
  'fields.f_smallint.start' = '1',
  'fields.f_smallint.end' = '5',
  'fields.f_int.kind' = 'sequence',
  'fields.f_int.start' = '1',
  'fields.f_int.end' = '5',
  'fields.f_bigint.kind' = 'sequence',
  'fields.f_bigint.start' = '1',
  'fields.f_bigint.end' = '5',
  'fields.f_float.kind' = 'sequence',
  'fields.f_float.start' = '1',
  'fields.f_float.end' = '5',
  'fields.f_double.kind' = 'sequence',
  'fields.f_double.start' = '1',
  'fields.f_double.end' = '5',
  'fields.f_decimal.kind' = 'sequence',
  'fields.f_decimal.start' = '1',
  'fields.f_decimal.end' = '5',
  'fields.f_char.kind' = 'sequence',
  'fields.f_char.start' = '1',
  'fields.f_char.end' = '5',
  'fields.f_varchar.kind' = 'sequence',
  'fields.f_varchar.start' = '1',
  'fields.f_varchar.end' = '5',
  'fields.f_string.kind' = 'sequence',
  'fields.f_string.start' = '1',
  'fields.f_string.end' = '5'
);

CREATE TABLE sink (
  f_tinyint TINYINT,
  f_smallint SMALLINT,
  f_int INT,
  f_bigint BIGINT,
  f_float FLOAT,
  f_double DOUBLE,
  f_decimal DECIMAL(10, 2),
  f_char CHAR(5),
  f_varchar VARCHAR(10),
  f_string STRING,
  f_boolean BOOLEAN
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  f_tinyint,
  f_smallint,
  f_int,
  f_bigint,
  f_float,
  f_double,
  f_decimal,
  f_char,
  f_varchar,
  f_string,
  f_int % 2 = 0
FROM source;
