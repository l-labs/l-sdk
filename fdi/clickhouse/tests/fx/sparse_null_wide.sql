-- Sparse nullable columns: the rows that are absent are the nulls.
-- only: 27.1.1.1439
CREATE TABLE t (a Int32, n Nullable(Int64), s Nullable(String), f Nullable(FixedString(3)), d Nullable(Date)) ENGINE=MergeTree ORDER BY a
 SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0, nullable_serialization_version='allow_sparse', ratio_of_defaults_for_sparse_serialization=0.5;
INSERT INTO t SELECT number, if(number%7=3,number,NULL), if(number%6=2,toString(number),NULL), if(number=5,'abc',NULL), if(number=0,toDate(0),NULL) FROM numbers(22);
SELECT * FROM t ORDER BY a;
