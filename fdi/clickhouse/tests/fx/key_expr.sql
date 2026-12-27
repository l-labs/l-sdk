-- A key that is an expression over the column.
-- q: select from t where a=50
CREATE TABLE t (a Int64, b Int32) ENGINE=MergeTree ORDER BY -a SETTINGS index_granularity=2;
INSERT INTO t SELECT number*10, number FROM numbers(16);
SELECT * FROM t WHERE a=50 ORDER BY ALL;
