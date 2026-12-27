-- Every row deleted.
-- rows: 0
CREATE TABLE t (a Int32, s String) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4;
INSERT INTO t SELECT number, toString(number) FROM numbers(6);
DELETE FROM t WHERE a>=0;
SELECT * FROM t ORDER BY a;
