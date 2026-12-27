-- One part with a DELETE and one written after it.
CREATE TABLE t (a Int32, s String, n Nullable(Int32)) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4;
INSERT INTO t SELECT number, toString(number), number FROM numbers(6);
DELETE FROM t WHERE a<3;
INSERT INTO t SELECT number+6, toString(number), NULL FROM numbers(5);
SELECT * FROM t ORDER BY a;
