-- Marks as plain bytes, in a part where a DELETE left two rows of forty: the test makes their counts huge.
CREATE TABLE t (a Int32, s String, z Float64, n Nullable(Int64)) ENGINE=MergeTree ORDER BY a
 SETTINGS index_granularity=64, compress_marks=0, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, toString(number), if(number=9,1.5,0), if(number%2=0,NULL,number) FROM numbers(40);
DELETE FROM t WHERE a NOT IN (9,30);
SELECT * FROM t ORDER BY a;
