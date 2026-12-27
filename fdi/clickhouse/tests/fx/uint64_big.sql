-- L has no type for an unsigned value of 2^63 or more: an error, never a negative number.
-- err: *UInt64 9223372036854775808 overflows*
SELECT 9223372036854775807+number AS u FROM numbers(2) INTO OUTFILE 't.native' FORMAT Native;
SELECT 9223372036854775807+number AS u FROM numbers(2) ORDER BY u;
