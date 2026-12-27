-- One Native file of every plain type L reads, with nulls and the ends of each range.
CREATE TABLE s ENGINE=Memory AS SELECT number AS n,
 CAST([-127,0,127][number%3+1] AS Int8) AS i8, CAST([-32767,0,32767][number%3+1] AS Int16) AS i16,
 CAST([-2147483647,0,2147483647][number%3+1] AS Int32) AS i32, CAST([-9223372036854775807,0,9223372036854775807][number%3+1] AS Int64) AS i64,
 CAST([0,1,255][number%3+1] AS UInt8) AS u8, CAST([0,1,65535][number%3+1] AS UInt16) AS u16,
 CAST([0,1,4294967295][number%3+1] AS UInt32) AS u32, CAST([0,1,9223372036854775806][number%3+1] AS UInt64) AS u64,
 toFloat32([-1.5,nan,3.25][number%3+1]) AS f32, [0.1,nan,-inf][number%3+1] AS f64, toBool(number%2) AS b,
 toDate('2024-02-28')+number AS d, toDate32('1901-01-01')+number*25000 AS d32,
 toDateTime('2024-02-28 23:59:59','UTC')+number AS dt, toDateTime64('1969-12-31 23:59:58.123',3,'UTC')+number AS dt3,
 toDateTime64('2024-02-28 23:59:59.123456789',9,'UTC')+number AS dt9,
 ['','plain','tab\there\nand a line'][number%3+1] AS s, toFixedString(['','ab','abcde'][number%3+1],5) AS fs,
 toUUID(['00112233-4455-6677-8899-aabbccddeeff','ffffffff-0000-0000-0000-000000000001','12345678-9abc-def0-1234-56789abcdef0'][number%3+1]) AS u,
 toIPv4(['0.0.0.1','10.1.2.3','255.255.255.255'][number%3+1]) AS ip, toDecimal32(number-2.25,2) AS dc,
 CAST(['a','b\'c'][number%2+1] AS Enum8('a'=-128,'b\'c'=127)) AS e8, CAST(['x','y'][number%2+1] AS Enum16('x'=-300,'y'=30000)) AS e16,
 if(number=1,NULL,toInt32(number)) AS ni, if(number=2,NULL,toString(number)) AS ns
 FROM numbers(6);
SELECT * FROM s ORDER BY n INTO OUTFILE 't.native' FORMAT Native;
SELECT * FROM s ORDER BY n;
