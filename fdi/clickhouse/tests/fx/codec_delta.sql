-- CODEC(Delta) at every width: alone, under LZ4 and ZSTD, and over odd-sized blocks.
SET allow_suspicious_codecs=1;
CREATE TABLE t (n Int32 CODEC(Delta,LZ4), a Int64 CODEC(Delta), b Int64 CODEC(Delta,LZ4), c DateTime64(3,'UTC') CODEC(Delta(8),ZSTD(1)),
 d UInt32 CODEC(Delta(4)), e UInt16 CODEC(Delta(2),LZ4), f Date CODEC(Delta,ZSTD(1)), g Int8 CODEC(Delta(1),LZ4), h Float64 CODEC(Delta,LZ4),
 i Nullable(Int64) CODEC(Delta,LZ4), j Int32 CODEC(Delta(8),LZ4)) ENGINE=MergeTree ORDER BY n SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, number+1, number*number-50, toDateTime64('2024-02-28 23:59:59.5',3,'UTC')+number, 4294967295-number*7, number*999, toDate('2024-02-28')+number,
 number*3-60, number/8, if(number%4=1,NULL,number*1000), -number FROM numbers(41);
SELECT * FROM t ORDER BY n;
