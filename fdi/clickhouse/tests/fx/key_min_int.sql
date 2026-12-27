-- The least Int64 in an integer key is L's null.
-- q: update k:0N from select from t where k>=-0W
CREATE TABLE t (k Int64, v Int32) ENGINE=MergeTree ORDER BY k SETTINGS index_granularity=2;
INSERT INTO t SELECT [-9223372036854775808,-5,3,7][number+1], number+1 FROM numbers(4);
SELECT NULL::Nullable(Int64) AS k, v FROM t WHERE v>1 ORDER BY v;
