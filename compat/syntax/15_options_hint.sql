-- feature: dynamic table options hint
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/queries/hints/
SELECT * FROM kafka_events /*+ OPTIONS('scan.startup.mode' = 'earliest-offset') */
