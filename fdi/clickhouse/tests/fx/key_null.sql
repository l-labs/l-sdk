-- A nullable column in the key.
-- q: select from t where n=6
CREATE TABLE t (k Int32, n Nullable(Int32)) ENGINE=MergeTree ORDER BY (k, n) SETTINGS index_granularity=2, allow_nullable_key=1;
INSERT INTO t SELECT intDiv(number,3), number%3?NULL:number FROM numbers(16);
SELECT * FROM t WHERE n=6 ORDER BY ALL;
