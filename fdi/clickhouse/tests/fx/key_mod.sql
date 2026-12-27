-- A function inside an expression is as wide as the expression.
-- q: select from t where b=25000000
CREATE TABLE t (a UInt32, x UInt8, b Int32) ENGINE=MergeTree ORDER BY (intHash32(a) % 16, x, b) SETTINGS index_granularity=2;
INSERT INTO t SELECT 3, 0, number*5000000 FROM numbers(16);
SELECT * FROM t WHERE b=25000000 ORDER BY ALL;
