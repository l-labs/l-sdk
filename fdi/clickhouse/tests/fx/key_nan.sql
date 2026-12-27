-- NaN sorts after every number.
-- q: select from t where k>=1.5,k<0w
CREATE TABLE t (k Float64, v Int32) ENGINE=MergeTree ORDER BY k SETTINGS index_granularity=2;
INSERT INTO t SELECT [nan,inf,-inf,0.,-0.,1.5,-1.5,3e300][number%8+1], number FROM numbers(16);
SELECT * FROM t WHERE k>=1.5 AND k<inf ORDER BY ALL;
