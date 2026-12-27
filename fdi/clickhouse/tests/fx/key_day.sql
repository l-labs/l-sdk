-- A day function of a DateTime is four bytes in the index.
-- q: select from t where k=21
CREATE TABLE t (t DateTime, k Int32) ENGINE=MergeTree ORDER BY (toStartOfDay(t), k) SETTINGS index_granularity=2;
INSERT INTO t SELECT toDateTime('2023-05-05 05:05:05'), number*3 FROM numbers(16);
SELECT * FROM t WHERE k=21 ORDER BY ALL;
