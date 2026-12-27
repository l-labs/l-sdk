-- Rows a sparse Enum column leaves out hold the code 0, whatever its name and place in the list. Wide.
CREATE TABLE t (a Int32, x Enum8('neg'=-5,'zero'=0,'one'=1), y Enum8('one'=1,'neg'=-5), w Enum16('neg'=-300,'null''s'=0),
  u UInt64, f FixedString(4)) ENGINE=MergeTree ORDER BY a
  SETTINGS min_bytes_for_wide_part=0, min_rows_for_wide_part=0, index_granularity=16;
INSERT INTO t SELECT number, if(number=3,'one','zero'), if(number=3,'one','neg'), if(number=4,'neg','null\'s'),
  if(number=5,7,0), if(number=6,'ab','') FROM numbers(100);
SELECT * FROM t ORDER BY a;
