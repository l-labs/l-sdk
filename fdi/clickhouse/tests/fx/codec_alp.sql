-- CODEC(ALP) on both float types: decimals, values with no short decimal form, exceptions among them, and more rows than one vector of 1024.
-- only: 27.1.1.1439
SET allow_experimental_codecs=1, allow_suspicious_codecs=1;
CREATE TABLE t (n Int32, a Float64 CODEC(ALP), b Float64 CODEC(ALP,LZ4), c Float32 CODEC(ALP), d Float64 CODEC(ALP), e Float32 CODEC(ALP,ZSTD(1)), f Float64 CODEC(ALP))
 ENGINE=MergeTree ORDER BY n SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, number/100, sqrt(number)*pi(), number/8-20, multiIf(number%97=5,1/0,number%97=6,-1/0,number%97=7,1e-300,number%97=8,-0.0,number/1000), sin(number), 1.25 FROM numbers(1500);
SELECT * FROM t ORDER BY n;
