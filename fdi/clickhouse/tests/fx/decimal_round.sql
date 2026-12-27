-- A decimal of more digits than a float holds is read as the nearest float, not one unit beside it.
CREATE TABLE s ENGINE=Memory AS SELECT number AS n, toDecimal128(toInt64(number)*1234577-9999999,10)/7 AS a,
 CAST(toDecimal64(toInt64(number)*98765432109-499999999999,6)/7 AS Decimal(18,6)) AS b, toDecimal32(number,2)/3 AS c,
 toDecimal128('123456789012345678901234567.8901234567',10)*(if(number%2=0,1,-1)) AS d FROM numbers(40);
SELECT * FROM s ORDER BY n INTO OUTFILE 't.native' FORMAT Native;
SELECT n, a, b, c, d FROM s ORDER BY n;
