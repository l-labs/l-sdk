-- Two parts merged: a granule holds blocks of both, each with its own dictionary.
SET allow_suspicious_low_cardinality_types=1;
CREATE TABLE t (a Int32, l LowCardinality(String), n LowCardinality(Nullable(String)), i LowCardinality(Int32)) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number*4, concat('k',toString(number*7%23)), if(number%6=0,NULL,toString(number*5%29)), number*11%31 FROM numbers(21);
INSERT INTO t SELECT a+1, concat('m',l), n, i+1 FROM t;
INSERT INTO t SELECT a+2, l, n, i+7 FROM t;
OPTIMIZE TABLE t FINAL;
SELECT * FROM t ORDER BY a;
