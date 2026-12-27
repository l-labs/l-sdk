-- CODEC(DoubleDelta), the usual one for times and counters: every width, alone and under another codec.
CREATE TABLE t (n Int32 CODEC(DoubleDelta), a DateTime('UTC') CODEC(DoubleDelta,LZ4), b DateTime64(3,'UTC') CODEC(DoubleDelta), c Int64 CODEC(DoubleDelta,ZSTD(1)),
 d UInt16 CODEC(DoubleDelta), e UInt8 CODEC(DoubleDelta), f Nullable(Int64) CODEC(DoubleDelta,LZ4)) ENGINE=MergeTree ORDER BY n SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, toDateTime('2024-02-28 23:59:59','UTC')+number*15+(number%7=3), toDateTime64('2024-02-28 23:59:59.5',3,'UTC')+number*60,
 if(number%9=8,9223372036854775806,-9223372036854775806)+number%2, number*number*31, number*number, if(number%4=1,NULL,number*number*number) FROM numbers(41);
SELECT * FROM t ORDER BY n;
