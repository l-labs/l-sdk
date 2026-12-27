-- A Native file with no rows still has a block of names and types, and a dictionary column adds nothing to it.
-- only: 27.1.1.1439
-- rows: 0
SELECT toInt32(number) AS n, toLowCardinality(toString(number)) AS l, toString(number) AS s, toNullable(number) AS m FROM numbers(0) INTO OUTFILE 't.native' FORMAT Native;
SELECT toInt32(number) AS n, toLowCardinality(toString(number)) AS l, toString(number) AS s, toNullable(number) AS m FROM numbers(0) ORDER BY n;
