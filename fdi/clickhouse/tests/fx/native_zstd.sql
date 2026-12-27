-- A Native file in a zstd frame, two blocks.
SELECT toInt32(number) AS n, if(number%4=1,NULL,concat('row ',toString(number%7))) AS s FROM numbers(300) INTO OUTFILE 't.native.zst' COMPRESSION 'zstd' FORMAT Native SETTINGS max_block_size=200;
SELECT toInt32(number) AS n, if(number%4=1,NULL,concat('row ',toString(number%7))) AS s FROM numbers(300) ORDER BY n;
