-- Columns of dates added after the first part was written: a Date32 that is not there is 1900-01-01, one left out of a sparse column 1970-01-01.
SET allow_suspicious_low_cardinality_types=1;
CREATE TABLE t (a Int32, s Date32) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4, ratio_of_defaults_for_sparse_serialization=0.5;
INSERT INTO t SELECT number, toDate32(if(number=7,9,0)) FROM numbers(20);
ALTER TABLE t ADD COLUMN d Date32, ADD COLUMN n Nullable(Date32), ADD COLUMN l LowCardinality(Date32), ADD COLUMN e Date, ADD COLUMN t DateTime64(3,'UTC');
INSERT INTO t (a) VALUES (20);
SELECT * FROM t ORDER BY a;
