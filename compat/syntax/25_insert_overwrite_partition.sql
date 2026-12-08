-- feature: INSERT OVERWRITE with static PARTITION
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/dml/insert/
INSERT OVERWRITE logs PARTITION (dt = '2026-12-07') SELECT msg FROM raw_logs
