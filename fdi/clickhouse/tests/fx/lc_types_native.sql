-- LowCardinality over types that are not String, in a Native file of two blocks.
SET allow_suspicious_low_cardinality_types=1;
CREATE TABLE s (a Int32, i LowCardinality(Int32), j LowCardinality(Nullable(Int64)), f LowCardinality(FixedString(4)), g LowCardinality(Nullable(FixedString(4))),
 d LowCardinality(Date), t LowCardinality(DateTime), r LowCardinality(Float64), u LowCardinality(UInt8)) ENGINE=Memory;
INSERT INTO s SELECT number, number%3*1000, if(number%4=0,NULL,number%3), toString(number%5), if(number%4=1,NULL,toString(number%3)),
 toDate('2024-02-28')+number%3, toDateTime('2024-02-28 23:59:59','UTC')+number%2, [0,0.1,-2.5][number%3+1], number%2*255 FROM numbers(18);
SET max_block_size=10;
SELECT * FROM s ORDER BY a INTO OUTFILE 't.native' FORMAT Native;
SELECT * FROM s ORDER BY a;
