-- Deletes that take the first granule, the last, both ends of others, a whole part, and nothing of one.
CREATE TABLE t (a Int32, s String, n Nullable(Int64), l LowCardinality(String), z Float64) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, toString(number), if(number%3=0,NULL,number), concat('k',toString(number%3)), 0 FROM numbers(18);
INSERT INTO t SELECT number+20, toString(number), number, 'one', 1.5 FROM numbers(6);
INSERT INTO t SELECT number+30, toString(number), NULL, 'two', 0 FROM numbers(9);
DELETE FROM t WHERE a<4 OR a IN (4,11) OR a>=16 AND a<30 OR a=38;
INSERT INTO t SELECT number+40, toString(number), number, 'new', 0 FROM numbers(5);
SELECT * FROM t ORDER BY a;
