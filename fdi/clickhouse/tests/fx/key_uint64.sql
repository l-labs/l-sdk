-- The widest unsigned key within a long.
-- q: select from t where k>5000000000000000000
CREATE TABLE t (k UInt64, v Int32) ENGINE=MergeTree ORDER BY k SETTINGS index_granularity=2;
INSERT INTO t SELECT number*600000000000000000, number FROM numbers(16);
SELECT * FROM t WHERE k>5000000000000000000 ORDER BY ALL;
