-- A comment that reads like a key clause.
-- q: select from t where a=5
CREATE TABLE t (a Int32, b Int32 COMMENT 'ORDER BY b') ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=2;
INSERT INTO t SELECT number, 90-number FROM numbers(16);
SELECT * FROM t WHERE a=5 ORDER BY ALL;
