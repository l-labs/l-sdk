-- As compact_kinds, with one mark a column where the server would write one a stream.
-- only: 27.1.1.1439
CREATE TABLE t (a Int32, s String, ns Nullable(String), n Nullable(Int64), z Float64, zs String, d Date,
 e Enum8('x'=1,'y'=2), f FixedString(3), l LowCardinality(String), ln LowCardinality(Nullable(String))) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, write_marks_for_substreams_in_compact_parts=0;
INSERT INTO t SELECT number, concat('v',toString(number%5)), if(number%3=1,NULL,toString(number)), if(number%4=1,NULL,number*10),
 if(number=17,2.5,0), if(number=6,'hit',''), toDate('2024-02-28')+number, number%2+1, toString(number%4),
 concat('k',toString(number%3)), if(number%5=0,NULL,toString(number%3)) FROM numbers(22);
SELECT * FROM t ORDER BY a;
