-- L's timestamp ends in 2292 and the server's in 2299: an error, never a null.
-- err: *DateTime64(3) 10413791999999 is outside 1707.09.22 to 2292.04.10*
SELECT number AS n, toDateTime64(['2024-02-29 00:00:00','2299-12-31 23:59:59.999'][number+1],3,'UTC') AS t FROM numbers(2) INTO OUTFILE 't.native' FORMAT Native;
SELECT number AS n, toDateTime64(['2024-02-29 00:00:00','2299-12-31 23:59:59.999'][number+1],3,'UTC') AS t FROM numbers(2) ORDER BY n;
