-- feature: METADATA columns and backtick identifiers
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/ddl/create/
CREATE TABLE kafka_events (
  `user_id` BIGINT,
  `event_time` TIMESTAMP_LTZ(3) METADATA FROM 'timestamp',
  `partition` BIGINT METADATA VIRTUAL,
  `offset` BIGINT METADATA VIRTUAL
) WITH (
  'connector' = 'kafka',
  'topic' = 'events',
  'format' = 'json'
)
