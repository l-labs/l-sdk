-- count i sees only the rows a DELETE kept.
-- q: select c:count i from t
CREATE TABLE t (a Int32, b Int32) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, number FROM numbers(10);
DELETE FROM t WHERE a%3=0;
SELECT count() AS c FROM t;
