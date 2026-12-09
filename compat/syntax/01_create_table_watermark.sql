-- feature: CREATE TABLE with WATERMARK and WITH options
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/ddl/create/
CREATE TABLE orders (
  order_id BIGINT,
  price DECIMAL(10, 2),
  order_time TIMESTAMP(3),
  WATERMARK FOR order_time AS order_time - INTERVAL '5' SECOND
) WITH (
  'connector' = 'datagen',
  'rows-per-second' = '10'
)
