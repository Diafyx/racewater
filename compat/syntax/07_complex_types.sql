-- feature: ARRAY, MAP, ROW types and TIMESTAMP WITH LOCAL TIME ZONE
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/data-types/
CREATE TABLE nested (
  tags ARRAY<STRING>,
  attrs MAP<STRING, INT>,
  addr ROW<city STRING, zip INT>,
  ts TIMESTAMP(3) WITH LOCAL TIME ZONE
) WITH ('connector' = 'datagen')
