-- A column added after the first part was written.
CREATE TABLE t (a Int32, b Int32) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4;
INSERT INTO t SELECT number, number*2 FROM numbers(5);
ALTER TABLE t ADD COLUMN c Int32, ADD COLUMN s String AFTER a, ADD COLUMN n Nullable(Float64);
INSERT INTO t SELECT number+5, toString(number), number, 7, number/4 FROM numbers(6);
SELECT * FROM t ORDER BY a;
