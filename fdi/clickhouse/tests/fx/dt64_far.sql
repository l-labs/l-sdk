-- DateTime64 up to the last day of L's timestamp, and values outside L's types that only a null covers.
CREATE TABLE s ENGINE=Memory AS SELECT number AS n,
 toDateTime64(['1900-01-01 00:00:00','2262-04-11 23:47:17','2292-04-10 23:47:16'][number%3+1],0,'UTC') AS t0,
 toDateTime64(['1900-01-01 00:00:00.001','2262-04-12 00:00:00.999','2292-04-10 23:47:16.854'][number%3+1],3,'UTC') AS t3,
 toDateTime64(['1900-01-01 00:00:00.000001','2280-02-29 12:00:00.5','2292-04-10 23:47:16.854775'][number%3+1],6,'UTC') AS t6,
 nullIf(toDateTime64(['2024-02-29 01:02:03.004','2299-12-31 23:59:59.999'][number%2+1],3,'UTC'),toDateTime64('2299-12-31 23:59:59.999',3,'UTC')) AS tn,
 nullIf([1,18446744073709551615][number%2+1],18446744073709551615) AS un
 FROM numbers(6);
SELECT * FROM s ORDER BY n INTO OUTFILE 't.native' FORMAT Native;
SELECT * FROM s ORDER BY n;
