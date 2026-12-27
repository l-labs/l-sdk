-- The block number columns that a merge stores are not columns of the table.
CREATE TABLE t (a Int32, s String) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0, enable_block_number_column=1, enable_block_offset_column=1;
INSERT INTO t SELECT number, toString(number) FROM numbers(5);
INSERT INTO t SELECT number+5, toString(number) FROM numbers(5);
OPTIMIZE TABLE t FINAL;
SELECT * FROM t ORDER BY a;
