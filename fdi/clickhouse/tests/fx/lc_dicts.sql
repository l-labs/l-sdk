-- More distinct values than one dictionary holds: another dictionary follows.
SET allow_suspicious_low_cardinality_types=1;
SET low_cardinality_max_dictionary_size=5;
CREATE TABLE t (a Int32, l LowCardinality(String), n LowCardinality(Nullable(String)), i LowCardinality(Int32)) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, concat('k',toString(number*7%23)), if(number%6=0,NULL,toString(number*5%29)), number*11%31 FROM numbers(40);
SELECT * FROM t ORDER BY a;
