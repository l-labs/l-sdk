-- Sparse columns whose names the server escapes in its text files, and enum names with a tab and a newline.
CREATE TABLE t (a Int32, `a/b` Int64, `P/E` Float64, `c"d` Int64, `e\\f` Int64, `x}y` String, `t\tb` Int64, `q'r` Int64, en Enum8('a\tb'=1,'n\nl'=3,'q\'r'=4))
 ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=16;
INSERT INTO t SELECT number, if(number=5,77,0), if(number=6,2.5,0), if(number=7,78,0), if(number=8,79,0), if(number=9,'hit',''), if(number=10,80,0),
 if(number=11,81,0), [1,3,4][number%3+1] FROM numbers(100);
SELECT * FROM t ORDER BY a;
