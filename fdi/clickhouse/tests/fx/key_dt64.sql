-- A key that leaves L's range inside a granule: the filter must not drop the granule, so its rows are an error.
-- q: select from t where k>2291.06.01D
-- err: *DateTime64(3) 10192780800000 is outside 1707.09.22 to 2292.04.10*
CREATE TABLE t (k DateTime64(3,'UTC'), v Int32) ENGINE=MergeTree ORDER BY k SETTINGS index_granularity=4;
INSERT INTO t SELECT toDateTime64('2285-01-01 00:00:00',3,'UTC')+number*31536000, number FROM numbers(12);
SELECT * FROM t WHERE k>'2291-06-01 00:00:00' ORDER BY ALL;
