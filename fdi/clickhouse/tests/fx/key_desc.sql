-- A descending key: the first entry of a granule is its largest.
-- only: 25.3.6.56 27.1.1.1439
-- q: select from t where a=5
CREATE TABLE t (a Int32, b Int32) ENGINE=MergeTree ORDER BY (a DESC) SETTINGS index_granularity=2, allow_experimental_reverse_key=1;
INSERT INTO t SELECT number, number*7%16 FROM numbers(16);
SELECT * FROM t WHERE a=5 ORDER BY ALL;
