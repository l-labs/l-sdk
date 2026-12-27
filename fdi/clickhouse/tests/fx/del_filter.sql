-- A key filter over a masked part: the first and last key of a granule are deleted rows.
-- q: select from t where a within 3 9
CREATE TABLE t (a Int32, s String) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, toString(number) FROM numbers(16);
DELETE FROM t WHERE a IN (4,7,8);
SELECT * FROM t WHERE a BETWEEN 3 AND 9 ORDER BY a;
