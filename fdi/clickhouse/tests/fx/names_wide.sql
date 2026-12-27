-- Column names the server escapes in its file names.
CREATE TABLE t (a Int32, `x-y` String, `p q` Nullable(Int32), `v%1` LowCardinality(String), `naïve` Float64) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, toString(number), if(number=2,NULL,number), 'l', number/4 FROM numbers(6);
SELECT * FROM t ORDER BY a;
