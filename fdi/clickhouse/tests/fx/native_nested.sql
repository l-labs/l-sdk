-- Columns L has no type for stop .ch.read by name; .ch.raw.read finds the others behind them (test_ch_mergetree.q).
-- err: ar: nyi: clickhouse type Array(UInt8)*
SELECT number::Int32 a, range(number%4)::Array(UInt8) ar, map('k',number) m, (number,'x') tu, tuple() te, [[number%3],[]] n,
  if(number%2=0,[NULL],[1])::Array(Nullable(Int8)) q, if(number<5,[],[toString(number),''])::Array(LowCardinality(String)) lc,
  [(toString(number)::LowCardinality(Nullable(String)),[number])] deep, toIPv6('::1') ip, number::Int256 i, number::UInt128 ui,
  number::Decimal(60,2) d, NULL nn, (1.5,2.5)::Point pt, [[(1.,2.),(3.,4.)]]::Polygon pg, toIntervalDay(number) iv,
  toIPv6('::2')::LowCardinality(IPv6) li, []::Array(LowCardinality(String)) e0, toString(number) s, number b
FROM numbers(20) INTO OUTFILE 't.native' FORMAT Native SETTINGS max_block_size=6, allow_suspicious_low_cardinality_types=1;
SELECT number::Int32 a FROM numbers(20) ORDER BY a;
