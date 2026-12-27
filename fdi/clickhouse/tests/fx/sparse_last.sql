-- Compact, sparse columns: a stored value in the last row of a granule, of two in a row, and of the part.
CREATE TABLE t (a Int32, z Float64, s String, i Int64, n Float64, c String) ENGINE=MergeTree ORDER BY a SETTINGS index_granularity=4;
INSERT INTO t SELECT number, if(number=19,2.5,0), if(number=39,'hit',''), if(number IN (23,24),number,0), if(number=79,-1.5,0), if(number IN (3,79),'end','') FROM numbers(80);
SELECT * FROM t ORDER BY a;
