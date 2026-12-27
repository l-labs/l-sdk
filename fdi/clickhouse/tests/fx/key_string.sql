-- A string before another key column: each index entry has its own length.
-- q: select from t where id=1
CREATE TABLE t (id UInt32, s String, v Int32) ENGINE=MergeTree ORDER BY (id, s) SETTINGS index_granularity=2;
INSERT INTO t SELECT number<8?1:toUInt32(1073741825+intDiv(number,3)), repeat('x',(number*37)%200), number FROM numbers(16);
SELECT * FROM t WHERE id=1 ORDER BY ALL;
