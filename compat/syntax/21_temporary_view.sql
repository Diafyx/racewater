-- feature: CREATE TEMPORARY VIEW
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/ddl/create/
CREATE TEMPORARY VIEW big_orders AS SELECT * FROM orders WHERE price > 100
