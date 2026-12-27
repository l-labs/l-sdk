-- CODEC(Gorilla), the usual one for measured floats: both widths, alone and under another codec.
CREATE TABLE t (n Int32, a Float64 CODEC(Gorilla), b Float32 CODEC(Gorilla,LZ4), c Float64 CODEC(Gorilla,ZSTD(1)), d Nullable(Float64) CODEC(Gorilla,LZ4)) ENGINE=MergeTree ORDER BY n SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, 20+intDiv(number,3)/8, number/7, [0,nan,inf,-1e300,reinterpretAsFloat64(toUInt64(1)),-0.][number%6+1], if(number%4=1,NULL,number/10) FROM numbers(41);
SELECT * FROM t ORDER BY n;
