-- A Native file in an lz4 frame, two blocks.
SELECT toInt32(number) AS n, if(number%4=1,NULL,concat('row ',toString(number%7))) AS s FROM numbers(300) INTO OUTFILE 't.native.lz4' COMPRESSION 'lz4' FORMAT Native SETTINGS max_block_size=200;
SELECT toInt32(number) AS n, if(number%4=1,NULL,concat('row ',toString(number%7))) AS s FROM numbers(300) ORDER BY n;
