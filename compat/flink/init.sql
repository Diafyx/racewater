-- The SQL client runs this before every case (compat/flink/record.sh).
-- With table.dml-sync, the client waits for each INSERT to finish, so the
-- recorder reads the rows of a finished job.
SET 'table.dml-sync' = 'true';
