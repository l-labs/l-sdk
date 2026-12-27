-- 24.8 cuts off the end of a DoubleDelta block whose size is no multiple of the value's: its own SELECT gives a wrong last value for each. L says so.
-- only: 24.8.14.39
-- err: *a bit stream ends early*
SET allow_suspicious_codecs=1;
CREATE TABLE t (a Int32, u UInt64 CODEC(DoubleDelta,LZ4)) ENGINE=MergeTree ORDER BY a
 SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0, min_compress_block_size=1000, max_compress_block_size=500;
INSERT INTO t SELECT number, cityHash64(number)%4611686018427387904 FROM numbers(200);
SELECT * FROM t ORDER BY a;
