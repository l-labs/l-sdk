-- A granule of a float key that holds a number and then a NaN: the server sorts NaN last, L sorts its null first.
CREATE TABLE t (k Float64, v Int32) ENGINE=MergeTree ORDER BY k SETTINGS index_granularity=2;
INSERT INTO t SELECT [1,nan,nan,nan][number+1], number+1 FROM numbers(4);
SELECT * FROM t ORDER BY v;
