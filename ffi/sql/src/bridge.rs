//! Zero-copy L <-> Apache Arrow bridge and L table builder over `l-native`.
//!
//! Uncompressed POD/GUID L vectors borrow L's lanes directly via `ValRef::span`
//! wrapped in `Buffer::from_custom_allocation`, pinned on L's owner thread by
//! `QueryArena`, whose drop waits for the last buffer.

use crate::probes::{self, BridgeHow, STATS};                                    // tracing, and the counters behind .sql.stat
use arrow::array::{                                                             // the kinds of Arrow column built here
  make_array, new_empty_array, Array, ArrayRef, BinaryArray, BinaryBuilder,     // arrays built from L columns
  BooleanArray, BooleanBufferBuilder, Decimal128Array, DictionaryArray,         // booleans, decimals and symbols
  FixedSizeBinaryArray, Int32Array, ListArray, PrimitiveArray, StringArray,     // guids, row numbers, lists, numbers and text
  StringBuilder, StructArray,                                                   // text that grows row by row, and structs
};                                                                              // a type that is not named here is reached through `cast`
use arrow::buffer::{                                                            // the memory under an array
  BooleanBuffer, Buffer, NullBuffer, OffsetBuffer, ScalarBuffer                 // bits, bytes, nulls, starts of lists, numbers
};                                                                              // most of them only wrap memory that something else owns
use arrow::compute::{cast_with_options, CastOptions};                           // see `cast`
use arrow::error::ArrowError;                                                   // what a cast fails with
use arrow::datatypes::{                                                         // the names of Arrow's types
  ArrowPrimitiveType, DataType, Date32Type, DurationNanosecondType, Field,      // plain numbers, any type, dates, spans, one column
  Fields, Float32Type, Float64Type, FieldRef, Int16Type, Int32Type, Int64Type,  // columns of a struct, floats, signed integers
  Int8Type, IntervalMonthDayNanoType, IntervalUnit, SchemaRef,                  // the smallest integer, intervals, a list of columns
  Time64NanosecondType, TimeUnit, TimestampMicrosecondType,                     // SQL TIME, and points in time by their unit
  TimestampMillisecondType, TimestampNanosecondType, TimestampSecondType,       // the other units of a timestamp
  UInt16Type,                                                                   // unsigned, two bytes
  UInt32Type, UInt64Type, UInt8Type,                                            // unsigned, four, eight and one bytes
};                                                                              // every other type is spelled `DataType::...`
use arrow::record_batch::RecordBatch;                                           // some rows of a table, column by column
use datafusion::common::config::ConfigOptions;                                  // what a planner rule is handed
use datafusion::common::metadata::FieldMetadata;                                // the notes of a renamed column
use datafusion::common::tree_node::{Transformed, TransformedResult, TreeNode};  // plan and expression walks
use datafusion::common::{                                                       // what every part of the planner shares
  exec_err, Column, DFSchema, Result as DfResult, ScalarValue                   // errors, names, schemas and constants
};                                                                              // exec_err makes an error that a query reports while it runs
use datafusion::datasource::cte_worktable::CteWorkTable;                        // the rows a recursive query has made so far
use datafusion::datasource::source_as_provider;                                 // the table behind a scan
use datafusion::logical_expr::expr::ScalarFunction;                             // a call of one function
use datafusion::logical_expr::expr_rewriter::NamePreserver;                     // keeps output names over a rewrite
use datafusion::logical_expr::utils::merge_schema;                              // what a plan node can see
use datafusion::logical_expr::{                                                 // the parts of a plan
  create_udf, lit, Cast, ColumnarValue, Expr, ExprSchemable, LogicalPlan,       // functions, constants, casts and expressions
  Projection, RecursiveQuery, TableScan, TryCast, Union, Volatility             // the nodes that are rebuilt here
};                                                                              // all other nodes keep their shape
use datafusion::optimizer::AnalyzerRule;                                        // the kind of planner rule `Finite` is
use l::sys::*;                                                                  // L's type and flag constants, such as L_SYM
use l::{                                                                        // L's values, seen from Rust
  Attr, Bool, Build, Char, Conn, Ctx, Date, Datetime, EnumCode, Error, Guid,    // attributes, the connection and lane types
  Minute, Month, Second, Status, Sym, Time, Timespan, Timestamp, Val, ValRef,   // more lane types; a value owned or lent
};                                                                              // Val frees its value when it is dropped, ValRef does not
use std::any::Any;                                                              // to tell one table provider from another
use std::cell::Cell;                                                            // a mark set during a walk
use std::collections::{HashMap, HashSet};                                       // the notes of a column, and names seen before
use std::ops::Range;                                                            // the rows of a grain
use std::ptr::NonNull;                                                          // the address of lanes that L lends
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};            // what the threads share
use std::sync::{Arc, LazyLock, Mutex};                                          // shared arrays, a table made once, and what the threads found

pub const DAY2000: i32 = 10_957;                                                // days from 1970-01-01, where SQL counts, to 2000-01-01, where L does
pub const NS2000: i64 = 946_684_800_000_000_000;                                // the same distance in nanoseconds
pub const NF64: f64 = f64::from_bits(0xfff8_0000_0000_0000);                    // L's null float, a NaN
pub const NF32: f32 = f32::from_bits(0xffc0_0000);                              // L's null real, a NaN of 32 bits
const PARALLEL_GRAIN: usize = 65_536;                                           // rows a thread looks at in one go
const PARALLEL_MAT_THRESHOLD: usize = 65_536;                                   // rows from which L's threads write a symbol column

/// Cast an array; a value that does not fit is an error, never a null.
pub fn cast(a: &dyn Array, to: &DataType)                                       // the only cast of this file; the functions use it too
  -> Result<ArrayRef, ArrowError> {                                             // the kernel says what did not fit
  cast_with_options(a, to, &CastOptions { safe: false, ..Default::default() })  // `safe` would mean null
}                                                                               // a value that fits may still lose digits, as a float for a decimal does

/// Marker allocation token keeping zero-copy Arrow buffers tied to `QueryArena`.
pub struct PinAlloc;                                                            // it holds nothing: only the count of its owners matters

/// Owner-thread arena holding L handles backing zero-copy Arrow buffers.
pub struct QueryArena<'ctx> {                                                   // lives as long as the query
  pinned: Vec<Val<'ctx>>,                                                       // the L columns that Arrow reads in place
  token: Arc<PinAlloc>,                                                         // one more owner for each buffer still in use
}                                                                               // without a column to hold, it only counts

/// The pins end only after the last Arrow buffer over them. A query that fails, meets its LIMIT, is stopped or
/// panics leaves workers in the middle of a batch; each lets go of its columns when that batch ends.
impl Drop for QueryArena<'_> {                                                  // runs when the query is over, also after an error
  fn drop(&mut self) {                                                          // `pinned` drops after this returns
    while Arc::get_mut(&mut self.token).is_none() {                             // a buffer lives; the last look also orders the reads before the unpin
      std::thread::sleep(std::time::Duration::from_micros(20));                 // a batch takes far longer than this
    }                                                                           // no buffer is left
  }                                                                             // now L may have its columns back
}                                                                               // dropping an arena blocks L's owner thread until the workers let go

impl<'ctx> QueryArena<'ctx> {                                                   // how a query keeps its columns alive
  pub fn new() -> Self {                                                        // one arena for each query
    Self {                                                                      // empty at first
      pinned: Vec::new(),                                                       // no column is held yet
      token: Arc::new(PinAlloc),                                                // the arena is its first owner
    }                                                                           // dropped at once, it waits for nobody
  }                                                                             // its drop is the wait above

  pub fn pin(&mut self, val: Val<'ctx>) -> ValRef<'ctx> {                       // hold a value until the query ends
    let idx = self.pinned.len();                                                // where it goes in the list
    self.pinned.push(val);                                                      // the arena owns it from now on
    // SAFETY: `Val` is an opaque integer handle pinned until `QueryArena` drops, which waits for every borrower.
    unsafe {                                                                    // the compiler cannot see that the value stays in the list
      std::mem::transmute::<ValRef<'_>, ValRef<'ctx>>(self.pinned[idx].as_ref())// lent for the whole query
    }                                                                           // the compiler takes it for the arena's own lifetime
  }                                                                             // the loan ends when the arena drops, not before

  pub fn token(&self) -> Arc<PinAlloc> {                                        // what a borrowing buffer has to hold
    Arc::clone(&self.token)                                                     // one more owner to wait for
  }                                                                             // the clone keeps the arena waiting until it is dropped
}                                                                               // nothing takes a single pin back

/// Map an L `(kind, type, list_elem_type)` triple to its Apache Arrow `DataType`.
pub fn l_type_to_arrow(                                                         // the SQL side of an L column
  l_kind: u32, l_type: u32, elem_l_type: Option<u32>                            // atom, vector or list; its type; the type in each item
) -> DataType {                                                                 // the type a query sees
  if l_kind == L_LIST {                                                         // each row holds a vector
    return match elem_l_type {                                                  // so the type of its items decides
      Some(L_BYTE) => DataType::Binary,                                         // byte vectors are BYTEA
      Some(et) if et != L_CHAR => DataType::List(Arc::new(Field::new(           // vectors of any other type are an ARRAY
        "item",                                                                 // Arrow's usual name for the items
        l_type_to_arrow(L_VECTOR, et, None),                                    // typed as a column of that type would be
        true,                                                                   // an item may be null
      ))),                                                                      // a null inside a row survives, unlike a null row
      _ => DataType::Utf8,                                                      // char vectors are text; so is a list of unknown items
    };                                                                          // of unknown items only text is accepted when the rows are read
  }                                                                             // atoms and vectors are left
  match l_type {                                                                // one value in each row
    L_BOOL => DataType::Boolean,                                                // a byte in L, a bit in Arrow
    L_GUID => DataType::FixedSizeBinary(16),                                    // a UUID is 16 bytes
    L_BYTE => DataType::UInt8,                                                  // L's byte has no sign
    L_I16 => DataType::Int16,                                                   // a short is SMALLINT
    L_I32 => DataType::Int32,                                                   // an int is INTEGER
    L_I64 => DataType::Int64,                                                   // a long is BIGINT
    L_F32 => DataType::Float32,                                                 // a real has 32 bits in both
    L_F64 => DataType::Float64,                                                 // a float is DOUBLE PRECISION
    L_CHAR => DataType::Utf8,                                                   // a char is a text of one character
    L_SYM | L_ENUM => DataType::Dictionary(                                     // each distinct text is held once
      Box::new(DataType::Int32), Box::new(DataType::Utf8)),                     // a row holds the number of its text
    L_TIMESTAMP | L_DATETIME =>                                                 // both are points in time
      DataType::Timestamp(TimeUnit::Nanosecond, None),                          // in nanoseconds, without a time zone
    L_DATE | L_MONTH => DataType::Date32,                                       // a month is the date of its first day
    L_TIMESPAN => DataType::Duration(TimeUnit::Nanosecond),                     // a timespan is a length of time, not a time of day
    L_MINUTE | L_SECOND | L_TIME => DataType::Time64(TimeUnit::Nanosecond),     // one SQL TIME: columns and literals compare
    _ => DataType::Utf8,                                                        // no other type becomes a column; the bridge refuses it by name
  }                                                                             // a type without a form is no error here: the query may not read that column
}                                                                               // l_col_to_arrow makes arrays of exactly these types

/// Map a q `meta` type char (`"b"`, `"j"`, `"s"`, `"C"`, `"J"`, etc.) to `(kind, type, elem)`.
pub fn meta_char_to_l_type(                                                     // reads the type letters that L reports for a table
  ch: u8                                                                        // one letter
) -> (u32, u32, Option<u32>) {                                                  // vector or list, its type, the type in each item
  if ch.is_ascii_uppercase() {                                                  // a capital: each row holds a vector
    let lower = ch.to_ascii_lowercase();                                        // the letter of the items
    let (_, et, _) = meta_char_to_l_type(lower);                                // what one item is
    return (L_LIST, L_ANY, Some(et));                                           // a list of such vectors
  }                                                                             // a small letter is left
  let t = match ch {                                                            // one value in each row, by its letter
    b'b' => L_BOOL,                                                             // boolean
    b'g' => L_GUID,                                                             // 16 bytes, shown as a UUID
    b'x' => L_BYTE,                                                             // 0 to 255, no null
    b'h' => L_I16,                                                              // short, 16 bits
    b'i' => L_I32,                                                              // int, 32 bits
    b'j' => L_I64,                                                              // long, 64 bits
    b'e' => L_F32,                                                              // real, a float of 32 bits
    b'f' => L_F64,                                                              // float, of 64 bits
    b'c' => L_CHAR,                                                             // a single character
    b's' => L_SYM,                                                              // symbol; L gives an enumeration the same letter
    b'p' => L_TIMESTAMP,                                                        // nanoseconds since 2000
    b'm' => L_MONTH,                                                            // months since 2000
    b'd' => L_DATE,                                                             // days since 2000
    b'z' => L_DATETIME,                                                         // days since 2000, with a fraction
    b'n' => L_TIMESPAN,                                                         // a length of time in nanoseconds
    b'u' => L_MINUTE,                                                           // a time in minutes
    b'v' => L_SECOND,                                                           // a time in seconds
    b't' => L_TIME,                                                             // a time in milliseconds
    _ => return (L_LIST, L_ANY, None),                                          // blank: a list whose items say nothing, as in an empty table
  };                                                                            // the list case has returned already
  (L_VECTOR, t, None)                                                           // a plain column of that type
}                                                                               // letters L does not use count as a list too

/// Map `(l_kind, l_type, elem_l_type)` back to its canonical q `meta` type char.
pub fn l_type_to_meta_char(                                                     // the reverse of meta_char_to_l_type
  l_kind: u32, l_type: u32, elem_l_type: Option<u32>                            // atom, vector or list; its type; the type in each item
) -> u8 {                                                                       // one letter
  if l_kind == L_LIST {                                                         // a vector in each row
    return elem_l_type                                                          // named after its items
      .map(|et| l_type_to_meta_char(L_VECTOR, et, None)                         // the letter of such a column
        .to_ascii_uppercase())                                                  // as a capital, because each row has many
      .unwrap_or(b' ');                                                         // a blank when the items say nothing
  }                                                                             // from here on there is one value per row
  match l_type {                                                                // a single value in each row
    L_BOOL => b'b',                                                             // for boolean
    L_GUID => b'g',                                                             // the g comes from its name, as b does
    L_BYTE => b'x',                                                             // x as in hexadecimal, which is how L prints one
    L_I16 => b'h',                                                              // h as in half of an int
    L_I32 => b'i',                                                              // the default of SQL's INTEGER
    L_I64 => b'j',                                                              // the letter L uses for its default integer
    L_F32 => b'e',                                                              // e as in the E of an exponent
    L_F64 => b'f',                                                              // f stands for the 64-bit float, never for the real
    L_CHAR => b'c',                                                             // one character; a string column is a capital C
    L_SYM | L_ENUM => b's',                                                     // an enumeration stands for its symbols
    L_TIMESTAMP => b'p',                                                        // p as in point in time
    L_MONTH => b'm',                                                            // m is the month, minutes are u
    L_DATE => b'd',                                                             // the day alone
    L_DATETIME => b'z',                                                         // z is the older type of an instant, p the exact one
    L_TIMESPAN => b'n',                                                         // n as in nanoseconds
    L_MINUTE => b'u',                                                           // u, because m was taken
    L_SECOND => b'v',                                                           // v follows u, as seconds follow minutes
    L_TIME => b't',                                                             // milliseconds of the day
    _ => b' ',                                                                  // a type that no column has
  }                                                                             // the same letters as `meta` gives
}                                                                               // a list of lists has no letter of its own

/// Human-readable SQL type name for `.sql.meta` and `DESCRIBE`.
pub fn arrow_to_sql_type_name(dt: &DataType) -> &'static str {                  // the name a user reads
  match dt {                                                                    // by the type the planner sees
    DataType::Boolean => "BOOLEAN",                                             // true or false, never null in L
    DataType::UInt8 => "TINYINT UNSIGNED",                                      // 0 to 255
    DataType::Int8 => "TINYINT",                                                // -128 to 127; only a query can make one
    DataType::Int16 => "SMALLINT",                                              // 16 bits with a sign
    DataType::UInt16 => "SMALLINT UNSIGNED",                                    // 0 to 65,535; stored in L as an int
    DataType::Int32 => "INTEGER",                                               // 32 bits with a sign
    DataType::UInt32 => "INTEGER UNSIGNED",                                     // up to 4,294,967,295; stored in L as a long
    DataType::Int64 => "BIGINT",                                                // 64 bits with a sign
    DataType::UInt64 => "BIGINT UNSIGNED",                                      // stored as a long, so 2^63 and more is refused
    DataType::Float16 | DataType::Float32 => "REAL",                            // L has no 16-bit float, so that one is stored as a real
    DataType::Float64 | DataType::Decimal128(_, _)                              // floats, and decimals of up to 38 digits
    | DataType::Decimal256(_, _) => "DOUBLE",                                   // L keeps every decimal as a float
    DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View                   // text in each of Arrow's layouts
    | DataType::Dictionary(_, _) => {                                           // symbols: each distinct text once
      "VARCHAR"                                                                 // one SQL name for all of them
    }                                                                           // the layout is no business of the user
    DataType::FixedSizeBinary(16) => "UUID",                                    // a guid of L
    DataType::Binary                                                            // bytes with an own length in each row
    | DataType::LargeBinary                                                     // the same with 64-bit offsets
    | DataType::BinaryView                                                      // the same as views into shared memory
    | DataType::FixedSizeBinary(_) => "BYTEA",                                  // any fixed length but 16
    DataType::Date32 | DataType::Date64 => "DATE",                              // whole days
    DataType::Timestamp(_, _) => "TIMESTAMP",                                   // of any precision
    DataType::Time32(_) | DataType::Time64(_) => "TIME",                        // a time of day
    DataType::Duration(_) | DataType::Interval(_) => "INTERVAL",                // a length of time
    DataType::List(_) | DataType::LargeList(_)                                  // as many items as each row wants
    | DataType::FixedSizeList(_, _) => "ARRAY",                                 // or the same number in every row
    DataType::Struct(_) => "STRUCT",                                            // named values in one column
    _ => "VARCHAR",                                                             // the result would be turned into text
  }                                                                             // a new Arrow type falls through to VARCHAR
}                                                                               // the name is for reading; no statement is built from it

/// Convert an L column handle to an Arrow `ArrayRef` and report the crossing mode.
pub fn l_col_to_arrow<'ctx>(                                                    // one column on its way from L to the query
  ctx: &'ctx Ctx,                                                               // lends L's threads and takes values apart
  conn: &mut Conn<'ctx>,                                                        // L finds the distinct symbols
  col: ValRef<'_>,                                                              // borrowed: its owner keeps it for the time of this call
  token: Arc<PinAlloc>,                                                         // a lent buffer holds it, so L keeps the column
  qid: u64,                                                                     // the query's number, for the tracer
  label: &str,                                                                  // "table.column", for messages
  elem_hint: Option<u32>,                                                       // what each row of a list holds, if that is known
) -> Result<(ArrayRef, BridgeHow), String> {                                    // the column for the query, and how it got there
  let meta = col.info().map_err(|e| format!("bridge {label}: {e}"))?;           // its type, length and flags
  let len = meta.len as usize;                                                  // one for each row
  let no_nulls = meta.no_nulls();                                               // L may know that none is null; if not, they are looked for
  let stored = meta.flags & L_STORED != 0;                                      // L keeps it compressed
  crate::run::room(0)?;                                                         // what the columns before this one took
  let copied = if stored { BridgeHow::StoredDecode }                            // decompressed and converted in one pass
    else { BridgeHow::EpochShift };                                             // or only converted, as from 2000 to 1970

  let (arr, how): (ArrayRef, BridgeHow) = if meta.kind == L_LIST {              // the array, and how it was made
    bridge_list(ctx, conn, col, len, token, qid, label, elem_hint)?             // a vector in each row
  } else {                                                                      // one value in each row, not a vector
    match meta.r#type {                                                         // each L type has its own way
      L_BOOL => {                                                               // bytes here, bits there
        let (vals, _) = copy_lanes(ctx, col, Bool::from(false), label,          // one byte for each row
          |_| false, |b| Some(bool::from(b)))?;                                 // a boolean of L is never null
        (Arc::new(BooleanArray::from(vals)),                                    // packed, eight rows to a byte
          if stored { BridgeHow::StoredDecode }                                 // it was compressed
          else { BridgeHow::EpochShift })                                       // counted with the converted columns
      }                                                                         // no null buffer, for there are no nulls
      L_BYTE => bridge_prim::<UInt8Type, u8>(ctx, col, true, token, 0u8, label, // a byte, lent
        |_| false, |v| v)?,                                                     // 0x00 is a value, so no byte is null
      L_I16 => bridge_prim::<Int16Type, i16>(ctx, col, no_nulls, token, 0i16,   // a short, lent
        label, |v| v == i16::MIN, |v| v)?,                                      // L's null is the smallest value, -32768
      L_I32 => bridge_prim::<Int32Type, i32>(ctx, col, no_nulls, token, 0i32,   // an int, lent
        label, |v| v == i32::MIN, |v| v)?,                                      // -2^31 is null
      L_I64 => bridge_prim::<Int64Type, i64>(ctx, col, no_nulls, token, 0i64,   // a long, lent
        label, |v| v == i64::MIN, |v| v)?,                                      // -2^63 is null
      L_F32 => bridge_prim::<Float32Type, f32>(ctx, col, no_nulls, token,       // a real, lent
        0.0f32, label, f32::is_nan, |v| v)?,                                    // every NaN is null
      L_F64 => bridge_prim::<Float64Type, f64>(ctx, col, no_nulls, token,       // a float, lent
        0.0f64, label, f64::is_nan, |v| v)?,                                    // NaN is NULL here too
      L_TIMESPAN => bridge_prim::<DurationNanosecondType, Timespan>(ctx, col,   // lent: both sides count nanoseconds
        no_nulls, token, Timespan(0), label, |v| v.0 == i64::MIN, |v| v.0)?,    // the smallest is null, the rest is as it was
      L_MINUTE => bridge_map::<Minute, Time64NanosecondType>(ctx, col, copied,  // SQL has one type for a time of day
        Minute(0), label, |v| v.0 == i32::MIN, |v| widen(v.0, MIN_NS))?,        // minutes to nanoseconds
      L_SECOND => bridge_map::<Second, Time64NanosecondType>(ctx, col, copied,  // a TIME too
        Second(0), label, |v| v.0 == i32::MIN, |v| widen(v.0, SEC_NS))?,        // seconds to nanoseconds
      L_TIME => bridge_map::<Time, Time64NanosecondType>(ctx, col, copied,      // and the finest of the three
        Time(0), label, |v| v.0 == i32::MIN, |v| widen(v.0, MS_NS))?,           // milliseconds to nanoseconds
      L_DATE => bridge_map::<Date, Date32Type>(ctx, col, copied, Date(0), label,// L counts days from 2000
        |v| v.0 == i32::MIN, |v| day(v.0, DAY2000 as i64))?,                    // SQL counts them from 1970
      L_MONTH => bridge_map::<Month, Date32Type>(ctx, col, copied, Month(0),    // SQL has no month type
        label, |v| v.0 == i32::MIN, |v| month_day(v.0))?,                       // so it is the date of the month's first day
      L_TIMESTAMP => bridge_map::<Timestamp, TimestampNanosecondType>(ctx,      // nanoseconds on both sides
        col, copied, Timestamp(0), label, |v| v.0 == i64::MIN,                  // the smallest value is null
        |v| shift(v.0, NS2000))?,                                               // counted from 1970, not from 2000
      L_DATETIME => bridge_map::<Datetime, TimestampNanosecondType>(ctx, col,   // a float: days and a fraction
        copied, Datetime(0.0), label, |v| v.0.is_nan(), |v| z_ns(v.0))?,        // NaN is null; the rest in nanoseconds
      L_GUID => bridge_guid(ctx, col, no_nulls, token, label)?,                 // sixteen bytes
      L_CHAR => {                                                               // one character in each row
        let (vals, _) = copy_lanes(ctx, col, Char(0), label, |_| false,         // no char counts as null, a blank neither
          |c| Some(c.0))?;                                                      // the byte of each
        let mut sb = StringBuilder::with_capacity(len, len);                    // each text is one byte long
        for c in vals {                                                         // every row, in order
          sb.append_value(utf8(&[c], label)?);                                  // one character of text
        }                                                                       // in the end one text for each row
        let how = if stored {                                                   // which counter it goes to
          BridgeHow::StoredDecode                                               // L had it compressed
        } else {                                                                // it was plain in L
          BridgeHow::DictOrString                                               // but became text
        };                                                                      // for .sql.stat, which counts columns by the way they crossed
        (Arc::new(sb.finish()), how)                                            // a text column
      }                                                                         // its nulls are lost: L itself cannot tell them from blanks
      L_SYM | L_ENUM => {                                                       // a dictionary of text
        let is_enum = meta.r#type == L_ENUM;                                    // its domain is a dictionary already
        let code = if is_enum { "0#" } else { "{u:distinct x;(u;u?x)}" };       // L finds the symbols, and each row's place among them
        let d = crate::catalog::run(conn, code, &[col])                         // stopped and limited as any call of L
          .map_err(|e| format!("bridge {label}: {e}"))?;                        // the error names the column
        let how = if stored { BridgeHow::StoredDecode }                         // counted as decompressed
          else { BridgeHow::DictOrString };                                     // or as coded text
        let dict = if is_enum {                                                 // the domain comes with any part of the column
          let (names, _) = ctx.parts(d.as_ref())                                // the domain, here with none of its rows
            .map_err(|e| format!("bridge enum {label}: {e}"))?;                 // it fails when the domain is gone
          bridge_dict(ctx, names.as_ref(), col, EnumCode(0),                    // the texts of the domain
            |c| i64::from(c.0), label)?                                         // the column itself holds the places
        } else {                                                                // the two that L made
          let part = |i| ctx.item(d.as_ref(), i)                                // 0: the distinct symbols, 1: the places
            .map_err(|e| format!("bridge {label}: {e}"));                       // with the name of the column
          bridge_dict(ctx, part(0)?.as_ref(), part(1)?.as_ref(), 0i64,          // both are copied, so L may free them after this
            |c| c, label)?                                                      // a place is a plain long here
        };                                                                      // the distinct symbols stay in the order L found them
        (dict, how)                                                             // 32-bit places into one array of texts
      }                                                                         // equal symbols can be compared by place
      other => return Err(                                                      // such as a column of functions
        format!("column '{label}': L type {other} has no SQL form")),           // refused by name
    }                                                                           // each arm gives an array of `len` rows
  };                                                                            // both ways give Arrow's array and the counter to raise

  STATS.record_bridge(how);                                                     // one more column that crossed this way
  probes::fire_bridge_col(qid, label, meta.r#type as i64, len, how);            // tell a tracer, if one listens
  Ok((arr, how))                                                                // the column is ready
}                                                                               // lent lanes are valid only while the arena has `col` pinned

/// Mask rows in `arr` where `counts[r] <= 0` to Arrow `NULL` so L's empty/all-null
/// aggregate sentinels (`sum -> 0`, `min -> 0W`, `max -> -0W`) match ANSI SQL `NULL`.
pub fn apply_count_null_mask(                                                   // after an aggregate that L computed
  arr: ArrayRef, counts: &[i64]                                                 // the results, and how many values each was made of
) -> Result<ArrayRef, String> {                                                 // the same results, some of them NULL
  if arr.len() != counts.len() {                                                // there must be one count for each group
    return Err(format!(                                                         // if not, no row could be trusted
      "agg null mask length mismatch: array len {} != count len {}",            // this names both lengths
      arr.len(),                                                                // the groups that have a result
      counts.len()                                                              // the groups that have a count
    ));                                                                         // a bug of the pushdown, not of the user's data
  }                                                                             // result i belongs to count i
  if arr.is_empty()                                                             // no group at all
    || matches!(arr.data_type(), DataType::Null)                                // or every result is NULL already
    || counts.iter().all(|&c| c > 0)                                            // or each group has a value
  {                                                                             // in all three cases
    return Ok(arr);                                                             // there is nothing to mask
  }                                                                             // at least one group is empty from here on
  let mask = NullBuffer::new(                                                   // one bit for each group
    BooleanBuffer::collect_bool(counts.len(), |i| counts[i] > 0));              // set where at least one value was seen
  let combined = NullBuffer::union(arr.nulls(), Some(&mask));                   // a result that was null stays so
  let data = arr                                                                // the values are shared, not copied
    .to_data()                                                                  // the parts of the array
    .into_builder()                                                             // opened for a change
    .nulls(combined)                                                            // only the nulls are new
    .build()                                                                    // put together again
    .map_err(|e| format!("agg null mask build: {e}"))?;                         // it would fail if the parts did not fit
  Ok(make_array(data))                                                          // the masked results
}                                                                               // without it a sum of no rows would read 0 in SQL

fn bridge_list<'ctx>(                                                           // a column with a vector in each row
  ctx: &'ctx Ctx,                                                               // to take rows and to read them
  conn: &mut Conn<'ctx>,                                                        // L joins the rows
  col: ValRef<'_>,                                                              // a general list, which has no lanes to lend
  len: usize,                                                                   // how many rows
  token: Arc<PinAlloc>,                                                         // passed on to the items
  qid: u64,                                                                     // for the tracer
  label: &str,                                                                  // the column as messages name it
  elem_hint: Option<u32>,                                                       // the type of the items, from the table's description
) -> Result<(ArrayRef, BridgeHow), String> {                                    // a column of BYTEA, ARRAY or text
  if elem_hint == Some(L_BYTE) {                                                // byte vectors: each row is one BYTEA
    let mut bb = BinaryBuilder::with_capacity(len, len * 8);                    // room for 8 bytes a row; it grows if needed
    for i in 0..len {                                                           // one row after the other
      let item = ctx                                                            // the vector of this row
        .item(col, i)                                                           // as an own value
        .map_err(|e| format!("bridge {label}[{i}]: {e}"))?;                     // the message says which row
      let im = item.info().map_err(|e| format!("bridge {label}[{i}]: {e}"))?;   // what the row really holds
      if im.kind == L_VECTOR && im.r#type == L_BYTE                             // exactly the type that the hint promised
        || im.kind == L_LIST && im.len == 0 {                                   // or an empty item, which has no type
        let mut buf = vec![0u8; im.len as usize];                               // as many bytes as the row has
        if !buf.is_empty() {                                                    // an empty one needs no read
          item.read(0, &mut buf)                                                // out of L, decompressed if need be
            .map_err(|e| format!("bridge {label}[{i}]: {e}"))?;                 // which row could not be read
        }                                                                       // or there were none to read
        bb.append_value(&buf);                                                  // an empty item is an empty BYTEA, not NULL
      } else {                                                                  // anything else in the row
        return Err(mixed(label, i));                                            // no SQL type holds this item
      }                                                                         // the row is copied, or the column refused
    }                                                                           // every row has been a byte vector or empty
    return Ok((Arc::new(bb.finish()), BridgeHow::DictOrString));                // the BYTEA column
  }                                                                             // the other lists hold vectors of another type

  if let Some(et) = elem_hint.filter(|&t| t != L_CHAR) {                        // vectors of a type that is not char: an ARRAY
    let elem_dt = l_type_to_arrow(L_VECTOR, et, None);                          // what one item of the array is in SQL
    let d = crate::catalog::run(conn,                                           // the values of all rows and how many each has, or the first bad row
      "{[t;x]e:(y:type each x)within 20 76h;\
      $[null i:first where not(t=?[e;11h;y])|(0=c:count each x)&0=y;\
      (raze @[x;where e;value each];c);i]}",                                    // enumerations count as the symbols that they stand for
      &[ctx.atom(if et == L_ENUM { L_SYM } else { et } as i16)                  // the type that every row must have
        .map_err(|e| e.to_string())?.as_ref(), col])                            // and the column
      .map_err(|e| format!("bridge {label}: {e}"))?;                            // L's error, with the column
    if d.info().map_err(|e| e.to_string())?.kind == L_ATOM {                    // a number, not two vectors: some row is of another type
      return Err(mixed(label,                                                   // no SQL type holds that item
        d.unbox::<i64>().map_err(|e| e.to_string())? as usize));                // which row it is
    }                                                                           // all rows are of type `et` or empty
    let part = |i| ctx.item(d.as_ref(), i)                                      // 0: all values, 1: how many in each row
      .map_err(|e| format!("bridge {label}: {e}"));                             // or why it cannot be had
    let (flat, counts) = (part(0)?, part(1)?);                                  // both are L's own vectors
    let mut each = vec![0i64; len];                                             // how many values each row has
    if len > 0 {                                                                // a table without rows has no counts
      counts.read(0, &mut each)                                                 // one number for each row
        .map_err(|e| format!("bridge {label}: {e}"))?;                          // or L's reason
    }                                                                           // `each` stays empty for a table without rows
    let mut end = 0i64;                                                         // of the row before
    let offsets = std::iter::once(Ok(0)).chain(each.iter().map(|n| {            // the first row starts at 0
      end += n;                                                                 // the next row starts where this one ends
      i32::try_from(end)                                                        // Arrow counts with 32 bits here
        .map_err(|_| format!("bridge {label}: list offset overflow"))           // 2^31 values or more in one column
    })).collect::<Result<Vec<i32>, String>>()?;                                 // where each row starts, and where the last one ends
    let values = if end == 0 { new_empty_array(&elem_dt) } else {               // no row has a value
      let (all, _) = l_col_to_arrow(ctx, conn, flat.as_ref(),                   // the values cross as any column does
        Arc::clone(&token), qid, label, None)?;                                 // they hold no lists of their own
      let all = arrow::compute::take(all.as_ref(),                              // a copy, for L's vector ends with this block
        &Int32Array::from_iter_values(0..end as i32), None)                     // every value, in order
        .map_err(|e| format!("bridge list copy {label}: {e}"))?;                // or Arrow's reason
      if *all.data_type() == elem_dt { all } else {                             // usually of the type that the table shows
        cast(all.as_ref(), &elem_dt)                                            // if not, turned into it
          .map_err(|e| format!("bridge list cast {label}: {e}"))?               // a value that does not fit is an error
      }                                                                         // the items have the type that the plan was made with
    };                                                                          // none of them points into `flat` any more
    let la = ListArray::try_new(                                                // the rows put over the values
      Arc::new(Field::new("item", elem_dt, true)),                              // an item may be null, a row is not
      OffsetBuffer::new(ScalarBuffer::from(offsets)),                           // the starts of the rows
      values,                                                                   // the values of all rows, end to end
      None,                                                                     // an L list item is never null
    )                                                                           // the starts must not fall, nor pass the last value
    .map_err(|e| format!("bridge list {label}: {e}"))?;                         // it fails when the parts do not fit each other
    return Ok((Arc::new(la), BridgeHow::DictOrString));                         // the ARRAY column
  }                                                                             // only strings, or items of unknown type, are left

  let mut sb = StringBuilder::with_capacity(len, len * 8);                      // what is left is text
  for i in 0..len {                                                             // each row by itself
    let item = ctx                                                              // the string of this row
      .item(col, i)                                                             // as a value of L
      .map_err(|e| format!("bridge {label}[{i}]: {e}"))?;                       // with the number of the row
    let im = item.info().map_err(|e| format!("bridge {label}[{i}]: {e}"))?;     // is it a string at all
    let ilen = im.len as usize;                                                 // its length in bytes
    if im.kind == L_VECTOR && im.r#type == L_CHAR                               // a string
      || im.kind == L_LIST && ilen == 0 {                                       // or an empty item of no type
      let mut buf = vec![Char(0); ilen];                                        // room for its characters
      if ilen > 0 {                                                             // nothing to read from an empty one
        item.read(0, &mut buf)                                                  // copied out of L
          .map_err(|e| format!("bridge {label}[{i}]: {e}"))?;                   // which row failed
      }                                                                         // ilen characters, or none
      let bytes: Vec<u8> = buf.into_iter().map(|c| c.0).collect();              // as plain bytes
      sb.append_value(utf8(&bytes, label)?);                                    // text is UTF-8 or refused
    } else if im.kind == L_ATOM && im.r#type == L_CHAR {                        // a row that holds one char, not a string
      let ch = item                                                             // that char
        .unbox::<Char>()                                                        // it must be exactly a char
        .map_err(|e| format!("bridge {label}[{i}]: {e}"))?;                     // or L says why not
      sb.append_value(utf8(&[ch.0], label)?);                                   // one character of text
    } else {                                                                    // neither text nor empty
      return Err(mixed(label, i));                                              // no SQL type holds this item
    }                                                                           // one text was added, so rows and texts stay in step
  }                                                                             // every row was text
  Ok((Arc::new(sb.finish()), BridgeHow::DictOrString))                          // the text column
}                                                                               // the rows are copies: a list has no lanes that could be lent

/// One bit for each lane that is not null. Most ranges have no null: that is seen first, many lanes at a time.
fn valid<L: Copy>(src: &[L], is_null: &impl Fn(L) -> bool) -> BooleanBuffer {   // the bits of one range
  if src.iter().fold(false, |any, &v| any | is_null(v)) {                       // is any of them null
    BooleanBuffer::collect_bool(src.len(), |i| !is_null(src[i]))                // then one bit for each
  } else { BooleanBuffer::new_set(src.len()) }                                  // else all are set at once
}                                                                               // bit i belongs to src[i]

/// Look at every row by grain on L's threads: `valid` marks the rows of one range that hold a value. None when all do.
fn valid_rows(                                                                  // the bitmap of a column
  ctx: &Ctx,                                                                    // whose threads do the looking
  len: usize,                                                                   // how many bits the bitmap must have in the end
  label: &str,                                                                  // "table.column", in case the read fails
  valid: impl Fn(Range<usize>) -> l::Result<BooleanBuffer> + Sync,              // one bit for each row of the range
) -> Result<Option<NullBuffer>, String> {                                       // as Arrow wants it
  let parts = Mutex::new(Vec::new());                                           // the ranges that have a null: first row and bits
  ctx.pfor(len, PARALLEL_GRAIN, |r| {                                           // ranges of so many rows, on L's threads
    let (at, bits) = (r.start, valid(r)?);                                      // the rows of one range
    if bits.count_set_bits() < bits.len() {                                     // at least one null here
      parts.lock().unwrap().push((at, bits));                                   // kept, with the row it starts at
    }                                                                           // a range without a null leaves nothing behind
    Ok(())                                                                      // no error
  }).map_err(|e| format!("bridge {label}: {e}"))?;                              // the first error
  let mut parts = parts.into_inner().unwrap();                                  // in the order the threads ended
  if parts.is_empty() { return Ok(None); }                                      // no null at all
  parts.sort_unstable_by_key(|p| p.0);                                          // threads finish in any order, the bitmap needs the first row first
  let mut all = BooleanBufferBuilder::new(len);                                 // the whole column
  for (at, bits) in &parts {                                                    // each range with a null
    all.append_n(at - all.len(), true);                                         // the rows before it are all valid
    all.append_buffer(bits);                                                    // its bits
  }                                                                             // a gap between two of them was filled as valid
  all.append_n(len - all.len(), true);                                          // the rows after the last
  Ok(Some(NullBuffer::new(all.finish())))                                       // one bit for each of the `len` rows
}                                                                               // a column without nulls costs only the look

/// The lanes of an L column lent to Arrow as they are, and its nulls. None for lanes that L has to copy out.
fn lend<'a, L>(                                                                 // L is the L lane
  ctx: &Ctx,                                                                    // lends its threads to look for nulls
  col: ValRef<'a>,                                                              // the vector in L
  no_nulls: bool,                                                               // true skips the look at every row
  token: Arc<PinAlloc>,                                                         // keeps the column until the last buffer is gone
  label: &str,                                                                  // the name of the column, for an error
  is_null: impl Fn(L) -> bool + Sync,                                           // which lane value means NULL
) -> Result<Option<(Buffer, Option<NullBuffer>, BridgeHow)>, String>            // the lanes, the nulls and how they crossed
where                                                                           // what the lane must be
  L: l::ReadLane<'a> + Copy + Send + Sync + 'a,                                 // any thread may read the lanes while L keeps them
{                                                                               // begin the loan
  let Some(all) = col.span::<L>().ok().filter(|s| !s.is_empty())                // L's own memory
    else { return Ok(None) };                                                   // compressed, misaligned or without rows
  let nulls = if no_nulls { None }                                              // nothing to look for
    else { valid_rows(ctx, all.len(), label,                                    // one look at every row
      |r| Ok(valid(&all[r], &is_null)))? };                                     // range by range
  let how = if nulls.is_some() { BridgeHow::ZeroCopyBitmap }                    // lent, with a new bitmap of nulls
    else { BridgeHow::ZeroCopyNoNulls };                                        // lent as it is
  let buf = unsafe {                                                            // SAFETY: `QueryArena` keeps the column until `token` is free
    Buffer::from_custom_allocation(                                             // Arrow reads L's memory and does not free it
      NonNull::from(all).cast(), size_of_val(all), token)                       // its address, its bytes, and what keeps it alive
  };                                                                            // the buffer owns `token` from here on
  Ok(Some((buf, nulls, how)))                                                   // only the bitmap, if there is one, is new memory
}                                                                               // the caller copies when it gets None

/// An L column copied through a value map, in one pass and one vector, and its nulls. A value the map refuses fails the query and names the column.
fn copy_lanes<'a, L, N>(                                                        // L is the L lane, N the Arrow lane
  ctx: &Ctx,                                                                    // its threads read and convert
  col: ValRef<'a>,                                                              // what is copied
  zero: L,                                                                      // fills the buffer that L decodes into
  label: &str,                                                                  // names the column when it fails
  is_null: impl Fn(L) -> bool + Sync,                                           // tests a lane as L has it, before the map
  f: impl Fn(L) -> Option<N> + Sync,                                            // the value, or None when SQL cannot hold it
) -> Result<(Vec<N>, Option<NullBuffer>), String>                               // the lanes and the nulls
where                                                                           // lanes are copied as plain bits, so both must be plain
  L: l::ReadLane<'a> + Copy + Send + Sync + 'a,                                 // L can write such lanes into a slice
  N: Copy + Default,                                                            // a plain lane
{                                                                               // begin the copy
  let len = col.info()                                                          // L knows the length without reading the column
    .map_err(|e| format!("bridge {label}: {e}"))?.len as usize;                 // the output gets as many lanes
  crate::run::room(len * size_of::<N>())?;                                      // the copy is memory of ours
  let mut out = vec![N::default(); len];                                        // fresh pages, first touched by the thread that fills them
  let base = out.as_mut_ptr() as usize;                                         // for the threads
  let lent = col.span::<L>().ok();                                              // None: L decodes it by grain
  let bad = AtomicBool::new(false);                                             // set by a value without a SQL form
  let same = size_of::<L>() == size_of::<N>()                                   // each value as wide in L as in Arrow
    && align_of::<L>() <= align_of::<N>();                                      // so L can decompress straight into `out`
  let nulls = valid_rows(ctx, len, label, |r| {                                 // one grain
    let dst = unsafe {                                                          // SAFETY: no two grains share a row, and `out` outlives the pass
      std::slice::from_raw_parts_mut((base as *mut N).add(r.start), r.len())    // this grain's rows of `out`
    };                                                                          // no other thread writes to these rows
    let mut miss = false;                                                       // a value that does not fit
    let mut to = |v: L| f(v).unwrap_or_else(|| {                                // the value in its SQL form
      miss |= !is_null(v);                                                      // only a null may have none
      N::default()                                                              // a null still fills its place
    });                                                                         // it runs once for each lane of the grain
    let bits = if lent.is_none() && same {                                      // decoded where it stays, so without a copy
      let own = unsafe {                                                        // SAFETY: `dst`, still all zeros, as lanes of L; not used below
        std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast::<L>(), r.len())   // the same bytes under the other type
      };                                                                        // `own` and `dst` are never used at the same time
      col.read(r.start, own)?;                                                  // from L
      let bits = valid(own, &is_null);                                          // while they are L's values
      for v in own { *v = unsafe { std::mem::transmute_copy(&to(*v)) } }        // SAFETY: both are plain numbers of one size
      bits                                                                      // the rows with a value
    } else {                                                                    // from the column itself, or from a buffer when the sizes differ
      let mut own = Vec::new();                                                 // its decoded lanes
      let src = match lent {                                                    // where they are
        Some(all) => &all[r],                                                   // in the column
        None => {                                                               // L decompresses it
          own.resize(r.len(), zero);                                            // room for this grain
          col.read(r.start, &mut own)?;                                         // only as many rows as the grain has
          &own[..]                                                              // read from there
        }                                                                       // `own` keeps the lanes while `src` points at them
      };                                                                        // L's values in either case
      for (o, &v) in dst.iter_mut().zip(src) { *o = to(v); }                    // a value that is lent or in the buffer goes through the map
      valid(src, &is_null)                                                      // the rows with a value
    };                                                                          // `dst` is full, nulls included
    if miss { bad.store(true, Relaxed); }                                       // the query will fail
    Ok(bits)                                                                    // of this grain
  })?;                                                                          // all grains are done, or the first read that failed
  if bad.into_inner() {                                                         // some value does not fit
    return Err(format!(                                                         // the query fails; the value is never clamped
      "column '{label}' holds a value outside the SQL range \
      (timestamps end at 2262-04-11)"));                                        // the last day that 64 bits of nanoseconds reach
  }                                                                             // all values of the column have a SQL form
  Ok((out, nulls))                                                              // their places hold N's default where the row is null
}                                                                               // one vector and at most one bitmap is all it allocates

/// One L column as an Arrow lane, copied through a value map.
fn bridge_map<'a, L, A>(                                                        // L is the L lane, A the Arrow type
  ctx: &Ctx,                                                                    // passed on for its threads
  col: ValRef<'a>,                                                              // the values as L has them
  how: BridgeHow,                                                               // for the statistics
  zero: L,                                                                      // any lane value; decoding overwrites it
  label: &str,                                                                  // for the message of a value that does not fit
  is_null: impl Fn(L) -> bool + Sync,                                           // recognises a null before the map sees it
  f: impl Fn(L) -> Option<A::Native> + Sync,                                    // the value, or None when SQL cannot hold it
) -> Result<(ArrayRef, BridgeHow), String>                                      // `how` comes back as it was given
where                                                                           // Arrow's side is chosen by the caller's type argument
  L: l::ReadLane<'a> + Copy + Send + Sync + 'a,                                 // lent or decoded, any thread may read it
  A: ArrowPrimitiveType,                                                        // its native type is what the map returns
{                                                                               // begin the map
  let (vals, nulls) = copy_lanes(ctx, col, zero, label, is_null, f)?;           // one pass
  Ok((Arc::new(PrimitiveArray::<A>::new(vals.into(), nulls)), how))             // `vals` becomes the array's memory without another copy
}                                                                               // one allocation for the lanes, whatever L had stored

/// One L column whose lanes are already Arrow's: lent, or copied when L stores it in another form.
#[allow(clippy::too_many_arguments)]                                            // the column, its loan and its null test
fn bridge_prim<'a, A, L>(                                                       // A is the Arrow type, L the L lane of the same bits
  ctx: &Ctx,                                                                    // lends or converts with its threads
  col: ValRef<'a>,                                                              // a column whose values need no change
  no_nulls: bool,                                                               // L's own flag on the column
  token: Arc<PinAlloc>,                                                         // keeps a lent column
  zero: L,                                                                      // only used if L has to decode
  label: &str,                                                                  // where an error happened
  is_null: impl Fn(L) -> bool + Sync,                                           // the lane value that stands for NULL
  to_native: impl Fn(L) -> A::Native + Sync,                                    // the same bits
) -> Result<(ArrayRef, BridgeHow), String>                                      // `how` tells a loan from a copy
where                                                                           // both lanes have the same size and bits
  A: ArrowPrimitiveType,                                                        // numbers, timespans: no variable length
  L: l::ReadLane<'a> + Copy + Send + Sync + 'a,                                 // L lends or decodes these lanes
{                                                                               // begin the crossing
  let Some((buf, nulls, how)) =                                                 // the usual case: no copy
    lend(ctx, col, no_nulls, token, label, &is_null)? else {                    // L has to copy it out
    return bridge_map::<L, A>(ctx, col, BridgeHow::StoredDecode, zero, label,   // decompressed by grain
      is_null, |v| Some(to_native(v)));                                         // no value can fail to fit
  };                                                                            // a loan is left
  Ok((Arc::new(PrimitiveArray::<A>::new(buf.into(), nulls)), how))              // lent
}                                                                               // the caller's match has checked that both types agree

/// The message for a general list item that no SQL type holds.
fn mixed(label: &str, i: usize) -> String {                                     // the column and the item
  format!("column '{label}': a mixed list has no SQL form (item {i})")          // refused by name
}                                                                               // the item is counted from 0, as L indexes

/// L text as UTF-8, or an error: two different texts must not become one.
fn utf8<'a>(b: &'a [u8], label: &str) -> Result<&'a str, String> {              // the bytes and the column
  std::str::from_utf8(b)                                                        // no letter is replaced or dropped
    .map_err(|_| format!("column '{label}' holds text that is not UTF-8"))      // the query fails and names the column
}                                                                               // the letters are only checked, not copied

/// Guids as sixteen bytes each, lent or decoded.
fn bridge_guid(                                                                 // as bridge_prim, for Arrow's other layout
  ctx: &Ctx,                                                                    // for the threads that search or copy
  col: ValRef<'_>,                                                              // the guids in L
  no_nulls: bool,                                                               // L's flag again: skips the search for nulls
  token: Arc<PinAlloc>,                                                         // keeps a lent column
  label: &str,                                                                  // which column, if it fails
) -> Result<(ArrayRef, BridgeHow), String> {                                    // `how` as in the other lanes
  let is_null = |g: Guid| g.0 == [0; 16];                                       // sixteen zero bytes; L has no flag for a null
  let (buf, nulls, how) =                                                       // sixteen bytes a row, and the nulls
    match lend(ctx, col, no_nulls, token, label, is_null)? {                    // as it is, if L lets it
    Some(lent) => lent,                                                         // the token holds L's memory
    None => {                                                                   // compressed
      let (vals, nulls) = copy_lanes(ctx, col, Guid([0; 16]), label, is_null,   // into memory of this query
        |g| Some(i128::from_ne_bytes(g.0)))?;                                   // the same bytes, moved as one number
      (Buffer::from_vec(vals), nulls, BridgeHow::StoredDecode)                  // decoded
    }                                                                           // the column in L is not needed any more
  };                                                                            // from here on both cases look the same
  let arr = FixedSizeBinaryArray::try_new(16, buf, nulls)                       // sixteen bytes in each row
    .map_err(|e| format!("bridge {label}: {e}"))?;                              // it checks the lengths
  Ok((Arc::new(arr), how))                                                      // a UUID column, and how it crossed
}                                                                               // no byte is swapped: L and Arrow keep them in the same order

/// A symbol column as its distinct symbols and each row's place among them, both found by L. The null symbol is NULL.
fn bridge_dict<'a, L>(                                                          // L is the lane of the places
  ctx: &Ctx,                                                                    // its threads copy the places
  names: ValRef<'_>,                                                            // the distinct symbols
  codes: ValRef<'a>,                                                            // a place among them for each row
  zero: L,                                                                      // any code; it is overwritten by the read
  at: impl Fn(L) -> i64 + Sync,                                                 // the place itself
  label: &str,                                                                  // the symbol column, for messages
) -> Result<ArrayRef, String>                                                   // a dictionary of text
where                                                                           // what the lane must be
  L: l::ReadLane<'a> + Copy + Send + Sync + 'a,                                 // longs from `distinct`, or an enumeration's codes
{                                                                               // begin the dictionary
  let fail = |e: l::Error| format!("bridge {label}: {e}");                      // L's own error text
  let n = names.info().map_err(fail)?.len as usize;                             // how many symbols
  let mut syms = vec![Sym::new(b""); n];                                        // their addresses
  if n > 0 { names.read(0, &mut syms).map_err(fail)?; }                         // from L
  let (mut text, mut none) = (StringBuilder::with_capacity(n, n * 8), -1);      // their letters, and the place of the null symbol
  for (i, s) in syms.iter().enumerate() {                                       // every symbol
    let b = s.as_bytes().map_err(fail)?;                                        // the letters stay in L's symbol table
    if b.is_empty() { none = i as i64; }                                        // the null symbol
    if text.values_slice().len() + b.len() > i32::MAX as usize {                // what one array of text can hold
      return Err(format!("bridge {label}: more than 2 GB of symbols in it"));   // a column of L may have more
    }                                                                           // it fits
    text.append_value(utf8(b, label)?);                                         // text is UTF-8 or refused
  }                                                                             // at most one of them was the null symbol
  let null = |c: L| at(c) == none || !(0..n as i64).contains(&at(c));           // no symbol there
  let (keys, nulls) = copy_lanes(ctx, codes, zero, label, null, |c|             // the places as 32-bit numbers
    if null(c) { None } else { i32::try_from(at(c)).ok() })?;                   // a place of 2^31 or more is refused
  let keys = PrimitiveArray::<Int32Type>::new(keys.into(), nulls);              // where the row is null the key is 0, and is not looked at
  Ok(Arc::new(unsafe {                                                          // SAFETY: each place that is not null lies inside the dictionary
    DictionaryArray::new_unchecked(keys, Arc::new(text.finish()))               // `null` has just looked at every one
  }))                                                                           // the symbol column
}                                                                               // each distinct text was copied once, however many rows have it

/// The first days of the 4,800 months from 2000-01, by Arrow's calendar. That one ends at the year 262,143 and L's months do not, but every 400 years repeat.
static FIRSTS: LazyLock<Vec<i32>> = LazyLock::new(|| (0..4_800)                 // the 4,800 months of 400 years
  .map(|m| Date32Type::add_year_months_opt(DAY2000, m)                          // m months after 2000-01-01
    .expect("a year below 2400")).collect());                                   // made at the first use, then only read
/// Days from 1970-01-01 to the first of month `m`, counted from 2000-01.
pub fn month_first(m: i64) -> i64 {                                             // proleptic Gregorian calendar
  m.div_euclid(4_800) * 146_097                                                 // 400 years always have 146,097 days
    + i64::from(FIRSTS[m.rem_euclid(4_800) as usize])                           // and the days inside the cycle
}                                                                               // negative months work too: both divisions round down

// ── Temporal lanes.  L's infinities are the largest and smallest values of a lane; they stay so on the other side ──

const INF: u64 = i64::MAX as u64;                                               // the size of a 64-bit infinity
const INF32: u32 = i32::MAX as u32;                                             // the size of a 32-bit infinity
const MS_NS: i64 = 1_000_000;                                                   // nanoseconds in a millisecond
const SEC_NS: i64 = 1_000 * MS_NS;                                              // nanoseconds in a second
const MIN_NS: i64 = 60 * SEC_NS;                                                // nanoseconds in a minute
pub const DAY_NS: i64 = 1_440 * MIN_NS;                                         // nanoseconds in a day

/// Move a 64-bit value to another epoch: infinities stay, a value that leaves the range is refused.
pub fn shift(v: i64, by: i64) -> Option<i64> {                                  // the value and the distance
  if v.unsigned_abs() == INF { return Some(v); }                                // infinity has no epoch
  v.checked_add(by).filter(|x| x.unsigned_abs() < INF)                          // a finite value stays finite
}                                                                               // None too for a finite value that would land on an infinity
/// A 32-bit lane as 64-bit units of `by`: infinity to infinity, overflow refused.
fn widen(v: i32, by: i64) -> Option<i64> {                                      // the lane and its unit
  if v.unsigned_abs() == INF32 {                                                // infinity in 32 bits
    return Some(i64::MAX * i64::from(v.signum()));                              // is infinity in 64 bits
  }                                                                             // an unsigned test finds both signs, and no null, which is one larger
  i64::from(v).checked_mul(by)                                                  // a finite value
}                                                                               // None for minutes past what 64 bits of nanoseconds hold
/// The reverse of widen: only a whole number of units that fits comes back.
pub fn narrow(v: i64, by: i64) -> Option<i32> {                                 // the value and the unit
  if v.unsigned_abs() == INF { return Some(i32::MAX * v.signum() as i32); }     // the 32-bit infinity of the same sign
  if v % by != 0 { return None; }                                               // a finer value does not fit
  i32::try_from(v / by).ok().filter(|x| x.unsigned_abs() < INF32)               // a finite value stays finite
}                                                                               // widen and narrow undo each other
/// Move a day number to another epoch.
pub fn day(d: i32, by: i64) -> Option<i32> {                                    // the day and the distance
  widen(d, 1).and_then(|x| shift(x, by)).and_then(|x| narrow(x, 1))             // the same law, 32 bits wide
}                                                                               // an infinite day stays infinite
/// An L month as the SQL date of its first day.
fn month_day(m: i32) -> Option<i32> {                                           // months since 2000-01
  if m.unsigned_abs() == INF32 { Some(m) }                                      // an infinite month is an infinite date
    else { narrow(month_first(i64::from(m)), 1) }                               // days since 1970, if 32 bits hold them
}                                                                               // the first of the month, so day_month finds it again
/// The month that starts on SQL date `d`, if one does.
fn day_month(d: i32) -> Option<i32> {                                           // days since 1970
  if d.unsigned_abs() == INF32 { return Some(d); }                              // an infinite date has no month to look up
  let g = (i64::from(d) - i64::from(DAY2000)) * 4_800 / 146_097;                // near the month
  (g - 1..=g + 1).find(|&m| month_first(m) == i64::from(d)).map(|m| m as i32)   // exactly its first day
}                                                                               // None when the day lies inside a month
/// Nanoseconds since 2000 as an L datetime: day and fraction apart, as L reads a datetime.
fn ns_z(n: i64) -> f64 {                                                        // days with a fraction
  n.div_euclid(DAY_NS) as f64 + n.rem_euclid(DAY_NS) as f64 / DAY_NS as f64     // rounded as L rounds it
}                                                                               // from 2022 to 2044 a float of days steps by 157 ns, later by more
/// An L datetime as nanoseconds since 1970: the microsecond when that is the same datetime, else the nearest nanosecond.
fn z_ns(z: f64) -> Option<i64> {                                                // days since 2000
  if z.is_infinite() { return Some(i64::MAX * z.signum() as i64); }             // before the arithmetic, which would lose it
  let whole = i128::from(z.floor() as i64) * i128::from(DAY_NS);                // the days alone may pass 64 bits where the sum does not
  let n = i64::try_from(whole                                                   // back to 64 bits
    + ((z - z.floor()) * DAY_NS as f64).round() as i128).ok()?;                 // nearest nanosecond, or past the range
  let u = n.checked_add(500)?.div_euclid(1_000).wrapping_mul(1_000);            // nearest microsecond; one that wraps is another day, so n stays
  shift(if ns_z(u) == z { u } else { n }, NS2000)                               // since 1970
}                                                                               // ts_z checks its answer against this
/// A SQL timestamp of another unit as an L timestamp.
pub fn stamp(v: i64, unit: i64) -> Option<Timestamp> {                          // the value and the unit in nanoseconds
  v.checked_mul(unit).and_then(|n| shift(n, -NS2000)).map(Timestamp)            // since 2000
}                                                                               // a null is dealt with before, by the bitmap
/// The datetime that is exactly SQL timestamp `v`, if there is one.
fn ts_z(v: i64) -> Option<f64> {                                                // nanoseconds since 1970
  if v.unsigned_abs() == INF { return Some(f64::INFINITY * v.signum() as f64); }// a datetime has both infinities
  let z = ns_z(shift(v, -NS2000)?);                                             // the nearest datetime
  (z_ns(z) == Some(v)).then_some(z)                                             // only when it names the same instant
}                                                                               // None: the column would come back changed

// ── SQL typing around L's types: a pass before the planner's own type rules, and one after its optimizer ──

/// Rewrite the expressions of one node whose inputs are done.
fn rewrite_node(                                                                // one node, not the plan below it
  node: LogicalPlan, any: &Cell<bool>,                                          // the node, and whether something has changed so far
  f: &dyn Fn(Expr, &DFSchema) -> DfResult<Transformed<Expr>>                    // the rewrite of one expression
) -> DfResult<Transformed<LogicalPlan>> {                                       // the node, and whether it is a new one
  let mut schema = merge_schema(&node.inputs());                                // the columns the node reads
  if let LogicalPlan::TableScan(ts) = &node {                                   // a scan's filters read its table
    schema.merge(&DFSchema::try_from_qualified_schema(                          // under the table's own name
      ts.table_name.clone(), &ts.source.schema())?);                            // all of its columns, not only those it returns
  }                                                                             // filters on columns that are not returned resolve as well
  let names = NamePreserver::new(&node);                                        // output names must not change
  let mut one = |e: Expr| {                                                     // one expression of the node
    let name = names.save(&e);                                                  // its name before
    let t = e.transform_up(|e| f(e, &schema))?;                                 // rewrite from the leaves
    any.set(any.get() | t.transformed);                                         // remember a change
    Ok(t.update_data(|e| name.restore(e)))                                      // its name after
  };                                                                            // any alias it needed has been put back
  let t = node.map_expressions(|e|                                              // every expression of the node
    if matches!(e, Expr::GroupingSet(_)) { e.map_children(&mut one) }           // a grouping set takes no alias, its parts do
    else { one(e) })?;                                                          // any other as a whole
  if any.get() { t.map_data(LogicalPlan::recompute_schema) } else { Ok(t) }     // the output types may have changed with the expressions
}                                                                               // only the types may differ, never the names

/// Apply `f` to every expression of a plan, subqueries included, keeping all output names.
fn walk(                                                                        // the passes below share it
  plan: LogicalPlan,                                                            // the plan to change
  f: &dyn Fn(Expr, &DFSchema) -> DfResult<Transformed<Expr>>                    // the rewrite, given the columns in reach
) -> DfResult<LogicalPlan> {                                                    // the changed plan
  let any = Cell::new(false);                                                   // shared by all nodes, for a change below reaches the nodes above
  plan.transform_up_with_subqueries(|node| rewrite_node(node, &any, f)).data()  // the new plan, inputs first
}                                                                               // a subquery is rewritten before the query around it

fn call(                                                                        // a function that no statement can name, for one argument
  name: &str, from: DataType, to: DataType, arg: Expr,                          // its name in a plan, its types and its argument
  f: fn(&ArrayRef) -> DfResult<ArrayRef>                                        // what it does to a column
) -> Expr {                                                                     // the call, to be put into a plan
  let run = move |a: &[ColumnarValue]| {                                        // called per batch
    let x = f(&a[0].to_array(1)?)?;                                             // a constant is a batch of one
    Ok(if matches!(a[0], ColumnarValue::Scalar(_)) {                            // it was given a constant
      ColumnarValue::Scalar(ScalarValue::try_from_array(&x, 0)?)                // so it answers one
    } else { ColumnarValue::Array(x) })                                         // a column for a column
  };                                                                            // it keeps the shape: a constant for a constant
  let udf = create_udf(name, vec![from], to, Volatility::Immutable,             // the same input always gives the same answer
    Arc::new(run));                                                             // so the planner may compute it once for a constant
  Expr::ScalarFunction(ScalarFunction::new_udf(Arc::new(udf), vec![arg]))       // the call
}                                                                               // no user can call it: it is never registered

/// A guid from text as PostgreSQL reads it: 32 hex digits, a hyphen allowed after every fourth, braces allowed around.
fn parse_guid(s: &str) -> Option<[u8; 16]> {                                    // the bytes, or None
  let s = s.strip_prefix('{').and_then(|t| t.strip_suffix('}')).unwrap_or(s);   // drop the braces
  let (mut v, mut n, mut dash) = (0u128, 0, true);                              // value, digits so far, whether a hyphen is refused here
  for c in s.chars() {                                                          // every character
    if c == '-' && !dash && n % 4 == 0 { dash = true; continue; }               // a hyphen in its place
    v = v << 4 | u128::from(c.to_digit(16)?);                                   // one more digit
    (n, dash) = (n + 1, false);                                                 // counted
    if n > 32 { return None; }                                                  // too long
  }                                                                             // a hyphen as the last character is refused below
  (n == 32 && !dash).then(|| v.to_be_bytes())                                   // exactly 16 bytes
}                                                                               // as strict as PostgreSQL, so both accept the same texts
/// Text to uuid; other text is an error.
fn text_uuid(a: &ArrayRef) -> DfResult<ArrayRef> {                              // Utf8 in, FixedSizeBinary(16) out
  let a = a.as_any().downcast_ref::<StringArray>().unwrap();                    // the declared input
  let mut out = Vec::with_capacity(a.len() * 16);                               // the bytes
  for v in a {                                                                  // in order, for the bytes stand side by side
    match v.map(|s| parse_guid(s).ok_or(s)) {                                   // null, bytes or bad text
      None => out.extend([0; 16]),                                              // the null keeps its place
      Some(Ok(b)) => out.extend(b),                                             // a uuid
      Some(Err(s)) => return exec_err!(                                         // no other text is a uuid
        "invalid input syntax for type uuid: \"{s}\""),                         // PostgreSQL's wording
    }                                                                           // sixteen bytes were added in either case
  }                                                                             // a.len() * 16 bytes
  Ok(Arc::new(FixedSizeBinaryArray::try_new(                                    // the column of uuids
    16, Buffer::from_vec(out), a.nulls().cloned())?))                           // null where the text was null
}                                                                               // the first bad text ends the query
/// Uuid to its text, in lower case with four hyphens.
pub fn uuid_text(a: &ArrayRef) -> DfResult<ArrayRef> {                          // FixedSizeBinary(16) in, Utf8 out
  let a = a.as_any().downcast_ref::<FixedSizeBinaryArray>().unwrap();           // the declared input
  let text = |b: &[u8]| {                                                       // one uuid
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();             // 32 digits
    [&h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]].join("-")            // the digits of its five groups
  };                                                                            // what text_uuid reads back
  Ok(Arc::new(a.iter().map(|v| v.map(text)).collect::<StringArray>()))          // same nulls
}                                                                               // the reverse of text_uuid

fn is_text(t: &DataType) -> bool {                                              // plain or dictionary text
  match t {                                                                     // a dictionary is what its values are
    DataType::Dictionary(_, v) => is_text(v),                                   // symbols cross as a dictionary of text
    t => matches!(t,                                                            // else one of Arrow's text layouts
      DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View)                // short offsets, long offsets, views
  }                                                                             // a new text layout must be added here
}                                                                               // numbers coded as a dictionary are not text
/// A uuid column.
fn is_uuid(t: &DataType) -> bool {                                              // the column's type
  matches!(t, DataType::FixedSizeBinary(16))                                    // sixteen bytes
}                                                                               // no other column of L is sixteen bytes wide
/// The L type letter a field was read from, blank for a computed one.
fn l_tag(f: &Field) -> u8 {                                                     // see `meta`
  f.metadata().get("l.type").and_then(|s| s.bytes().next()).unwrap_or(b' ')     // set by the catalog
}                                                                               // a blank matches no L type

/// A date or timestamp constant spelled 'infinity', as PostgreSQL has it.
fn inf_lit(e: &Expr, t: &DataType) -> Option<Expr> {                            // the text constant and the type wanted
  let Expr::Literal(ScalarValue::Utf8(Some(s)), _) = e else { return None };    // only a text constant
  let sign = match s.trim().to_ascii_lowercase().as_str() {                     // in any case, with blanks around
    "infinity" | "+infinity" => 1,                                              // later than every date
    "-infinity" => -1,                                                          // earlier than every date
    _ => return None                                                            // an ordinary text
  };                                                                            // PostgreSQL's words; no abbreviation is known
  let v = match t {                                                             // the type's own infinity
    DataType::Date32 => ScalarValue::Date32(Some(i32::MAX * sign)),             // of dates
    DataType::Timestamp(TimeUnit::Nanosecond, None) =>                          // of timestamps
      ScalarValue::TimestampNanosecond(Some(i64::MAX * i64::from(sign)), None), // the largest or smallest value of 64 bits
    _ => return None,                                                           // other types have none
  };                                                                            // L's infinities have the same values after the shift to 1970
  Some(Expr::Literal(v, None))                                                  // the typed constant
}                                                                               // columns of text are not looked at, only constants

/// Give operands that are compared with each other one type, where the planner has no rule or a wrong one.
fn align(es: Vec<&mut Expr>, schema: &DFSchema) -> bool {                       // whether something changed
  let fs: Vec<_> = es.iter().map(|e| e.get_type(schema).ok()).collect();        // their types
  let has = |p: &dyn Fn(&DataType) -> bool| fs.iter().flatten().any(p);         // whether any is like p
  let (uuid, span) = (has(&is_uuid),                                            // is there a uuid
    has(&|t| matches!(t, DataType::Duration(_))));                              // is there a timespan
  let when = fs.iter().flatten()                                                // the first date or timestamp among them
    .find(|t| matches!(t, DataType::Date32 | DataType::Timestamp(..))).cloned();// 'infinity' takes its type
  let fine = has(&|t| matches!(t, DataType::Time64(_)));                        // a time in nanoseconds
  let mut any = false;                                                          // nothing yet
  for (e, f) in es.into_iter().zip(&fs) {                                       // each operand
    let text = f.as_ref().is_some_and(is_text);                                 // text on this side
    let new = match &*e {                                                       // what it becomes
      Expr::Literal(ScalarValue::IntervalMonthDayNano(Some(i)), _) if span => { // an interval against a timespan
        let days = i64::from(i.months) * 30 + i64::from(i.days);                // PostgreSQL compares a month as 30 days
        days.checked_mul(DAY_NS).and_then(|d| d.checked_add(i.nanoseconds))     // one length; past 64 bits the interval is left as it is
          .map(|n| Expr::Literal(                                               // the interval as a timespan constant
            ScalarValue::DurationNanosecond(Some(n)), None))                    // in nanoseconds, as a timespan counts
      }                                                                         // it keeps its type when no timespan is near
      e if uuid && text => Some(call("text_uuid",                               // text beside a uuid is read as one
        DataType::Utf8, DataType::FixedSizeBinary(16), e.clone(), text_uuid)),  // text that is none fails the query
      e if fine && matches!(f, Some(DataType::Time32(_))) =>                    // TIME(3) against a TIME
        Some(Expr::Cast(Cast::new(Box::new(e.clone()),                          // the coarser side changes
          DataType::Time64(TimeUnit::Nanosecond)))),                            // so no digit of the other is lost
      e => when.as_ref().and_then(|t| inf_lit(e, t)),                           // 'infinity', else unchanged
    };                                                                          // None leaves the operand to the planner
    if let Some(x) = new { (*e, any) = (x, true); }                             // put it in place
  }                                                                             // their number and order are the same
  any                                                                           // a changed expression makes the walk recompute the types
}                                                                               // one operand never changes because of its own value alone

/// The L type of the column an expression passes on, when its data alone does not tell that type.
const NOTES: &[u8] = b"mzuvtcs";                                                // month, datetime, minute, second, time, char, symbol
fn note(e: &Expr, schema: &DFSchema) -> DfResult<Option<u8>> {                  // none for a computed value and for every other type
  Ok(Some(l_tag(&e.to_field(schema)?.1)).filter(|t| NOTES.contains(t)))         // as the catalog wrote it
}                                                                               // only these letters change what comes back to L

/// The note of a symbol column.
fn sym_note() -> HashMap<String, String> {                                      // for text that is one, though no table says so
  HashMap::from([("l.type".to_string(), "s".to_string())])                      // as the catalog writes it
}                                                                               // `l_tag` reads it back when the answer is written

/// The same value without notes: a function has none.
fn bare(e: &mut Expr, schema: &DFSchema) -> DfResult<()> {                      // the data is not copied
  let t = e.get_type(schema)?;                                                  // its type stays
  *e = call("plain", t.clone(), t, std::mem::take(e), |a| Ok(Arc::clone(a)));   // the planner sees a call, so the column's note is not passed on
  Ok(())                                                                        // its caller keeps the new expression in place
}                                                                               // a second call would only wrap it again

/// The arms of a UNION or a recursive query, each column without notes where they differ:
/// DataFusion takes the last arm's for a union and refuses them in a recursion.
fn agree(                                                                       // what the planner cannot settle by itself
  arms: Vec<Arc<LogicalPlan>>, exact: bool                                      // exact: every note counts, not only the L type
) -> DfResult<Option<Vec<Arc<LogicalPlan>>>> {                                  // none when all agree
  let n = arms[0].schema().fields().len();                                      // columns
  let differ = |j: usize| {                                                     // about column j
    let mut fs = arms.iter()                                                    // column j of every arm
      .filter(|a| a.schema().fields().len() == n)                               // only arms with as many columns can be compared
      .map(|a| a.schema().field(j))                                             // its type and its notes
      .filter(|f| *f.data_type() != DataType::Null);                            // an arm of NULLs takes any type
    let Some(one) = fs.next() else { return false };                            // nothing to compare
    fs.any(|f| if exact { f.metadata() != one.metadata() }                      // any other note than the first arm's
      else { l_tag(f) != l_tag(one) })                                          // or another L type
  };                                                                            // one answer for all rows: notes belong to the column
  let cols: Vec<bool> = (0..n).map(differ).collect();                           // the columns to change
  if !cols.contains(&true) { return Ok(None); }                                 // all arms agree already, as in most queries
  arms.into_iter().map(|a| shed(a, &cols).map(Arc::new))                        // the marked columns of each arm lose their notes
    .collect::<DfResult<Vec<_>>>().map(Some)                                    // all arms, in their order
}                                                                               // the arms keep their names and their data types

/// A plan whose marked columns have no notes.
fn shed(plan: Arc<LogicalPlan>, cols: &[bool]) -> DfResult<LogicalPlan> {       // one mark for each column
  let cs = plan.schema().iter().zip(cols).map(|((q, f), &d)| {                  // the mark says whether this one loses its notes
    let mut c = Expr::Column(Column::from((q, f)));                             // a reference to the plan's own column
    if !d || f.metadata().is_empty() { return Ok(c); }                          // it may stay
    bare(&mut c, plan.schema())?;                                               // or loses its notes
    Ok(c.alias_qualified(q.cloned(), f.name()))                                 // but not its name
  }).collect::<DfResult<Vec<_>>>()?;                                            // the select list
  Ok(LogicalPlan::Projection(Projection::try_new(cs, plan)?))                   // on top of the plan
}                                                                               // one node more, no rows copied

/// The second term of the recursive query `name`, where it reads the rows made so far: they have only the notes that the first term still has.
fn reread(                                                                      // the term was planned with the first term's old notes
  plan: LogicalPlan, name: &str, first: &DFSchema                               // the second term, the query's name, the first term's columns
) -> DfResult<LogicalPlan> {                                                    // the second term with the notes that still hold
  let any = Cell::new(false);                                                   // the scans are the leaves; everything above one that changed follows
  let plan = plan.transform_up_with_subqueries(|node| {                         // inputs first
    let own = |ts: &TableScan| source_as_provider(&ts.source)                   // is this scan one of the rows made so far
      .is_ok_and(|p| (p.as_ref() as &dyn Any).downcast_ref::<CteWorkTable>()    // the planner's stand-in for them
        .is_some_and(|w| w.name() == name));                                    // of this query, not of one around it
    let stale: Vec<bool> = match &node {                                        // the notes that no longer hold
      LogicalPlan::TableScan(ts) if own(ts) =>                                  // it reads those rows
        node.schema().fields().iter().zip(first.fields())                       // column by column with the first term
          .map(|(f, now)| NOTES.contains(&l_tag(f)) && l_tag(now) != l_tag(f))  // the first term lost this note
          .collect(),                                                           // one mark for each column
      _ => vec![],                                                              // no other node reads them
    };                                                                          // empty for every node but such a scan
    if stale.contains(&true) {                                                  // some note no longer holds
      any.set(true);                                                            // the nodes above must follow
      return shed(Arc::new(node), &stale).map(Transformed::yes);                // the scan without those notes
    }                                                                           // this scan is still right
    if any.get() { node.recompute_schema().map(Transformed::yes) }              // a node above a changed scan passes on the new notes
      else { Ok(Transformed::no(node)) }                                        // nothing below has changed
  })?.data;                                                                     // the term as it reads now
  if any.get() { interned(plan) } else { Ok(plan) }                             // the unions inside it are compared again
}                                                                               // it may differ from the first term again, so the caller compares once more

/// Arguments of which one is the answer: of the same L type, or of none, for DataFusion would take one of them for all.
fn choices(mut e: Expr, schema: &DFSchema) -> DfResult<Transformed<Expr>> {     // one expression
  let mut args: Vec<&mut Expr> = match &mut e {                                 // the values it chooses from
    Expr::ScalarFunction(f)                                                     // the first value that is not null
      if ["coalesce", "nvl", "ifnull"].contains(&f.name()) =>                   // three names for that
        f.args.iter_mut().collect(),                                            // any argument may be the answer
    Expr::ScalarFunction(f) if f.name() == "nvl2" =>                            // nvl2(test, if not null, if null)
      f.args.iter_mut().skip(1).collect(),                                      // the first is only tested
    Expr::WindowFunction(f) if ["lag", "lead"].contains(&f.fun.name()) =>       // the value of an earlier or later row
      f.params.args.iter_mut().step_by(2).collect(),                            // value and default; the distance is between them
    _ => return Ok(Transformed::no(e)),                                         // no choice
  };                                                                            // the arguments that may become the answer
  let notes = args.iter()                                                       // the L type of each
    .filter(|a| !matches!(a.get_type(schema), Ok(DataType::Null)))              // a bare NULL fits every type
    .map(|a| note(a, schema)).collect::<DfResult<Vec<_>>>()?;                   // none for a computed value
  let mixed = notes.windows(2).any(|w| w[0] != w[1]);                           // they differ
  if mixed {                                                                    // no single L type is right for the answer
    for a in &mut args {                                                        // each value it may answer with
      if note(a, schema)?.is_some() { bare(a, schema)?; }                       // loses the note of its column
    }                                                                           // a computed value has nothing to lose
  }                                                                             // so the answer has none
  Ok(if mixed { Transformed::yes(e) } else { Transformed::no(e) })              // a new node only if a note was dropped
}                                                                               // the choice itself works on the data, which is the same

/// The names a catalog query answers with are symbols, as in L: they are the names of what exists.
/// The choices and the arms of a union agree on their notes, inputs first, because each hands its notes to what reads it.
fn interned(plan: LogicalPlan) -> DfResult<LogicalPlan> {                       // the plan as parsed
  let any = Cell::new(false);                                                   // one flag for the whole plan
  plan.transform_up_with_subqueries(|node| {                                    // inputs first
    let node = rewrite_node(node, &any, &choices)?.data;                        // its choices first, for the arms below read their notes
    let list = match &node {                                                    // does it list what exists
      LogicalPlan::TableScan(ts) =>                                             // a table
        ts.table_name.schema() == Some("information_schema"),                   // one of the catalog's own
      LogicalPlan::Show(_) => true,                                             // SHOW TABLES, COLUMNS, FUNCTIONS or a setting
      _ => false,                                                               // no
    };                                                                          // only such a node has names of its own
    let new = match node {                                                      // the nodes that change
      node if list => {                                                         // names
        let cols = node.schema().iter().map(|(q, f)| {                          // every column of the list
          let c = Expr::Column(Column::from((q, f)));                           // the list's column by its full name
          if is_text(f.data_type())                                             // text, which may be a name
            && !["definition", "description", "syntax_example", "value"]        // but these four hold free text
              .contains(&f.name().as_str()) {                                   // told apart by the column's name
            c.alias_qualified_with_metadata(q.cloned(), f.name(),               // the same name as before
              Some(FieldMetadata::from(sym_note())))                            // with the note of a symbol
          } else { c }                                                          // any other column stays
        }).collect();                                                           // under the same names
        LogicalPlan::Projection(Projection::try_new(cols, Arc::new(node))?)     // on top of the list
      }                                                                         // a later query on it still sees symbols
      LogicalPlan::Union(u) => match agree(u.inputs.clone(), false)? {          // several arms
        Some(arms) => LogicalPlan::Union(                                       // the arms had to change
          Union::try_new_with_loose_types(arms)?),                              // so the types of the union are found again
        None => return Ok(Transformed::no(LogicalPlan::Union(u))),              // as it was
      },                                                                        // the arms' notes are equal now, so it may take any arm's
      LogicalPlan::RecursiveQuery(r) => {                                       // two terms, and the second reads what both have made
        let mut terms = vec![Arc::clone(&r.static_term),                        // the first term gives the types
          Arc::clone(&r.recursive_term)];                                       // the second runs until it makes no more rows
        while let Some(arms) = agree(terms.clone(), true)? {                    // each round takes the notes off one column or more
          let again = reread(arms[1].as_ref().clone(), &r.name,                 // the second term may hand on what the first has lost
            arms[0].schema())?;                                                 // so it is planned with the first term's new notes
          terms = vec![Arc::clone(&arms[0]), Arc::new(again)];                  // until they agree
        }                                                                       // each round drops a note for good, so it ends
        if Arc::ptr_eq(&terms[0], &r.static_term) {                             // no round was needed
          return Ok(Transformed::no(LogicalPlan::RecursiveQuery(r)));           // the query is as it was
        }                                                                       // the terms are new here, so the node is built again
        let second = terms.pop().unwrap();                                      // in the order of the text
        LogicalPlan::RecursiveQuery(RecursiveQuery::try_new(                    // the same query over the new terms
          r.name, terms.pop().unwrap(), second, r.is_distinct)?)                // UNION or UNION ALL, as written
      }                                                                         // both terms have equal notes, as DataFusion requires
      node => return Ok(Transformed::no(node)),                                 // any other node
    };                                                                          // `new` replaces the node
    any.set(true);                                                              // the nodes above follow
    Ok(Transformed::yes(new))                                                   // go on
  }).data()                                                                     // the new plan
}                                                                               // run again by reread, since its result may need it

/// Before the planner's type rules: comparisons and casts of uuids, timespans and infinite dates.
pub fn coerce(plan: LogicalPlan) -> DfResult<LogicalPlan> {                     // the plan as parsed
  walk(interned(plan)?, &|mut e, schema| {                                      // choices and unions are settled first, for they decide the notes
    let typed = |e: &Expr, to: &mut FieldRef| -> DfResult<bool> {               // a cast answers in the type that it names
      let own = !matches!(e, Expr::Cast(_) | Expr::TryCast(_))                  // a cast below was done before this one
        && note(e, schema)?.is_some();                                          // DataFusion would hand the column's note on
      if own {                                                                  // the value comes from a column with an L type
        *to = Arc::new(Field::new("cast", to.data_type().clone(), true));       // the note ends here, and L still sees a cast of its column
      }                                                                         // a computed value keeps the type of the cast alone
      Ok(own)                                                                   // changed or not
    };                                                                          // the cast's data type is untouched
    let any = match &mut e {                                                    // the forms that compare or cast
      Expr::BinaryExpr(b) if b.op.supports_propagation() =>                     // =, <, IS DISTINCT FROM and the like
        align(vec![&mut b.left, &mut b.right], schema),                         // both sides get one type
      Expr::Between(b) =>                                                       // x BETWEEN low AND high
        align(vec![&mut b.expr, &mut b.low, &mut b.high], schema),              // all three get one type
      Expr::InList(l) => align(std::iter::once(l.expr.as_mut())                 // every item is compared with x, so all share a type
        .chain(&mut l.list).collect(), schema),                                 // x and every item of the list
      Expr::Cast(Cast { expr, field }) => {                                     // an explicit cast
        let from = expr.get_type(schema)?;                                      // what it casts
        let new = if is_uuid(field.data_type()) && is_text(&from) {             // CAST('...' AS uuid), read as PostgreSQL reads it
          Some(call("text_uuid", DataType::Utf8, DataType::FixedSizeBinary(16), // 32 digits to 16 bytes
            expr.as_ref().clone(), text_uuid))                                  // text that is no uuid is an error
        } else if is_text(field.data_type()) && is_uuid(&from) {                // CAST(id AS text), one spelling for every uuid
          Some(call("uuid_text", DataType::FixedSizeBinary(16), DataType::Utf8, // 16 bytes to digits
            expr.as_ref().clone(), uuid_text))                                  // spelled with four hyphens
        } else {                                                                // any other cast
          inf_lit(expr, field.data_type())                                      // DATE 'infinity', else unchanged
        };                                                                      // None keeps the cast, with its type as written
        if let Some(x) = new { return Ok(Transformed::yes(x)); }                // the call replaces the cast
        typed(expr, field)?                                                     // the type as written
      }                                                                         // a cast that became a call has returned already
      Expr::TryCast(TryCast { expr, field }) => typed(expr, field)?,            // the same, null on failure
      _ => false,                                                               // the rest is the planner's
    };                                                                          // false leaves the expression alone
    Ok(if any { Transformed::yes(e) } else { Transformed::no(e) })              // the changed operands sit in `e` already
  })                                                                            // names of the output are restored by the walk
}                                                                               // what is left has a rule in the planner

/// Pass a column on, or fail when it holds an infinity, or a time that no day has:
/// a minute, second or time of L is a count and may be 30:00 or -00:05.
fn finite_check(a: &ArrayRef) -> DfResult<ArrayRef> {                           // any of the four lanes below
  fn bad<A: ArrowPrimitiveType>(                                                // is there a value that must not pass
    a: &ArrayRef, inf: fn(A::Native) -> bool                                    // the column, and what is refused
  ) -> bool {                                                                   // true when a row that is not null has one
    let p = a.as_any().downcast_ref::<PrimitiveArray<A>>().unwrap();            // the lanes
    p.values().iter().fold(false, |b, &v| b | inf(v))                           // a fast look at everything, nulls included
      && p.iter().flatten().any(inf)                                            // only then one without the nulls
  }                                                                             // the slow second look happens only when the first finds something
  if matches!(a.data_type(), DataType::Time64(_))                               // a time of day
    && bad::<Time64NanosecondType>(a, |v| v.unsigned_abs() != INF               // infinities are looked for below
      && !(0..DAY_NS).contains(&v)) {                                           // SQL's TIME ends with the day
    return exec_err!(                                                           // it would come out as another time or as NULL
      "a time outside 00:00 to 24:00 cannot be cast, \
      computed with or passed to a function");                                  // the user has to deal with it first
  }                                                                             // what is left in range may still be infinite, see below
  let i64s = |v: i64| v.unsigned_abs() == INF;                                  // a 64-bit infinity
  let hit = match a.data_type() {                                               // by lane
    DataType::Date32 => bad::<Date32Type>(a, |v| v.unsigned_abs() == INF32),    // dates
    DataType::Time64(_) => bad::<Time64NanosecondType>(a, i64s),                // times
    DataType::Duration(_) => bad::<DurationNanosecondType>(a, i64s),            // timespans
    _ => bad::<TimestampNanosecondType>(a, i64s),                               // timestamps
  };                                                                            // the caller guards only these four
  if hit {                                                                      // some row is infinite
    return exec_err!(                                                           // it would come out as an ordinary value
      "an infinite date or time cannot be cast, \
      computed with or passed to a function");                                  // comparing it is still allowed
  }                                                                             // nulls do not count as infinite
  Ok(Arc::clone(a))                                                             // all finite
}                                                                               // no value is changed, only refused
/// A rule of the planner, after its own type rules and before it folds anything: arithmetic, casts, totals and functions
/// over dates and times refuse L's infinities, which they would read as ordinary values, in columns and constants alike.
#[derive(Debug)]                                                                // asked for by the planner
pub struct Finite;                                                              // it has no settings
impl AnalyzerRule for Finite {                                                  // run once for each statement
  fn name(&self) -> &str { "finite" }                                           // for its messages
  fn analyze(                                                                   // called by the planner
    &self, plan: LogicalPlan, _: &ConfigOptions                                 // no setting changes what it does
  ) -> DfResult<LogicalPlan> { finite(plan) }                                   // the plan with its checks
}                                                                               // it adds checks and never removes a node
pub fn finite(plan: LogicalPlan) -> DfResult<LogicalPlan> {                     // every type is final here
  const PASS: [&str; 10] = [                                                    // functions that only choose or collect values
    "plain", "coalesce", "nullif", "nvl", "nvl2", "greatest", "least",          // they return one argument unchanged
    "make_array", "named_struct", "struct"];                                    // or put them side by side
  let guard = |e: &mut Expr, schema: &DFSchema| {                               // one operand
    use DataType::{Date32, Duration, Time64, Timestamp};                        // the lanes with infinities
    let Ok(t) = e.get_type(schema) else { return false };                       // its type
    if !matches!(t, Date32 | Time64(TimeUnit::Nanosecond)                       // L's infinities exist in these two
      | Duration(TimeUnit::Nanosecond)                                          // a timespan
      | Timestamp(TimeUnit::Nanosecond, None)) { return false; }                // a timestamp; no other type needs a check
    *e = call("finite", t.clone(), t, std::mem::take(e), finite_check);         // checked while it runs; a finite constant is folded back
    true                                                                        // changed
  };                                                                            // false for a type without infinities
  let cast = |e: &mut Expr, to: &DataType, schema: &DFSchema| {                 // the operand of a cast
    e.get_type(schema).is_ok_and(|t| t != *to                                   // to its own type a value stays infinite, which is right
      || matches!(t, DataType::Time64(_))) && guard(e, schema)                  // but a time past the day is refused even so
  };                                                                            // numbers and texts pass without a check
  walk(plan, &|mut e, schema| {                                                 // constants too, before the planner folds them
    let any = match &mut e {                                                    // the forms that compute
      Expr::BinaryExpr(b) if b.op.is_numerical_operators() =>                   // arithmetic, such as a + b
        guard(&mut b.left, schema) | guard(&mut b.right, schema),               // both sides, whatever the first one says
      Expr::Cast(c) => cast(&mut c.expr, c.field.data_type(), schema),          // casts
      Expr::TryCast(c) => cast(&mut c.expr, c.field.data_type(), schema),       // TRY_CAST too: an infinity is an error there, not a NULL
      Expr::ScalarFunction(f)                                                   // a function of one row
        if f.name() != "finite" && !PASS.contains(&f.name()) =>                 // but not the check itself, nor one that only chooses
          f.args.iter_mut().fold(false, |any, a| guard(a, schema) | any),       // each argument
      Expr::AggregateFunction(f) if ["sum", "avg"].contains(&f.func.name()) =>  // totals; min and max may be infinite
        f.params.args.iter_mut().fold(false, |any, a| guard(a, schema) | any),  // what they add up
      Expr::WindowFunction(f) if ["sum", "avg"].contains(&f.fun.name()) =>      // running totals
        f.params.args.iter_mut().fold(false, |any, a| guard(a, schema) | any),  // the values of the window
      _ => false,                                                               // no other form is checked
    };                                                                          // comparisons, min and max know infinities by their order
    Ok(if any { Transformed::yes(e) } else { Transformed::no(e) })              // `any` is true if one operand got its check
  })                                                                            // the check has a name that the pass skips, so it is not checked again
}                                                                               // text to date is not covered: its result is what may be infinite

/// What is left for the engine after the pushdown: where it tells floats apart by their bits, -0 becomes 0 first. That is DISTINCT inside an
/// aggregate, nullif, CASE x WHEN, the keys of a window, and the keys of ORDER BY that have another key behind them to break a tie.
/// `early` is before the engine's rules, which compute constants: nullif(-0.0, 0). The other forms must wait, for L computes many of them itself.
pub fn one_zero(plan: LogicalPlan, early: bool) -> DfResult<LogicalPlan> {      // the plan that runs
  let zero = |a: &mut Expr, schema: &DFSchema| {                                // one value
    let zero = match a.get_type(schema) {                                       // the zero to add
      Ok(DataType::Float64) => lit(0f64),                                       // of a double precision
      Ok(DataType::Float32) => lit(0f32),                                       // of a real
      _ => return false                                                         // no other type has a -0
    };                                                                          // it has the operand's own type, so no cast is added
    *a = std::mem::take(a) + zero;                                              // every value but -0 stays
    true                                                                        // changed
  };                                                                            // it changes only the sign of a zero
  let plan = walk(plan, &|mut e, schema| {                                      // subqueries included
    let each = |es: &mut [Expr]| es.iter_mut()                                  // every expression of a list
      .fold(false, |any, a| zero(a, schema) | any);                             // whether one of them changed
    let any = match &mut e {                                                    // the forms that compare
      Expr::AggregateFunction(f) if !early && f.params.distinct =>              // such as count(DISTINCT x)
        each(&mut f.params.args),                                               // 0 and -0 are one value
      Expr::WindowFunction(f) if !early => {                                    // over a window
        let p = &mut f.params;                                                  // its parts
        each(&mut p.partition_by)                                               // which rows belong together
          | p.order_by.iter_mut()                                               // and which of them are peers
            .fold(false, |any, k| zero(&mut k.expr, schema) | any)              // by any of the keys
          | (p.distinct && each(&mut p.args))                                   // and which values count once
      }                                                                         // one changed key is enough
      Expr::ScalarFunction(f) if early && f.name() == "nullif" =>               // null when both are equal
        each(&mut f.args),                                                      // 0 equals -0
      Expr::Case(c) if early && c.expr.is_some() =>                             // CASE x WHEN a THEN ..
        c.expr.iter_mut()                                                       // x itself
          .chain(c.when_then_expr.iter_mut().map(|(w, _)| w))                   // and what it is compared with
          .fold(false, |any, a| zero(a, schema) | any),                         // so that -0 meets 0
      _ => false,                                                               // no comparison, or one by value
    };                                                                          // = and < already take both zeros as one
    Ok(if any { Transformed::yes(e) } else { Transformed::no(e) })              // the sum stands where the operand was
  })?;                                                                          // the sorts are nodes, not expressions, so they follow below
  if early { return Ok(plan); }                                                 // the sorts are not settled yet
  plan.transform_up_with_subqueries(|node| Ok(match node {                      // ORDER BY
    LogicalPlan::Sort(mut s) if s.expr.len() > 1 => {                           // the last key has no tie to break
      let (n, input) = (s.expr.len() - 1, Arc::clone(&s.input));                // the keys before it
      if s.expr[..n].iter_mut()                                                 // all keys but the last
        .fold(false, |any, k| zero(&mut k.expr, input.schema()) | any) {        // where 0 and -0 must tie
        Transformed::yes(LogicalPlan::Sort(s))                                  // sorted by the new keys
      } else { Transformed::no(LogicalPlan::Sort(s)) }                          // no key is a float
    }                                                                           // with one key, equal rows may come in any order
    node => Transformed::no(node),                                              // any other node
  })).data()                                                                    // the new plan
}                                                                               // the sorted rows keep their -0: only the keys were changed

// ── Arrow RecordBatches & Schemas -> L Table Builder ─────────────────────────

/// Materialize DataFusion output `RecordBatch`es into an owned L table (unkeyed
/// or keyed when `pk_cols` is non-empty, with optional `Attr::Sorted`).
pub fn batches_to_l_table_ext<'ctx>(                                            // the last step of a query
  ctx: &'ctx Ctx,                                                               // makes the new vectors in L
  schema: &SchemaRef,                                                           // the names and types of the answer
  batches: &[RecordBatch],                                                      // the rows, in as many parts as the workers made
  pk_cols: &[String],                                                           // names of the key columns; the schema has them first
  guid_cols: &HashSet<String>,                                                  // names of the columns declared UUID
  sorted_cols: &HashSet<String>,                                                // names of the columns to mark as sorted
) -> Result<(Val<'ctx>, usize, usize, usize), String> {                         // the table, its rows, its bytes, columns written in several ranges
  let total_rows: usize = batches.iter().map(RecordBatch::num_rows).sum();      // rows of all parts
  let num_cols = schema.fields().len();                                         // columns of the answer
  if num_cols == 0 {                                                            // rows without a column; an L table needs one
    let dummy = ctx                                                             // so it gets one that says nothing
      .fill::<i64, _>(total_rows, Attr::None, |dst| {                           // a long for each row
        dst.fill(0);                                                            // all of them 0
        Ok(())                                                                  // nothing can go wrong in here
      })                                                                        // the vector is full
      .map_err(|e| format!("materialize empty: {e}"))?;                         // such as no memory left
    let tbl = ctx                                                               // the table around it
      .table(&[(b"c0", dummy.as_ref())], 0)                                     // one column, named c0, and no key
      .map_err(|e| format!("materialize empty table: {e}"))?;                   // or L's reason why not
    return Ok((tbl, total_rows, 0, 0));                                         // it counts as no bytes
  }                                                                             // from here on there is at least one column

  let clean_names = dedup_col_names(schema);                                    // an L table needs a different name for each column

  let mut col_names: Vec<String> = Vec::with_capacity(num_cols);                // the final names
  let mut col_vals: Vec<Val<'ctx>> = Vec::with_capacity(num_cols);              // the vectors, in the same order
  let mut total_bytes = 0usize;                                                 // for the statistics of the query
  let mut parallel_cols = 0usize;                                               // how many columns more than one range was written for

  for ci in 0..num_cols {                                                       // in the order of the schema, where key columns come first
    let cname = &clean_names[ci];                                               // its name in the answer
    let field = schema.field(ci);                                               // its type and its notes
    let eff_dt = if guid_cols.contains(cname) {                                 // the exact name
      DataType::FixedSizeBinary(16)                                             // a guid of L
    } else {                                                                    // any other column
      field.data_type().clone()                                                 // has the type that the query gave it
    };                                                                          // a uuid may still come in another form, see materialize_guid
    let want_sorted = sorted_cols.contains(cname);                              // the exact name
    let col_arrays: Vec<ArrayRef> = batches                                     // this column of every part
      .iter()                                                                   // part after part
      .filter(|b| b.num_rows() > 0)                                             // a part without rows adds nothing
      .map(|b| Arc::clone(b.column(ci)))                                        // shared, not copied
      .collect();                                                               // together they have total_rows rows
    let (val, bytes, used_par) =                                                // the new vector and what it took
      arrow_col_to_l(ctx, &eff_dt, &col_arrays, total_rows, cname,              // all parts become one vector
        want_sorted, l_tag(field))?;                                            // of the L type it was read from, where there is one
    total_bytes += bytes;                                                       // add its size
    if used_par {                                                               // several ranges were written for it
      parallel_cols += 1;                                                       // one more of those
    }                                                                           // .sql.stat shows this figure
    col_names.push(cname.clone());                                              // its name in the table
    col_vals.push(val);                                                         // kept until the table holds it
  }                                                                             // names and vectors are in step

  let pairs: Vec<(&[u8], ValRef<'_>)> = col_names                               // what L wants: a name and a vector for each column
    .iter()                                                                     // borrowed as bytes, as table() takes them
    .zip(col_vals.iter())                                                       // each with its vector
    .map(|(n, v)| (n.as_bytes(), v.as_ref()))                                   // both only lent
    .collect();                                                                 // as one list
  let table = ctx                                                               // L puts the columns together
    .table(&pairs, pk_cols.len())                                               // the keys lead
    .map_err(|e| format!("materialize table: {e}"))?;                           // for example a key that L does not accept
  Ok((table, total_rows, total_bytes, parallel_cols))                           // the answer and its figures
}                                                                               // `col_vals` ends here; the table holds its own references

/// Build an empty 0-row typed L table (unkeyed or keyed) for `CREATE TABLE (...)`.
pub fn empty_schema_to_l_table<'ctx>(                                           // a table that has only columns
  ctx: &'ctx Ctx,                                                               // where the table is made
  schema: &SchemaRef,                                                           // the declared columns
  pk_cols: &[String],                                                           // the PRIMARY KEY
  guid_cols: &HashSet<String>,                                                  // the UUID columns
  sorted_cols: &HashSet<String>,                                                // the first column of ClickHouse's ORDER BY
) -> Result<Val<'ctx>, String> {                                                // the table, without a row
  let sym = |f: &Field| if is_text(f.data_type()) {                             // a declared text column holds symbols
    f.clone().with_metadata(sym_note())                                         // so it gets their note
  } else { f.clone() };                                                         // every other column as declared
  let schema: SchemaRef = Arc::new(arrow::datatypes::Schema::new(               // the same columns with those notes
    schema.fields().iter().map(|f| sym(f)).collect::<Vec<_>>()));               // in the same order
  let (tbl, _, _, _) =                                                          // only the table matters, there are no rows to count
    batches_to_l_table_ext(ctx, &schema, &[], pk_cols, guid_cols, sorted_cols)?;// no rows yet
  Ok(tbl)                                                                       // ready to be stored
}                                                                               // an INSERT finds the declared types in it

fn dedup_col_names(schema: &SchemaRef) -> Vec<String> {                         // SQL allows SELECT a, a; an L table does not
  let mut used: HashSet<String> = HashSet::with_capacity(schema.fields().len());// the names given so far
  let mut out = Vec::with_capacity(schema.fields().len());                      // one name for each column
  for (i, f) in schema.fields().iter().enumerate() {                            // so a repeated name keeps its form where it stands first
    let base = if f.name().is_empty() {                                         // a column without a name
      format!("c{i}")                                                           // is called after its place, from c0
    } else {                                                                    // the query or the user has named it
      f.name().clone()                                                          // keeps its name
    };                                                                          // numbers for doubles are put behind this name
    let mut cand = base.clone();                                                // the first choice, if it is free
    let mut suffix = 1usize;                                                    // the number to try next
    while !used.insert(cand.clone()) {                                          // as long as a column before it has that name
      cand = format!("{base}_{suffix}");                                        // a_1, a_2 and so on
      suffix += 1;                                                              // one higher for the next try
    }                                                                           // a free name was found
    out.push(cand);                                                             // it belongs to this column
  }                                                                             // a name made here may take that of a later column, which then gets a number
  out                                                                           // as many names as columns
}                                                                               // names that differ in case are different names in L

const MISFIT: &str = "the L type cannot hold a value exactly";                  // past its range, or finer than its unit
/// A new L vector written by `f`; an attribute the values do not have is dropped, and an error from `f` fails the query.
fn fill<'ctx, L: l::Pod>(                                                       // L is the lane type
  ctx: &'ctx Ctx,                                                               // where the vector is made
  n: usize,                                                                     // rows
  attr: Attr,                                                                   // the attribute wanted
  name: &str,                                                                   // the column, for messages
  f: impl Fn(&mut [L]) -> Result<(), &'static str>,                             // the writer, or why it cannot
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the vector, its bytes, and that one thread wrote it
  let build = |a: Attr| ctx.fill::<L, _>(n, a, |dst|                            // L gives the memory, `f` writes into it
    f(dst).map_err(|why| Error::new(Status::RANGE, why)));                      // a refused value fails this attempt
  let v = build(attr).or_else(|e|                                               // it also fails when the values do not have the attribute
    if matches!(attr, Attr::None) { Err(e) }                                    // none was wanted, so the values are at fault
    else { build(Attr::None) });                                                // the second attempt goes without
  Ok((v.map_err(|e| format!("materialize \"{name}\": {e}"))?,                   // the error names the column
    n * std::mem::size_of::<L>(), false))                                       // its size; one thread wrote it
}                                                                               // a value that is refused leaves no vector behind

fn fill_mapped<'ctx, A, L>(                                                     // lanes that go through a map
  ctx: &'ctx Ctx,                                                               // passed on to fill
  arrays: &[ArrayRef],                                                          // the column in parts, as the workers made them
  n: usize,                                                                     // rows
  attr: Attr,                                                                   // the attribute wanted
  null: L,                                                                      // what SQL's NULL is written as
  name: &str,                                                                   // the column, for the message of a value that does not fit
  f: impl Fn(A::Native) -> Option<L>,                                           // the value, or None when L cannot hold it
) -> Result<(Val<'ctx>, usize, bool), String>                                   // as fill
where                                                                           // what the types must be
  A: ArrowPrimitiveType,                                                        // its values are read as one slice
  L: l::Pod + PartialEq,                                                        // a plain L lane
{                                                                               // begin the map
  let blank = A::DATA_TYPE == DataType::UInt8;                                  // a byte has no null: 0x00 is a value too
  fill(ctx, n, attr, name, |dst: &mut [L]| {                                    // L's memory is filled without a vector in between
    let (mut ok, mut low, mut rest) = (true, false, dst);                       // all values fit; one would read as NULL; the rows still to write
    let mut put = |o: &mut L, v: A::Native| match f(v) {                        // one value that is not null
      Some(x) => { *o = x; low |= !blank & (x == null); }                       // the code of L's null is not free
      None => { *o = null; ok = false; }                                        // it does not fit
    };                                                                          // it only notes a fault, so the loop has no early exit
    for arr in arrays {                                                         // each batch
      let pa = arr.as_any().downcast_ref::<PrimitiveArray<A>>().unwrap();       // its lanes
      let (out, more) = std::mem::take(&mut rest).split_at_mut(pa.len());       // the slice of L's vector that this batch fills
      let rows = out.iter_mut().zip(pa.values());                               // each with its value
      match pa.nulls() {                                                        // every row is written, whatever was refused
        None => rows.for_each(|(o, &v)| put(o, v)),                             // values only
        Some(z) => rows.zip(z).for_each(|((o, &v), some)|                       // values and nulls
          if some { put(o, v) } else { *o = null }),                            // SQL's null becomes L's
      }                                                                         // `out` is full
      rest = more;                                                              // next batch
    }                                                                           // `rest` is empty when the lengths add up
    match (ok, low) {                                                           // refuse the whole column if one value is refused
      (true, false) => Ok(()),                                                  // every value is there
      (_, true) => Err("out of range, because the lowest one is L's null"),     // it would silently turn into NULL
      _ => Err(MISFIT)                                                          // another value did not fit
    }                                                                           // the reason goes into the message
  })                                                                            // the vector, or the error with the column's name
}                                                                               // a vector of L's own type, all of it checked

fn arrow_col_to_l<'ctx>(                                                        // one column of the answer, by its type
  ctx: &'ctx Ctx,                                                               // where the new vector is made
  dt: &DataType,                                                                // the type of the answer, or uuid where that was declared
  arrays: &[ArrayRef],                                                          // the column in parts, in the order of the rows
  total_rows: usize,                                                            // rows of all parts together
  name: &str,                                                                   // the name of the column, for errors
  want_sorted: bool,                                                            // mark it as sorted, if it is
  tag: u8,                                                                      // the L type letter the values were read from, blank if none
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the vector, its bytes, whether several ranges wrote it
  let attr = if want_sorted { Attr::Sorted } else { Attr::None };               // L checks the claim before it accepts it
  match dt {                                                                    // by the type in the answer
    DataType::Null => {                                                         // SELECT NULL
      fill(ctx, total_rows, Attr::None, name, |dst: &mut [i64]| {               // an untyped NULL is a long null
        dst.fill(i64::MIN);                                                     // the smallest long is L's null
        Ok(())                                                                  // an untyped NULL always has a form
      })                                                                        // the vector is made
    }                                                                           // its L type stays long, for nothing says more
    DataType::Boolean => {                                                      // a condition, or a boolean column
      fill(ctx, total_rows, attr, name, |dst: &mut [Bool]| {                    // L's boolean has no null: it reads 0b
        let mut pos = 0;                                                        // rows written
        for a in arrays {                                                       // each batch
          let ba = a.as_any().downcast_ref::<BooleanArray>().unwrap();          // its bits
          for i in 0..ba.len() {                                                // bit by bit, for value and null lie in two bitmaps
            dst[pos] = Bool::from(!ba.is_null(i) && ba.value(i));               // true only when true
            pos += 1;                                                           // on to the next lane of `dst`
          }                                                                     // `pos` is where the next part begins
        }                                                                       // total_rows bytes were written
        Ok(())                                                                  // a boolean always has a form in L
      })                                                                        // the booleans are made
    }                                                                           // NULL has become false
    DataType::UInt8 => fill_mapped::<UInt8Type, _>(ctx, arrays, total_rows,     // a byte on both sides
      attr, 0u8, name, Some),                                                   // NULL becomes 0x00
    DataType::Int8 => {                                                         // L has no type for a signed byte
      fill_mapped::<Int8Type, i16>(ctx, arrays, total_rows, attr, i16::MIN,     // so it becomes a short
        name, |v| Some(v as i16))                                               // which holds each of them
    }                                                                           // it comes back to SQL as SMALLINT, not as TINYINT
    DataType::Int16 => fill_mapped::<Int16Type, _>(ctx, arrays, total_rows,     // a short on both sides
      attr, i16::MIN, name, Some),                                              // -32768 itself is refused
    DataType::UInt16 => {                                                       // two bytes without a sign, which L does not have
      fill_mapped::<UInt16Type, i32>(ctx, arrays, total_rows, attr, i32::MIN,   // the next wider type is int
        name, |v| Some(v as i32))                                               // 65,535 fits
    }                                                                           // a zero stays apart from NULL, which is int's null
    DataType::Int32 => fill_mapped::<Int32Type, _>(ctx, arrays, total_rows,     // an int on both sides
      attr, i32::MIN, name, Some),                                              // -2^31 itself is refused
    DataType::UInt32 => {                                                       // four bytes without a sign
      fill_mapped::<UInt32Type, i64>(ctx, arrays, total_rows, attr, i64::MIN,   // the next wider type is long
        name, |v| Some(v as i64))                                               // every value fits
    }                                                                           // a query over the stored column sees BIGINT
    DataType::Int64 => fill_mapped::<Int64Type, _>(ctx, arrays, total_rows,     // a long on both sides
      attr, i64::MIN, name, Some),                                              // -2^63 itself is refused
    DataType::UInt64 => fill_mapped::<UInt64Type, i64>(                         // no L type is wide enough for all of them
      ctx,                                                                      // for the new vector
      arrays,                                                                   // the numbers, part by part
      total_rows,                                                               // how many there are
      attr,                                                                     // sorted or not, as asked
      i64::MIN,                                                                 // where the row is NULL
      name,                                                                     // for the error text
      |v| i64::try_from(v).ok(),                                                // past L's long is refused
    ),                                                                          // 2^63 and above fail the query instead of turning negative
    DataType::Float16 => cast_and_materialize(ctx, arrays, &DataType::Float32,  // L has no 16-bit float
      total_rows, name, want_sorted, tag),                                      // a real holds each of them exactly
    DataType::Float32 => fill_mapped::<Float32Type, _>(ctx, arrays, total_rows, // a real on both sides
      attr, NF32, name, Some),                                                  // NULL becomes NaN
    DataType::Float64 => fill_mapped::<Float64Type, _>(ctx, arrays, total_rows, // a float on both sides
      attr, NF64, name, Some),                                                  // null and NaN are one value in L
    DataType::Decimal128(_, scale) => {                                         // an exact decimal, held as a whole number
      let div = 10f64.powi(*scale as i32);                                      // 1.23 is held as 123 with two digits, so divide by 100
      let v = ctx                                                               // a vector of floats
        .fill::<f64, _>(total_rows, Attr::None, |dst| {                         // without an attribute, whatever was asked
          let mut pos = 0;                                                      // the row to write
          for a in arrays {                                                     // every part of the column
            let pa = a.as_any().downcast_ref::<Decimal128Array>().unwrap();     // its whole numbers
            for i in 0..pa.len() {                                              // one after the other
              dst[pos] = if pa.is_null(i) {                                     // the null of SQL
                NF64                                                            // is the null float
              } else {                                                          // any other decimal
                (pa.value(i) as f64) / div                                      // the float beside it; past about 15 digits it is rounded
              };                                                                // the row is written
              pos += 1;                                                         // on to the next
            }                                                                   // `pos` runs on into the next part
          }                                                                     // every float is written
          Ok(())                                                                // a float has room for every decimal
        })                                                                      // the vector is complete
        .map_err(|e| format!("materialize {name}: {e}"))?;                      // L's reason, with the column
      Ok((v, total_rows * 8, false))                                            // 8 bytes for each row, written by one thread
    }                                                                           // past 38 digits the case below applies
    DataType::Decimal256(_, _) => {                                             // a decimal of up to 76 digits
      cast_and_materialize(ctx, arrays, &DataType::Float64, total_rows,         // it becomes a float as well
        name, want_sorted, tag)                                                 // rounded to what a float can say
    }                                                                           // more than 15 or so digits do not survive the trip
    DataType::Date32 if tag == b'm' => {                                        // first days, read from months
      fill_mapped::<Date32Type, Month>(ctx, arrays, total_rows, attr,           // so they become months again
        Month(i32::MIN), name, |d| day_month(d).map(Month))                     // a day inside a month is refused
    }                                                                           // any other date is a plain one
    DataType::Date32 => fill_mapped::<Date32Type, Date>(ctx, arrays, total_rows,// days since 1970
      attr, Date(i32::MIN), name, |d| day(d, -i64::from(DAY2000)).map(Date)),   // become days since 2000
    DataType::Date64 => cast_and_materialize(ctx, arrays, &DataType::Date32,    // a date held in milliseconds
      total_rows, name, want_sorted, tag),                                      // as whole days
    DataType::Timestamp(TimeUnit::Nanosecond, _) if tag == b'z' => {            // instants a datetime has
      fill_mapped::<TimestampNanosecondType, Datetime>(ctx, arrays, total_rows, // so they become datetimes again
        attr, Datetime(NF64), name, |v| ts_z(v).map(Datetime))                  // an instant between two datetimes is refused
    }                                                                           // the next case is the usual timestamp
    DataType::Timestamp(TimeUnit::Nanosecond, _) =>                             // the usual precision
      fill_mapped::<TimestampNanosecondType, Timestamp>(ctx, arrays, total_rows,// nanoseconds since 1970
        attr, Timestamp(i64::MIN), name, |v| shift(v, -NS2000).map(Timestamp)), // become nanoseconds since 2000
    DataType::Timestamp(TimeUnit::Microsecond, _) =>                            // six digits of a second
      fill_mapped::<TimestampMicrosecondType, Timestamp>(ctx, arrays,           // L's timestamp has nine
        total_rows, attr, Timestamp(i64::MIN), name, |v| stamp(v, 1_000)),      // times 1,000, refused past the year 2262
    DataType::Timestamp(TimeUnit::Millisecond, _) =>                            // three digits of a second
      fill_mapped::<TimestampMillisecondType, Timestamp>(ctx, arrays,           // the same instants, finer unit
        total_rows, attr, Timestamp(i64::MIN), name, |v| stamp(v, MS_NS)),      // times 1,000,000
    DataType::Timestamp(TimeUnit::Second, _) =>                                 // whole seconds
      fill_mapped::<TimestampSecondType, Timestamp>(ctx, arrays, total_rows,    // no fraction to keep
        attr, Timestamp(i64::MIN), name, |v| stamp(v, SEC_NS)),                 // times 1,000,000,000
    DataType::Time64(TimeUnit::Nanosecond) => {                                 // SQL TIME
      macro_rules! unit { ($l:ident, $by:expr) => {                             // one L type and its unit in nanoseconds
        fill_mapped::<Time64NanosecondType, $l>(ctx, arrays, total_rows, attr,  // a column of that type
          $l(i32::MIN), name, |v| narrow(v, $by).map($l))                       // only whole units of it
      } }                                                                       // a macro, because the L type itself changes
      match tag {                                                               // the plan decides, never the values
        b'u' => unit!(Minute, MIN_NS),                                          // a minute column
        b'v' => unit!(Second, SEC_NS),                                          // a second column
        b't' => unit!(Time, MS_NS),                                             // a time column, or TIME(3)
        _ => fill_mapped::<Time64NanosecondType, Timespan>(ctx, arrays,         // a computed time
          total_rows, attr, Timespan(i64::MIN), name, |v| Some(Timespan(v))),   // as a timespan, which keeps every digit
      }                                                                         // an unknown letter means that the time was computed
    }                                                                           // no time of day reaches L without its unit being chosen
    DataType::Time32(_) => cast_and_materialize(ctx, arrays,                    // seconds or milliseconds
      &DataType::Time64(TimeUnit::Nanosecond), total_rows, name, want_sorted,   // the unit of the case above
      b't'),                                                                    // no finer than L's time, so it becomes one
    DataType::Time64(_) => cast_and_materialize(ctx, arrays,                    // microseconds
      &DataType::Time64(TimeUnit::Nanosecond), total_rows, name, want_sorted,   // one unit for all times
      tag),                                                                     // the L type stays what the plan says
    DataType::Duration(TimeUnit::Nanosecond) =>                                 // a timespan in both
      fill_mapped::<DurationNanosecondType, Timespan>(ctx, arrays, total_rows,  // copied as it is
        attr, Timespan(i64::MIN), name, |v| Some(Timespan(v))),                 // only the smallest value is refused: it is null
    DataType::Duration(_) => cast_and_materialize(ctx, arrays,                  // a coarser length of time
      &DataType::Duration(TimeUnit::Nanosecond), total_rows, name, want_sorted, // in nanoseconds
      tag),                                                                     // too long for 64 bits is an error
    DataType::Interval(IntervalUnit::MonthDayNano) => {                         // a SQL INTERVAL: months, days and nanoseconds apart
      fill_mapped::<IntervalMonthDayNanoType, Timespan>(                        // L has one number for a length of time
        ctx, arrays, total_rows, Attr::None, Timespan(i64::MIN), name,          // never marked as sorted
        |iv| {                                                                  // one interval
          if iv.months != 0 { return None; }                                    // a month has no fixed length
          i64::from(iv.days).checked_mul(DAY_NS)?                               // the days in nanoseconds
            .checked_add(iv.nanoseconds).map(Timespan)                          // and the time; a sum past 64 bits is refused
        },                                                                      // the unit is nanoseconds from here on
      )                                                                         // none is marked as sorted, so no second attempt is needed
    }                                                                           // an interval with months is refused, not guessed at
    DataType::Interval(_) => cast_and_materialize(                              // Arrow's two shorter forms of an interval
      ctx,                                                                      // for the vector to be made
      arrays,                                                                   // every part of the column
      &DataType::Interval(IntervalUnit::MonthDayNano),                          // the form that has all three
      total_rows,                                                               // rows in all parts
      name,                                                                     // for a message
      false,                                                                    // it is not marked as sorted
      tag,                                                                      // as given
    ),                                                                          // the arm above does the work, after the cast
    DataType::FixedSizeBinary(16) =>                                            // a UUID
      materialize_guid(ctx, arrays, total_rows, name),                          // becomes a guid
    DataType::Binary                                                            // BYTEA in any of its forms
    | DataType::LargeBinary                                                     // with long offsets
    | DataType::BinaryView                                                      // as views
    | DataType::FixedSizeBinary(_) =>                                           // of a fixed length other than 16
      materialize_binary(ctx, arrays, total_rows, name),                        // a list of byte vectors
    DataType::Utf8                                                              // text with short offsets
    | DataType::LargeUtf8                                                       // text with long offsets
    | DataType::Utf8View                                                        // text as views
    | DataType::Dictionary(_, _) if is_text(dt) => match tag {                  // a dictionary of numbers falls through to a case below
      b'c' => materialize_chars(ctx, arrays, total_rows, name),                 // single characters, read from a char column
      b's' => materialize_symbols(ctx, dt, arrays, total_rows, name, attr),     // text for a symbol column; an INSERT may bring new names
      _ => materialize_strings(ctx, arrays, total_rows, name),                  // computed text is never interned
    },                                                                          // the letter decides, so an empty answer has the same type
    DataType::List(inner) => materialize_list(ctx, inner.data_type(), arrays,   // an ARRAY
      total_rows, name, tag),                                                   // a list of L with one vector per row
    DataType::LargeList(inner) | DataType::FixedSizeList(inner, _) =>           // the other two layouts of an ARRAY
      cast_and_materialize(                                                     // are brought into the usual one
      ctx,                                                                      // for the vectors of the rows
      arrays,                                                                   // the arrays of each part
      &DataType::List(Arc::clone(inner)),                                       // the same items, with 32-bit offsets
      total_rows,                                                               // as many as before
      name,                                                                     // named if a row is refused
      false,                                                                    // a list has no order to mark
      tag,                                                                      // as given
    ),                                                                          // both end up in the arm for List above
    DataType::Dictionary(_, v) => cast_and_materialize(ctx, arrays, v,          // coded values that are not text
      total_rows, name, want_sorted, tag),                                      // such as the lengths of symbols; decoded first
    DataType::Struct(fields) =>                                                 // L has no such column, so each row stands alone
      materialize_struct(ctx, fields, arrays, total_rows, name),                // becomes a list of dictionaries
    _ => cast_and_materialize(ctx, arrays, &DataType::Utf8, total_rows, name,   // any type that has no case above
      want_sorted, tag),                                                        // is shown as text, if it has one
  }                                                                             // the arms that cast come back here with a simpler type
}                                                                               // each arm gives one row in L for each row of the answer

fn cast_and_materialize<'ctx>(                                                  // for a type that L does not have itself
  ctx: &'ctx Ctx,                                                               // where the vector will be made
  arrays: &[ArrayRef],                                                          // the values in their present type
  target: &DataType,                                                            // the nearest type that has an own case
  total_rows: usize,                                                            // how many rows they have
  name: &str,                                                                   // the name in the answer
  want_sorted: bool,                                                            // whether to mark it as sorted
  tag: u8,                                                                      // passed on
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // as arrow_col_to_l answers
  let mut casted = Vec::with_capacity(arrays.len());                            // the same parts in the new type
  for a in arrays {                                                             // part by part
    casted.push(cast(a.as_ref(), target)                                        // a value that does not fit fails the query
      .map_err(|e| format!("materialize \"{name}\": {e}"))?);                   // and names the column
  }                                                                             // all parts are converted
  arrow_col_to_l(ctx, target, &casted, total_rows, name, want_sorted, tag)      // in its new type
}                                                                               // the cast needs memory for a second copy of the column

/// Text columns as plain Utf8, whatever their layout.
fn as_utf8(                                                                     // so that only one layout has to be read
  arrays: &[ArrayRef], name: &str                                               // the parts of the column, and its name
) -> Result<Vec<StringArray>, String> {                                         // one array per batch
  let one = |a: &ArrayRef| cast(a, &DataType::Utf8)                             // no copy when it is that already
    .map(|a| a.as_any().downcast_ref::<StringArray>().unwrap().clone());        // the clone shares the text
  arrays.iter().map(one).collect::<Result<_, _>>()                              // every part, or the first failure
    .map_err(|e| format!("materialize {name}: {e}"))                            // with the column
}                                                                               // the names of the symbols are written out in full here
/// A char column as an L char vector; null is the blank.
fn materialize_chars<'ctx>(                                                     // for a column that the query returns as it is
  ctx: &'ctx Ctx, arrays: &[ArrayRef], n: usize, name: &str                     // where, the text, its rows and its name
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the char vector and its figures
  let text = as_utf8(arrays, name)?;                                            // kept while their characters are read
  fill(ctx, n, Attr::None, name, |dst: &mut [Char]| {                           // one byte a row goes straight into L's vector
    for (o, s) in dst.iter_mut().zip(text.iter().flatten()) {                   // null and text alike
      *o = match s.unwrap_or("").as_bytes() {                                   // one character for one row
        [] => Char(b' '),                                                       // null and the empty text are the blank
        [c] => Char(*c),                                                        // the character itself
        _ => return Err(MISFIT)                                                 // a longer text has no place in a char
      };                                                                        // `o` is one lane of the new vector
    }                                                                           // as many lanes as rows
    Ok(())                                                                      // all fit
  })                                                                            // L takes the finished vector
}                                                                               // a plain char vector, never a string
/// Text as L strings, a list of char vectors; null is the empty string.
fn materialize_strings<'ctx>(                                                   // for text that the query has computed
  ctx: &'ctx Ctx, arrays: &[ArrayRef], n: usize, name: &str                     // where, the text, its rows, its name
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the list, its bytes, one thread
  let text = as_utf8(arrays, name)?;                                            // the characters are copied from here, string by string
  let (mut items, mut bytes) = (Vec::with_capacity(n), 0);                      // one vector per row
  for s in text.iter().flatten() {                                              // one string for each, also for an empty one
    let b = s.unwrap_or("").as_bytes();                                         // an empty string for NULL, as L has no null string
    let c = unsafe {                                                            // SAFETY: Char is one transparent byte
      std::slice::from_raw_parts(b.as_ptr().cast::<Char>(), b.len())            // the same bytes as characters of L
    };                                                                          // it lives only until L has copied it
    items.push(ctx.array(c, Attr::None)                                         // a char vector
      .map_err(|e| format!("materialize {name}: {e}"))?);                       // most likely no memory
    bytes += b.len();                                                           // for the statistics
  }                                                                             // `items` keeps every string alive for the list
  let refs: Vec<ValRef<'_>> = items.iter().map(Val::as_ref).collect();          // borrowed for the list
  Ok((ctx.list(&refs)                                                           // the column, one string in each row
    .map_err(|e| format!("materialize {name}: {e}"))?, bytes, false))           // with the bytes of its letters
}                                                                               // the strings are L's own; `text` may go

/// Uuids as L guids; null is the null guid.
fn materialize_guid<'ctx>(                                                      // UUID on its way back to L
  ctx: &'ctx Ctx, arrays: &[ArrayRef], n: usize, name: &str                     // where, the uuids, how many, their name
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the guid vector and its figures
  let own = arrays.iter()                                                       // a column declared UUID may come in another form
    .map(|a| cast(a, &DataType::FixedSizeBinary(16)))                           // all in sixteen bytes
    .collect::<Result<Vec<_>, _>>()                                             // or the first that cannot be
    .map_err(|e| format!("materialize {name}: {e}"))?;                          // and which column that was
  fill(ctx, n, Attr::None, name, |dst: &mut [Guid]| {                           // L's guid lanes, filled here
    let rows = own.iter()                                                       // each part
      .flat_map(|a| a.as_any().downcast_ref::<FixedSizeBinaryArray>().unwrap());// and in it each row, null or bytes
    for (o, v) in dst.iter_mut().zip(rows) {                                    // row by row
      *o = Guid(v.map_or([0; 16], |b| b.try_into().unwrap()));                  // L's null guid is all zeros
    }                                                                           // lanes and rows have the same number
    Ok(())                                                                      // the cast above has checked the lengths
  })                                                                            // no attribute, so only memory can be the fault
}                                                                               // the same 16 bytes that the bridge lends to SQL

fn materialize_binary<'ctx>(                                                    // BYTEA becomes a list of byte vectors
  ctx: &'ctx Ctx,                                                               // it makes the vectors and the list
  arrays: &[ArrayRef],                                                          // the byte strings, part by part
  total_rows: usize,                                                            // how many rows to expect
  name: &str,                                                                   // the column that is written
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the list, its bytes, and false: one thread
  let mut items: Vec<Val<'ctx>> = Vec::with_capacity(total_rows);               // the vector of each row
  let mut bytes_written = 0usize;                                               // the length of all of them
  for a in arrays {                                                             // each part in order
    let a = cast(a, &DataType::Binary)                                          // one layout for all forms of BYTEA
      .map_err(|e| format!("materialize bin {name}: {e}"))?;                    // 2 GB or more in one part cannot be cast
    for v in a.as_any().downcast_ref::<BinaryArray>().unwrap() {                // null or the bytes of one row
      let slice = v.unwrap_or(&[]);                                             // null is the empty byte vector
      bytes_written += slice.len();                                             // count this row
      items.push(                                                               // rows of all parts end up in one list
        ctx.array(slice, Attr::None)                                            // a byte vector of its own
          .map_err(|e| format!("materialize bin {name}: {e}"))?,                // or L had no memory for it
      );                                                                        // the row is stored
    }                                                                           // the cast copy of this part is dropped
  }                                                                             // a row's place in `items` is its row number
  let refs: Vec<ValRef<'_>> = items.iter().map(Val::as_ref).collect();          // the list only needs to see them
  let lv = ctx                                                                  // the column itself
    .list(&refs)                                                                // a general list of the vectors
    .map_err(|e| format!("materialize bin list {name}: {e}"))?;                 // or the reason why there is none
  Ok((lv, bytes_written, false))                                                // written by this thread alone
}                                                                               // an L column of type X

fn materialize_symbols<'ctx>(                                                   // for text that belongs in a symbol column
  ctx: &'ctx Ctx,                                                               // it interns the names
  dt: &DataType,                                                                // the layout the text came in
  arrays: &[ArrayRef],                                                          // the text, coded or plain
  total_rows: usize,                                                            // the length of the new vector
  name: &str,                                                                   // used in errors only
  attr: Attr,                                                                   // sorted, if that was asked
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the symbols, their bytes, whether several ranges wrote them
  if total_rows == 0 {                                                          // as for a new table
    let v = ctx                                                                 // an empty vector still has a type
      .array(&[Sym::new(b""); 0], attr)                                         // no symbol, with the attribute
      .or_else(|_| ctx.array(&[Sym::new(b""); 0], Attr::None))                  // or without it
      .map_err(|e| format!("materialize sym {name}: {e}"))?;                    // not even that was possible
    return Ok((v, 0, false));                                                   // no letters, and no range was written
  }                                                                             // the long and the short way below have at least one row

  let mut owned_casts: Vec<ArrayRef> = Vec::new();                              // the parts that had to change their layout
  let needs_cast = !matches!(dt, DataType::Dictionary(k, v)                     // the layout symbols come in from L is read as it is
    if **k == DataType::Int32 && **v == DataType::Utf8);                        // every other one becomes plain text
  let use_arrays: &[ArrayRef] = if needs_cast {                                 // the parts to read below
    for a in arrays {                                                           // all have the same type
      owned_casts.push(                                                         // kept, because the names below point into them
        cast(a.as_ref(), &DataType::Utf8)                                       // as plain text
          .map_err(|e| format!("materialize dict {name}: {e}"))?,               // text that is too long for one array
      );                                                                        // the part is converted
    }                                                                           // as many parts as before, all plain text
    &owned_casts                                                                // read the converted ones
  } else {                                                                      // nothing to convert
    arrays                                                                      // read what came
  };                                                                            // only two layouts are left to read

  let mut slices: Vec<&[u8]> = Vec::with_capacity(total_rows);                  // the letters of each row, not copied
  let mut byte_sum = 0usize;                                                    // the size of all names
  for a in use_arrays {                                                         // each part of the column
    match a.data_type() {                                                       // in one of two layouts
      DataType::Utf8 => {                                                       // plain text
        let sa = a.as_any().downcast_ref::<StringArray>().unwrap();             // as text; the null flags are asked row by row
        for i in 0..sa.len() {                                                  // from the first row on
          let b = if sa.is_null(i) { b"" } else { sa.value(i).as_bytes() };     // null is the empty symbol
          byte_sum += b.len();                                                  // the size of this name
          slices.push(b);                                                       // its place is that of its row
        }                                                                       // one push a row, or the lengths would not agree
      }                                                                         // `sa` borrowed its text from a part that outlives `slices`
      DataType::Dictionary(_, _) => {                                           // each distinct text once
        let da = a.as_any()                                                     // the coded rows
          .downcast_ref::<DictionaryArray<Int32Type>>().unwrap();               // the only coded layout that comes here
        let vals = da.values().as_any().downcast_ref::<StringArray>().unwrap(); // the texts they stand for
        let keys = da.keys();                                                   // which text each row has
        for i in 0..da.len() {                                                  // row by row
          let b = if da.is_null(i) {                                            // a null row
            b""                                                                 // becomes the empty symbol
          } else {                                                              // a row with a text
            let k = keys.value(i) as usize;                                     // where that text is
            if vals.is_null(k) { b"" } else { vals.value(k).as_bytes() }        // a text of the dictionary may be null too
          };                                                                    // the name is known
          byte_sum += b.len();                                                  // added to the total
          slices.push(b);                                                       // in the order of the table
        }                                                                       // the text is looked up by key, never copied
      }                                                                         // one text may have been pushed many times
      _ => unreachable!(),                                                      // every other layout was converted above
    }                                                                           // `slices` has a name for each row so far
  }                                                                             // all names point into `use_arrays`

  if total_rows >= PARALLEL_MAT_THRESHOLD {                                     // long enough to share among L's threads
    let writer = ctx                                                            // a vector that several threads may fill
      .build::<Sym>(Build::Fixed(total_rows), Attr::None)                       // of known length; no attribute is claimed on this way
      .map_err(|e| format!("materialize sym build {name}: {e}"))?;              // L could not begin it
    let grain = writer.grain().max(1);                                          // rows that one write must cover, as L asks
    let par_used = AtomicUsize::new(0);                                         // how many ranges were written
    ctx.pfor(total_rows, grain, |range| {                                       // each range on some thread
      par_used.fetch_add(1, Relaxed);                                           // one more range
      let chunk: Vec<Sym<'_>> = slices[range.start..range.end]                  // the rows of this range
        .iter()                                                                 // each name
        .map(|b| Sym::new(b))                                                   // as a symbol for L
        .collect();                                                             // together, for one write
      writer.write(range.start, &chunk)                                         // L interns the names and stores them
    })                                                                          // an error in one range ends the others
    .map_err(|e| format!("materialize sym pfor {name}: {e}"))?;                 // the first range that failed
    let val = writer                                                            // all ranges are written
      .seal()                                                                   // now it is an ordinary vector
      .map_err(|e| format!("materialize sym seal {name}: {e}"))?;               // L refuses one with a gap
    return Ok((val, byte_sum + total_rows * 8,                                  // the letters, and 8 bytes a row
      par_used.load(Relaxed) > 1));                                             // more than one range was written
  }                                                                             // a column below the threshold is not worth the threads

  let syms: Vec<Sym<'_>> = slices.into_iter().map(Sym::new).collect();          // a short column is done in one go
  let val = ctx                                                                 // the vector of symbols
    .array(&syms, attr)                                                         // with the attribute that was asked for
    .or_else(|_| ctx.array(&syms, Attr::None))                                  // the names are not sorted after all
    .map_err(|e| format!("materialize sym {name}: {e}"))?;                      // why L made neither
  Ok((val, byte_sum + total_rows * 8, false))                                   // letters and rows, one thread
}                                                                               // L has its own copy of every name now

fn materialize_list<'ctx>(                                                      // an ARRAY becomes a list of vectors
  ctx: &'ctx Ctx,                                                               // for each row's vector and for the list
  inner_dt: &DataType,                                                          // the type of the items
  arrays: &[ArrayRef],                                                          // the arrays of every part
  total_rows: usize,                                                            // rows of the whole column
  name: &str,                                                                   // the column's name, for its items too
  tag: u8,                                                                      // the column's letter, a capital for a list of vectors
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the list and its size
  let tag = if tag.is_ascii_uppercase() { tag.to_ascii_lowercase() }            // J, vectors of longs: the items are j
    else { b' ' };                                                              // the items were computed, so no letter holds
  let mut items: Vec<Val<'ctx>> = Vec::with_capacity(total_rows);               // one vector for each row
  let mut total_bytes = 0usize;                                                 // the size of all vectors
  for a in arrays {                                                             // every part in order
    let la = a                                                                  // the rows of this part
      .as_any()                                                                 // the array as its own type
      .downcast_ref::<ListArray>()                                              // it must be an ARRAY
      .ok_or_else(|| format!("materialize list {name}: type mismatch"))?;       // a fault of the plan, not of the data
    for i in 0..la.len() {                                                      // all its rows
      if la.is_null(i) {                                                        // a NULL in place of an array
        let (v, b, _) =                                                         // an empty item keeps its type
          arrow_col_to_l(ctx, inner_dt, &[], 0, name, false, tag)?;             // L has no null list, so it is an empty one
        total_bytes += b;                                                       // nothing, for it is empty
        items.push(v);                                                          // the empty vector is the row
      } else {                                                                  // a row with an array
        let elem = la.value(i);                                                 // its items, not copied
        let dt = elem.data_type().clone();                                      // as the row has them
        let n = elem.len();                                                     // how many items
        let (v, b, _) = arrow_col_to_l(ctx, &dt, &[elem], n, name, false, tag)?;// made like a column of its own
        total_bytes += b;                                                       // the size of this vector
        items.push(v);                                                          // the vector is the row
      }                                                                         // null rows and empty arrays look the same in L
    }                                                                           // the offsets of this part are used up
  }                                                                             // `items` has as many vectors as the column has rows
  let refs: Vec<ValRef<'_>> = items.iter().map(Val::as_ref).collect();          // lent to L while it makes the list
  let lv = ctx                                                                  // the list of vectors
    .list(&refs)                                                                // one item for each row
    .map_err(|e| format!("materialize list {name}: {e}"))?;                     // or L's own error
  Ok((lv, total_bytes, false))                                                  // its size; one thread made it
}                                                                               // a row that was NULL cannot be told from an empty array

fn materialize_struct<'ctx>(                                                    // one dictionary for each row
  ctx: &'ctx Ctx,                                                               // makes the dictionaries
  fields: &Fields,                                                              // the names and types inside the STRUCT
  arrays: &[ArrayRef],                                                          // the structs of every part
  total_rows: usize,                                                            // how many dictionaries
  name: &str,                                                                   // the column that holds them
) -> Result<(Val<'ctx>, usize, bool), String> {                                 // the list and the size of its values
  if total_rows == 0 {                                                          // no row, so no dictionary
    let empty = ctx                                                             // the column is an empty list
      .list(&[])                                                                // with no item
      .map_err(|e| format!("materialize struct {name}: {e}"))?;                 // L could not even make that
    return Ok((empty, 0, false));                                               // of no size
  }                                                                             // the struct arrays can be read: there is a first row
  let mut col_names = Vec::with_capacity(fields.len());                         // the names inside the STRUCT
  let mut col_vals = Vec::with_capacity(fields.len());                          // one vector for each name
  let mut total_bytes = 0usize;                                                 // the size of these vectors
  for (fi, fld) in fields.iter().enumerate() {                                  // first name by name, as columns
    let sub_arrs: Vec<ArrayRef> = arrays                                        // the values under this name
      .iter()                                                                   // of every part
      .map(|a| {                                                                // one part
        let sa = a.as_any().downcast_ref::<StructArray>().unwrap();             // its structs
        Arc::clone(sa.column(fi))                                               // the values of this name in all its rows
      })                                                                        // a null struct is not looked at: its fields count as they are
      .collect();                                                               // part after part, as before
    let (v, b, _) =                                                             // the vector of this name
      arrow_col_to_l(ctx, fld.data_type(), &sub_arrs, total_rows, fld.name(),   // converted like any column
        false, l_tag(fld))?;                                                    // of the L type it was read from
    total_bytes += b;                                                           // its share of the size
    col_names.push(fld.name().clone());                                         // the same name in L
    col_vals.push(v);                                                           // one vector under each name
  }                                                                             // vector k belongs to name k
  let syms: Vec<Sym<'_>> = col_names.iter()                                     // the names inside the STRUCT
    .map(|s| Sym::new(s.as_bytes())).collect();                                 // as symbols
  let keys_val = ctx                                                            // all rows share these keys
    .array(&syms, Attr::None)                                                   // a symbol vector
    .map_err(|e| format!("materialize struct {name} keys: {e}"))?;              // the keys could not be made
  let mut row_dicts = Vec::with_capacity(total_rows);                           // the rows, still to be made
  for r in 0..total_rows {                                                      // now row by row
    let mut items = Vec::with_capacity(col_vals.len());                         // the values of this row
    for cv in &col_vals {                                                       // under each name
      items.push(                                                               // in the order of the names
        ctx.item(cv.as_ref(), r)                                                // this row's value
          .map_err(|e| format!("materialize struct {name} item: {e}"))?,        // which could not be taken out
      );                                                                        // the value is kept
    }                                                                           // `items` is one row across all names
    let item_refs: Vec<ValRef<'_>> = items.iter().map(Val::as_ref).collect();   // what the list below is made of
    let vals_list = ctx                                                         // the values side by side
      .list(&item_refs)                                                         // they may be of different types
      .map_err(|e| format!("materialize struct {name} row: {e}"))?;             // no memory for the row
    row_dicts.push(                                                             // one more row
      ctx.dict(keys_val.as_ref(), vals_list.as_ref())                           // names to values
        .map_err(|e| format!("materialize struct {name} dict: {e}"))?,          // L did not accept them
    );                                                                          // the row is a dictionary
  }                                                                             // the shared key vector is held by every dictionary
  let dict_refs: Vec<ValRef<'_>> = row_dicts.iter().map(Val::as_ref).collect(); // all of them, lent
  let out = ctx                                                                 // the column of dictionaries
    .list(&dict_refs)                                                           // in the order of the rows
    .map_err(|e| format!("materialize struct {name}: {e}"))?;                   // or L's reason for refusing
  Ok((out, total_bytes, false))                                                 // one thread made it
}                                                                               // all rows have the same keys, in the same order
