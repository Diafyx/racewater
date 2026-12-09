-- feature: EXECUTE STATEMENT SET
-- docs: https://nightlies.apache.org/flink/flink-docs-release-2.3/docs/sql/reference/dml/insert/
EXECUTE STATEMENT SET BEGIN
INSERT INTO sink_a SELECT * FROM orders;
INSERT INTO sink_b SELECT * FROM orders;
END
