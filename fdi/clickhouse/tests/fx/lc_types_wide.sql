-- LowCardinality over types that are not String.
SET allow_suspicious_low_cardinality_types=1;
CREATE TABLE t (a Int32, i LowCardinality(Int32), j LowCardinality(Nullable(Int64)), f LowCardinality(FixedString(4)), g LowCardinality(Nullable(FixedString(4))),
 d LowCardinality(Date), t LowCardinality(DateTime), r LowCardinality(Float64), u LowCardinality(UInt8)) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, number%3*1000, if(number%4=0,NULL,number%3), toString(number%5), if(number%4=1,NULL,toString(number%3)),
 toDate('2024-02-28')+number%3, toDateTime('2024-02-28 23:59:59','UTC')+number%2, [0,0.1,-2.5][number%3+1], number%2*255 FROM numbers(18);
SELECT * FROM t ORDER BY a;
