-- feature: PARTITIONED BY
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/ddl/create/
CREATE TABLE IF NOT EXISTS logs (
  msg STRING,
  dt STRING
) PARTITIONED BY (dt) WITH ('connector' = 'filesystem', 'path' = '/tmp/logs', 'format' = 'csv')
