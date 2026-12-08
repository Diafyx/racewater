-- feature: deduplication on processing time
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/queries/deduplication/
SELECT order_id, price FROM (
  SELECT *, ROW_NUMBER() OVER (PARTITION BY order_id ORDER BY proc ASC) AS rn
  FROM items
) WHERE rn = 1
