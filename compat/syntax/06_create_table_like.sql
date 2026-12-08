-- feature: CREATE TABLE ... LIKE
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/ddl/create/
CREATE TABLE orders_with_watermark (
  WATERMARK FOR order_time AS order_time - INTERVAL '5' SECOND
) WITH ('scan.startup.mode' = 'latest-offset')
LIKE orders (OVERWRITING OPTIONS)
