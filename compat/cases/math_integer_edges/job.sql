-- ABS, SIGN, MOD, BIN and HEX at the smallest value of each integer type.
-- Flink calls Java's abs of the operand's own type, so ABS of the smallest
-- value is that value again. BIN and HEX widen the value to BIGINT first.
CREATE TABLE source (
  t TINYINT,
  s SMALLINT,
  i INT,
  b BIGINT
) WITH (
  'connector' = 'datagen',
  'fields.t.kind' = 'sequence',
  'fields.t.start' = '-128',
  'fields.t.end' = '-124',
  'fields.s.kind' = 'sequence',
  'fields.s.start' = '-32768',
  'fields.s.end' = '-32764',
  'fields.i.kind' = 'sequence',
  'fields.i.start' = '-2147483648',
  'fields.i.end' = '-2147483644',
  'fields.b.kind' = 'sequence',
  'fields.b.start' = '-9223372036854775808',
  'fields.b.end' = '-9223372036854775804'
);

CREATE TABLE sink (
  t TINYINT,
  abs_t STRING,
  abs_s STRING,
  abs_i STRING,
  abs_b STRING,
  abs_decimal STRING,
  sign_i STRING,
  sign_b STRING,
  sign_decimal STRING,
  mod_b_7 STRING,
  mod_i_minus_3 STRING,
  bin_t STRING,
  bin_t_plus_128 STRING,
  hex_i STRING,
  hex_b STRING
) WITH (
  'connector' = 'print'
);

INSERT INTO sink
SELECT
  t,
  CAST(ABS(t) AS STRING),
  CAST(ABS(s) AS STRING),
  CAST(ABS(i) AS STRING),
  CAST(ABS(b) AS STRING),
  CAST(ABS(CAST(t AS DECIMAL(5, 2)) / 8) AS STRING),
  CAST(SIGN(i) AS STRING),
  CAST(SIGN(b + 9223372036854775806) AS STRING),
  CAST(SIGN(CAST(t + 126 AS DECIMAL(5, 2))) AS STRING),
  CAST(MOD(b, 7) AS STRING),
  CAST(MOD(i, -3) AS STRING),
  BIN(t),
  BIN(t + 128),
  HEX(i),
  HEX(b)
FROM source;
