-- A key column after a string.
-- q: select from t where k=5
CREATE TABLE t (s String, k Int32) ENGINE=MergeTree ORDER BY (s, k) SETTINGS index_granularity=2;
INSERT INTO t SELECT number<8?'a':'bbbbb', toInt32(number*number)-20 FROM numbers(16);
SELECT * FROM t WHERE k=5 ORDER BY ALL;
