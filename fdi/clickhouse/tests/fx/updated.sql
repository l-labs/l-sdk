-- An UPDATE that wrote a patch part: the values in the other parts are old.
-- only: 27.1.1.1439
-- err: *nyi*
SET allow_experimental_lightweight_update=1;
CREATE TABLE t (a Int32, b Int32) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, enable_block_number_column=1, enable_block_offset_column=1;
INSERT INTO t SELECT number, number FROM numbers(5);
UPDATE t SET b=100 WHERE a=2;
SELECT * FROM t ORDER BY a;
