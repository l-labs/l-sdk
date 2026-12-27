-- A Wide MergeTree part with a key, a null, a string and a sparse column.
CREATE TABLE t (a Int32, s String, n Nullable(Int64), z Float64) ENGINE=MergeTree ORDER BY a
 SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, concat('v',toString(number%3)), if(number%4=1,NULL,number*10), if(number=17,2.5,0) FROM numbers(40);
SELECT * FROM t ORDER BY a;
