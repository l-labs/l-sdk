-- A damaged part that agrees with itself: a DELETE kept two rows, and the count says 3900000000. Those two are the answer,
-- and nothing may take memory for the rest: q_ch_huge reads this under a limit that 8 bytes a row would break.
-- mask: 3900000000 9 30
CREATE TABLE t (z Float64) ENGINE=MergeTree ORDER BY tuple()
 SETTINGS index_granularity=64, compress_marks=0, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT if(number=9,1.5,if(number=30,2.5,0)) FROM numbers(40);
DELETE FROM t WHERE z=0;
SELECT * FROM t ORDER BY z;
