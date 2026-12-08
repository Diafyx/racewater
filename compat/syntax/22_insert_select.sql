-- feature: INSERT INTO ... SELECT with CAST to STRING
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/dml/insert/
INSERT INTO sink_a SELECT order_id, CAST(price AS STRING) FROM orders WHERE price > 10
