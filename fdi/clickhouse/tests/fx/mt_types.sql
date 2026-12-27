-- Every plain type L reads, in a Wide part of several granules, with nulls and the ends of each range.
CREATE TABLE t (n UInt32, i8 Int8, i16 Int16, i32 Int32, i64 Int64, u8 UInt8, u16 UInt16, u32 UInt32, u64 UInt64, f32 Float32, f64 Float64, b Bool,
 d Date, d32 Date32, dt DateTime('UTC'), dt3 DateTime64(3,'UTC'), dt9 DateTime64(9,'UTC'), u UUID, un Nullable(UUID), ip IPv4, dc Decimal(9,2), e16 Enum16('x'=-300,'y'=30000))
 ENGINE=MergeTree ORDER BY n SETTINGS index_granularity=4, min_bytes_for_wide_part=0, min_rows_for_wide_part=0;
INSERT INTO t SELECT number, [-127,0,127][number%3+1], [-32767,0,32767][number%3+1], [-2147483647,0,2147483647][number%3+1],
 [-9223372036854775807,0,9223372036854775807][number%3+1], [0,1,255][number%3+1], [0,1,65535][number%3+1], [0,1,4294967295][number%3+1],
 [0,1,9223372036854775806][number%3+1], [-1.5,nan,3.25][number%3+1], [0.1,nan,-inf][number%3+1], number%2,
 toDate('2024-02-28')+number, toDate32('1901-01-01')+number*10000, toDateTime('2024-02-28 23:59:59','UTC')+number,
 toDateTime64('1969-12-31 23:59:58.123',3,'UTC')+number, toDateTime64('2024-02-28 23:59:59.123456789',9,'UTC')+number,
 toUUID('00112233-4455-6677-8899-aabbccddeeff'), if(number%2=0,NULL,toUUID('12345678-9abc-def0-1234-56789abcdef0')),
 toIPv4(['0.0.0.1','10.1.2.3','255.255.255.255'][number%3+1]), number-2.25, [-300,30000][number%2+1] FROM numbers(14);
SELECT * FROM t ORDER BY n;
