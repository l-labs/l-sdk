-- The empty string in a key is L's null symbol.
CREATE TABLE t (k String, v Int32) ENGINE=MergeTree ORDER BY k SETTINGS index_granularity=2;
INSERT INTO t SELECT ['','a','b','c'][number+1], number+1 FROM numbers(4);
SELECT * FROM t ORDER BY v;
