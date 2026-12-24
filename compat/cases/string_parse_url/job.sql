-- PARSE_URL of each part of a plain http URL, a query value by key (NULL
-- for a missing key), a part name in lower case (NULL) and a missing user
-- (NULL). racewater runs it once the Java results in
-- crates/functions/src/string_extras/java17.txt are recorded.
CREATE TABLE source (
  s STRING,
  i INT
) WITH (
  'connector' = 'datagen',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '1',
  'fields.s.end' = '3',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '1',
  'fields.i.end' = '3'
);

CREATE TABLE sink (
  s STRING,
  host STRING,
  path STRING,
  query STRING,
  ref STRING,
  protocol STRING,
  file STRING,
  authority STRING,
  userinfo STRING,
  userinfo_missing STRING,
  query_key STRING,
  query_missing STRING,
  part_lower STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  s,
  PARSE_URL(CONCAT('http://facebook.com/path', s, '/p.php?k1=v1&k2=v2#Ref1'), 'HOST'),
  PARSE_URL(CONCAT('http://facebook.com/path', s, '/p.php?k1=v1&k2=v2#Ref1'), 'PATH'),
  PARSE_URL(CONCAT('http://facebook.com/path', s, '/p.php?k1=v1&k2=v2#Ref1'), 'QUERY'),
  PARSE_URL(CONCAT('http://facebook.com/path', s, '/p.php?k1=v1&k2=v2#Ref1'), 'REF'),
  PARSE_URL(CONCAT('http://facebook.com/path', s, '/p.php?k1=v1&k2=v2#Ref1'), 'PROTOCOL'),
  PARSE_URL(CONCAT('http://facebook.com/path', s, '/p.php?k1=v1&k2=v2#Ref1'), 'FILE'),
  PARSE_URL(CONCAT('http://u:p@a.com:8080/', s), 'AUTHORITY'),
  PARSE_URL(CONCAT('http://u:p@a.com:8080/', s), 'USERINFO'),
  PARSE_URL(CONCAT('http://a.com/', s), 'USERINFO'),
  PARSE_URL(CONCAT('http://a.com/p?k1=v', s, '&k2=w'), 'QUERY', 'k1'),
  PARSE_URL(CONCAT('http://a.com/p?k1=v', s), 'QUERY', 'k3'),
  PARSE_URL(CONCAT('http://a.com/', s), 'host')
FROM source;
