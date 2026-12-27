-- A Wide part whose first columns have no file of their name: the granules are counted in another column's marks.
-- only: 24.8.14.39 25.3.6.56
-- err: j: nyi: clickhouse type JSON*
SET allow_experimental_json_type=1;
CREATE TABLE t (j JSON, e Tuple(), a Int32, b String) ENGINE=MergeTree ORDER BY a
  SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0, index_granularity=4;
INSERT INTO t (j,a,b) SELECT '{"k":1}', number, toString(number) FROM numbers(10);
SELECT a, b FROM t ORDER BY a;
