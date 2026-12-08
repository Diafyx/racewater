-- feature: SESSION window TVF with PARTITION BY
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/queries/window-tvf/
SELECT window_start, window_end, item, SUM(price) AS total
FROM TABLE(SESSION(TABLE bids PARTITION BY item, DESCRIPTOR(bidtime), INTERVAL '5' MINUTES))
GROUP BY item, window_start, window_end
