-- Columns with no bytes at all: every string null, or empty.
CREATE TABLE t (a Int32, n Nullable(String), s String, i Nullable(Int32)) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, NULL, '', NULL FROM numbers(9);
SELECT * FROM t ORDER BY a;
