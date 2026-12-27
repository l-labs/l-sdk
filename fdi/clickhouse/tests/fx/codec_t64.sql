-- CODEC(T64) at every width and both variants, enums with negative values too, under LZ4 and ZSTD, over blocks that are no multiple of 64 rows.
SET allow_suspicious_codecs=1;
CREATE TABLE t (n Int32 CODEC(T64,LZ4), a Int64 CODEC(T64), b Int64 CODEC(T64('bit'),LZ4), c UInt32 CODEC(T64,ZSTD(1)), d Int32 CODEC(T64('bit')),
 e UInt16 CODEC(T64,LZ4), f Int16 CODEC(T64('bit'),LZ4), g Int8 CODEC(T64), h UInt8 CODEC(T64,LZ4), i UInt64 CODEC(T64('bit'),ZSTD(1)), j Date CODEC(T64,LZ4),
 k DateTime('UTC') CODEC(T64,LZ4), l Int64 CODEC(T64,LZ4), m Nullable(Int64) CODEC(T64,LZ4), o Int64 CODEC(T64('bit'),LZ4),
 p Enum8('a'=-1,'b'=1,'c'=-128,'d'=127) CODEC(T64,LZ4), q Enum16('a'=-1,'b'=1,'c'=-3000) CODEC(T64('bit'),LZ4), r Enum8('x'=-7) CODEC(T64,LZ4))
 ENGINE=MergeTree ORDER BY n SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0, index_granularity=100;
INSERT INTO t SELECT number, number*number*1000003-5000000, 7-number*3, 4294967295-number*7, number*number-20000, number*201, number*100-15000, number%256-128, number%251,
 number*1000000007, toDate('2024-02-28')+number, toDateTime('2024-02-28 23:59:59','UTC')+number*86399, if(number%2=0,9223372036854775807-number,number-9223372036854775807),
 if(number%4=1,NULL,number*1000), 42,
 [-1,1,-128,127][number%4+1], [-1,1,-3000][number%3+1], -7 FROM numbers(333);
SELECT * FROM t ORDER BY n;
