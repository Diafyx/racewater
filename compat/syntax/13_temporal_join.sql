-- feature: temporal join FOR SYSTEM_TIME AS OF
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/queries/joins/
SELECT o.order_id, o.price * r.rate AS converted
FROM orders AS o
JOIN rates FOR SYSTEM_TIME AS OF o.order_time AS r
ON o.currency = r.currency
