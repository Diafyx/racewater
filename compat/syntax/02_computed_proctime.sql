-- feature: computed columns and PROCTIME()
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/ddl/create/
CREATE TABLE items (
  price DOUBLE,
  quantity INT,
  cost AS price * quantity,
  proc AS PROCTIME()
) WITH ('connector' = 'datagen')
