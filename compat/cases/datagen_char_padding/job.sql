-- How a datagen sequence fills CHAR(n) columns whose values are shorter
-- than n: does the source pad them with spaces, and do functions see the
-- padding? datagen_sequence_types prints a CHAR(5) sequence value as `1`;
-- this case adds CHAR_LENGTH and a concatenation, which show the stored
-- value. VARCHAR is there to compare.
CREATE TABLE source (
  id INT,
  c1 CHAR(1),
  c3 CHAR(3),
  c10 CHAR(10),
  v10 VARCHAR(10)
) WITH (
  'connector' = 'datagen',
  'fields.id.kind' = 'sequence',
  'fields.id.start' = '1',
  'fields.id.end' = '3',
  'fields.c1.kind' = 'sequence',
  'fields.c1.start' = '1',
  'fields.c1.end' = '3',
  'fields.c3.kind' = 'sequence',
  'fields.c3.start' = '8',
  'fields.c3.end' = '10',
  'fields.c10.kind' = 'sequence',
  'fields.c10.start' = '-1',
  'fields.c10.end' = '1',
  'fields.v10.kind' = 'sequence',
  'fields.v10.start' = '1',
  'fields.v10.end' = '3'
);

CREATE TABLE sink (
  id INT,
  c1 CHAR(1),
  c3 CHAR(3),
  c10 CHAR(10),
  v10 VARCHAR(10),
  c3_length INT,
  c10_length INT,
  v10_length INT,
  c3_marked STRING,
  c10_marked STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  id,
  c1,
  c3,
  c10,
  v10,
  CHAR_LENGTH(c3),
  CHAR_LENGTH(c10),
  CHAR_LENGTH(v10),
  CONCAT(c3, '|'),
  CONCAT(c10, '|')
FROM source;
