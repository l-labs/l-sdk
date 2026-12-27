ATTACH TABLE _ UUID 'b16db92e-1a45-40c4-a17b-0f64d34f8b24'
(
    `a` Int32,
    `s` String,
    `ns` Nullable(String),
    `n` Nullable(Int64),
    `z` Float64,
    `zs` String,
    `d` Date,
    `e` Enum8('x' = 1, 'y' = 2),
    `f` FixedString(3),
    `l` LowCardinality(String),
    `ln` LowCardinality(Nullable(String))
)
ENGINE = MergeTree
ORDER BY a
SETTINGS index_granularity = 4
