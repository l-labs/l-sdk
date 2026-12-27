-- A descending column beside a shorter primary key.
-- only: 25.3.6.56 27.1.1.1439
-- q: select from t where a=5
CREATE TABLE t (a Int32, b Int32) ENGINE=MergeTree PRIMARY KEY a ORDER BY (a DESC, b) SETTINGS index_granularity=2, allow_experimental_reverse_key=1;
INSERT INTO t SELECT number, number*7%16 FROM numbers(16);
SELECT * FROM t WHERE a=5 ORDER BY ALL;
