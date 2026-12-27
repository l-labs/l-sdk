-- A Native file in the server's own compressed blocks, each with a checksum over more than 144 bytes.
-- pack: --none --block-size 700
SELECT number AS n, concat('row ',toString(number*number)) AS s FROM numbers(120) INTO OUTFILE 't.native' FORMAT Native;
SELECT number AS n, concat('row ',toString(number*number)) AS s FROM numbers(120) ORDER BY n;
