-- A codec L does not decode is refused by the name the column definition gives it.
-- err: *nyi: clickhouse codec FPC*
CREATE TABLE t (n Int32, a Float64 CODEC(FPC)) ENGINE=MergeTree ORDER BY n SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, number/7 FROM numbers(9);
SELECT * FROM t ORDER BY n;
