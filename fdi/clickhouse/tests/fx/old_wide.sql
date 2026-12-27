-- As wide_kinds, laid out the way older servers do: strings in one stream, a mark a column, no list of streams.
-- only: 27.1.1.1439
CREATE TABLE t (a Int32, `x-y` Nullable(String), s String, ns Nullable(String), n Nullable(Int64), z Float64, zs String, d Date,
 e Enum8('x'=1,'y'=2), f FixedString(3), l LowCardinality(String), ln LowCardinality(Nullable(String))) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0, string_serialization_version='single_stream', serialization_info_version='basic', write_marks_for_substreams_in_compact_parts=0;
INSERT INTO t SELECT number, if(number%2=0,NULL,toString(number)), concat('v',toString(number%5)), if(number%3=1,NULL,toString(number)), if(number%4=1,NULL,number*10),
 if(number=17,2.5,0), if(number=6,'hit',''), toDate('2024-02-28')+number, number%2+1, toString(number%4),
 concat('k',toString(number%3)), if(number%5=0,NULL,toString(number%3)) FROM numbers(22);
SELECT * FROM t ORDER BY a;
