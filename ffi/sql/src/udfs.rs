//! ClickHouse and PostgreSQL compatibility scalar UDFs and aggregate UDAFs.
//!
//! Static immutable descriptors are built once (`OnceLock`, zero query/plan/data
//! caching). All scalar UDFs share one generic `FnScalarUdf` implementation;
//! `ArgExtremaAcc` uses exact 64-bit `OrdKey` ordering with once-per-batch
//! extraction; `UniqAcc` uses typed dictionary-bitset and primitive hash sets.

use crate::bridge::{cast, uuid_text};                                           // a cast that never makes a null, and a uuid as text
use crate::rewrite::name_casts;                                                 // names the casts in an argument
use arrow::array::{                                                             // columns of values, one kind for each type
  Array, ArrayRef, BinaryArray, BooleanArray, Date32Array, Datum,               // any, yes or no, days
  Decimal128Array, DictionaryArray, Float32Array, Float64Array,                 // decimals, symbols, floats
  Int16Array, Int32Array, Int64Array, Int8Array, LargeStringArray,              // signed integers
  ListArray, StringArray, StringViewArray, Time64NanosecondArray,               // arrays, texts, times of day
  TimestampNanosecondArray, UInt16Array, UInt32Array, UInt64Array,              // points in time
  UInt8Array,                                                                   // the narrowest unsigned integers
};                                                                              // decimals of other widths are cast before they get here
use arrow::compute::kernels::length::length;                                    // of texts and lists
use arrow::compute::kernels::numeric::{add, mul, sub};                          // these check for overflow
use arrow::compute::{                                                           // the operations on whole columns
  binary, try_binary                                                            // two columns into one
};                                                                              // `apply` below is for operands that may be constants
use arrow::datatypes::{                                                         // what a column can hold
  DataType, Decimal128Type, Field, Float64Type, Int32Type, Int64Type,           // types and named columns
  TimeUnit, TimestampNanosecondType                                             // seconds down to nanoseconds
};                                                                              // the names in ...Type choose what `unary` makes
use arrow::error::ArrowError;                                                   // what a kernel reports
use datafusion::common::{                                                       // what the whole engine shares
  exec_err, DataFusionError, HashSet, Result as DfResult, ScalarValue           // errors, sets, one value
};                                                                              // HashSet here has the engine's fast hash, not the one of std
use datafusion::execution::registry::FunctionRegistry;                          // takes the planner helper
use datafusion::execution::SessionStateDefaults;                                // the engine's own functions
use datafusion::functions_aggregate::sum::sum_udaf;                             // the built-in sum
use datafusion::logical_expr::function::{AccumulatorArgs, StateFieldsArgs};     // what an aggregate is told
use datafusion::logical_expr::planner::{                                        // from the text of a query to its plan
  ExprPlanner, PlannerResult, RawAggregateExpr, RawWindowExpr                   // the planner helper
};                                                                              // both kinds of raw calls still have their arguments as written
use datafusion::logical_expr::{                                                 // expressions, and how a function is declared
  create_udaf, lit, Accumulator, AggregateUDF, AggregateUDFImpl,                // functions of many rows
  ColumnarValue, EmitTo, Expr, GroupsAccumulator, Operator,                     // a column or a constant, operators
  ScalarFunctionArgs, ScalarUDF, ScalarUDFImpl, Signature, Volatility,          // functions of one row
};                                                                              // a struct below holds a function, a trait lets the engine call it
use datafusion::physical_expr::expressions::Column;                             // a column a sum reads
use datafusion::physical_expr_common::datum::apply;                             // a kernel on columns or constants
use datafusion::prelude::SessionContext;                                        // where the functions are registered
use std::collections::BTreeSet;                                                 // names in order
use std::fmt;                                                                   // how a value is printed for debugging
use std::hash::{Hash, Hasher};                                                  // hashing for the function identity
use std::sync::{Arc, OnceLock};                                                 // shared values, and values made once

const NS_PER_SEC: i64 = 1_000_000_000;                                          // a timestamp counts nanoseconds
const NS_PER_MIN: i64 = 60 * NS_PER_SEC;                                        // 60 seconds
const NS_PER_HOUR: i64 = 3_600 * NS_PER_SEC;                                    // 3600 seconds
const NS_PER_DAY: i64 = 86_400 * NS_PER_SEC;                                    // 86400 seconds: no leap seconds
const TS_NS: DataType = DataType::Timestamp(TimeUnit::Nanosecond, None);        // no time zone

type ScalarFn =                                                                 // the body of a function of one row
  Arc<dyn Fn(&[ColumnarValue]) -> DfResult<ColumnarValue> + Send + Sync>;       // whole columns in, one out

struct FnScalarUdf {                                                            // a function of one row: every one in this file has this form
  name: String,                                                                 // in lower case, as the planner looks it up
  ret: DataType,                                                                // the type of the answer; Null: that of the second argument
  sig: Signature,                                                               // how many arguments it takes
  eval: ScalarFn,                                                               // what computes the answer
}                                                                               // a plain value: nothing in it changes after it is registered

impl fmt::Debug for FnScalarUdf {                                               // the body cannot be printed
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {                    // so an error or a trace shows
    f.debug_struct("FnScalarUdf").field("name", &self.name).finish()            // the name alone
  }                                                                             // the closure has no text of its own
}                                                                               // the trait below requires it

impl PartialEq for FnScalarUdf {                                                // the planner merges equal calls
  fn eq(&self, o: &Self) -> bool {                                              // a closure cannot be compared, its descriptor can
    self.name == o.name && self.ret == o.ret && self.sig == o.sig               // each name is registered once
  }                                                                             // so two calls of toDate(x) in a query are computed once
}                                                                               // `eval` is left out, for closures have no equality
impl Eq for FnScalarUdf {}                                                      // the comparison above is total
impl Hash for FnScalarUdf {                                                     // equal descriptors must hash alike
  fn hash<H: Hasher>(&self, h: &mut H) {                                        // feed the planner's hasher
    self.name.hash(h)                                                           // the name alone identifies the function
  }                                                                             // ret and sig would add nothing: names are unique
}                                                                               // equal functions have equal names, so equal hashes

impl ScalarUDFImpl for FnScalarUdf {                                            // what the engine asks of a function
  fn name(&self) -> &str {                                                      // by which a query calls it
    &self.name                                                                  // as it was registered
  }                                                                             // also the head of the column when no alias is given
  fn signature(&self) -> &Signature {                                           // the arguments it accepts
    &self.sig                                                                   // a count, of any types
  }                                                                             // a wrong count is refused while the statement is planned
  fn return_type(&self, arg_types: &[DataType]) -> DfResult<DataType> {         // for the plan
    Ok(if self.ret == DataType::Null { arg_types[1].clone() }                   // Null stands for the second argument's
      else { self.ret.clone() })                                                // most functions have a fixed one
  }                                                                             // never asked with one argument for a function that has Null here
  fn invoke_with_args(&self, args: ScalarFunctionArgs)                          // called for each batch of rows
    -> DfResult<ColumnarValue> {                                                // a column, or one value for all rows
    (self.eval)(&args.args).map_err(|e| match e {                               // the body finds its rows in the arguments
      DataFusionError::ArrowError(e, _) => DataFusionError::Execution(          // a kernel does not know for whom it works
        format!("{}: {e}", self.name)),                                         // so the function is named here
      e => e,                                                                   // the messages of this file name it themselves
    })                                                                          // an answer passes through unchanged
  }                                                                             // every message that leaves here names its function
}                                                                               // every scalar function of this file answers them this way

fn scalar_udf(                                                                  // makes a function with a fixed number of arguments
  name: &str,                                                                   // as the documentation of the dialect spells it
  arity: usize,                                                                 // how many arguments
  ret: DataType,                                                                // the type of the answer
  eval: impl Fn(&[ColumnarValue]) -> DfResult<ColumnarValue>                    // the body
    + Send + Sync + 'static,                                                    // which several threads may run
) -> ScalarUDF {                                                                // ready to be registered
  ScalarUDF::from(FnScalarUdf {                                                 // around the common form
    name: name.to_ascii_lowercase(),                                            // names are looked up without regard to case
    ret,                                                                        // as given
    sig: Signature::any(arity, Volatility::Immutable),                          // the same input gives the same answer
    eval: Arc::new(eval),                                                       // shared by all copies of the function
  })                                                                            // `ret` is moved in: only the planner asks for it again
}                                                                               // it is not known to a session until register_all

fn batch_len(args: &[ColumnarValue]) -> usize {                                 // how many rows a call is about
  args.iter()                                                                   // among the arguments
    .find_map(|a| match a {                                                     // the first that is a column knows
      ColumnarValue::Array(arr) => Some(arr.len()),                             // its length
      ColumnarValue::Scalar(_) => None,                                         // a constant has no length
    })                                                                          // the other columns are as long
    .unwrap_or(1)                                                               // only constants: one row
}                                                                               // to_array repeats a constant this many times

fn to_array(cv: &ColumnarValue, len: usize) -> DfResult<ArrayRef> {             // a constant is repeated for every row
  match cv {                                                                    // what the engine passed
    ColumnarValue::Array(a) => Ok(Arc::clone(a)),                               // shared, not copied
    ColumnarValue::Scalar(s) => s.to_array_of_size(len),                        // the same value len times
  }                                                                             // the caller may index the result up to len
}                                                                               // a constant for a long batch costs one full column

fn floor_to(t: i64, step: i64) -> Result<i64, ArrowError> {                     // the last multiple of step that is not after t, before 1970 too
  t.div_euclid(step).checked_mul(step).ok_or_else(||                            // the day in which 64 bits begin starts before them
    ArrowError::ComputeError("the start lies before 1677-09-21".into()))        // in nanoseconds nothing earlier can be written
}                                                                               // the start of a range is always a multiple of the step

fn cast_as<T: 'static>(arr: &ArrayRef, dt: &DataType, err: &str)                // a column as a known kind of array
  -> DfResult<T>                                                                // err is the message when that fails
where                                                                           // the kinds of arrays
  T: Clone,                                                                     // which are cheap to copy: the values are shared
{                                                                               // dt and T must name the same type
  let c = if arr.data_type() == dt {                                            // the wanted type already
    Arc::clone(arr)                                                             // so nothing is computed
  } else {                                                                      // another type
    cast(arr.as_ref(), dt).map_err(|e| ArrowError::CastError(                   // a value that does not fit is an error, a null stays one
      format!("a value does not fit into {dt}: {e}")))?                         // the type is named; some kernels say only that a product is too large
  };                                                                            // from here on the type is dt
  c.as_any()                                                                    // look at the array behind the general form
    .downcast_ref::<T>()                                                        // as the kind the caller wants
    .cloned()                                                                   // a copy that shares the values
    .ok_or_else(|| DataFusionError::Execution(err.to_string()))                 // T does not belong to dt
}                                                                               // callers can use the values without a further check

static UDF_REGISTRY: OnceLock<(Vec<ScalarUDF>, Vec<AggregateUDF>)> =            // the functions a query can name
  OnceLock::new();                                                              // made at the first use, once for the process

/// Names the casts in the argument of an aggregate or window function.
#[derive(Debug)]                                                                // the planner prints its helpers
struct CastNames;                                                               // no state

impl ExprPlanner for CastNames {                                                // asked for every call while the text is planned
  fn plan_aggregate(&self, mut e: RawAggregateExpr)                             // sum(CAST(x AS real))
    -> DfResult<PlannerResult<RawAggregateExpr>> {                              // the call, perhaps changed
    name_casts(&mut e.args);                                                    // so that it differs from sum(x)
    Ok(PlannerResult::Original(e))                                              // planned as usual
  }                                                                             // so the cast is visible in the column's name
  fn plan_window(&self, mut e: RawWindowExpr)                                   // the same with OVER
    -> DfResult<PlannerResult<RawWindowExpr>> {                                 // the call, perhaps changed
    name_casts(&mut e.args);                                                    // so that it differs from sum(x) OVER ...
    Ok(PlannerResult::Original(e))                                              // planned as usual
  }                                                                             // lag, lead and the like pass here as well
}                                                                               // without it sum(CAST(x AS real)) and sum(x) would share a name

pub fn register_all(ctx: &SessionContext) {                                     // makes every function known to a session
  let (scalars, aggs) = UDF_REGISTRY.get_or_init(build_registry);               // the same ones for all sessions
  let _ = ctx.state_ref().write()                                               // the state of the session, to be changed
    .register_expr_planner(Arc::new(CastNames));                                // it cannot fail
  for udf in scalars {                                                          // functions of one row
    ctx.register_udf(udf.clone());                                              // under its name and its aliases
  }                                                                             // a later registration under the same name wins
  for udaf in aggs {                                                            // functions of many rows
    ctx.register_udaf(udaf.clone());                                            // one that the engine has by this name is replaced
  }                                                                             // argmin and uniq are new names, every is an alias
}                                                                               // the session shares the functions, nothing is copied

/// Whether a name is one of a function that reads one row: the planner would not look at DISTINCT, FILTER or OVER in a call of it.
pub fn of_a_row(name: &str) -> bool {                                           // in lower case
  static NAMES: OnceLock<HashSet<String>> = OnceLock::new();                    // all names of all of them
  NAMES.get_or_init(|| {                                                        // made once
    let own = UDF_REGISTRY.get_or_init(build_registry).0.iter()                 // those of this file
      .cloned().map(Arc::new);                                                  // in the form the engine lists its own
    SessionStateDefaults::default_scalar_functions().into_iter()                // the engine's
      .chain(own)                                                               // and ours
      .flat_map(|f| f.aliases().iter().cloned()                                 // the other names of each
        .chain([f.name().to_ascii_lowercase()])                                 // and its first one
        .collect::<Vec<_>>())                                                   // f is gone after this step
      .chain(["unnest".to_string()]).collect()                                  // the engine plans unnest apart from its functions
  }).contains(name)                                                             // is it there
}                                                                               // our own scalars count like the engine's

/// Whether a name is one of the functions of this file.
pub fn own(name: &str) -> bool {                                                // in lower case
  let (scalars, aggs) = UDF_REGISTRY.get_or_init(build_registry);               // both kinds
  scalars.iter().any(|f| f.name() == name)                                      // by its first name: aliases do not count
    || aggs.iter().any(|f| f.name() == name)                                    // or an aggregate
}                                                                               // the engine's own functions are not meant

/// The new text of a replacement as the engine writes it: ${1} is a group and $$ a dollar. It also reads \1 as a group, so a backslash that is
/// only a letter gets the group ${__} behind it, which no pattern has and which is empty.
pub fn new_text(t: &str, pg: bool) -> String {                                  // t: as the server reads it
  let mut out = String::with_capacity(t.len());                                 // most have nothing to translate
  let mut it = t.chars().peekable();                                            // letter by letter
  while let Some(c) = it.next() {                                               // until the end
    if c == '$' { out.push_str("$$"); continue; }                               // an ordinary letter for both servers
    if c != '\\' { out.push(c); continue; }                                     // any other letter
    match it.peek().copied() {                                                  // what the backslash is for
      Some(d @ '0'..='9') if !pg || d != '0' => {                               // a group has one digit; ClickHouse's \0 is the whole match
        out.push_str(&format!("${{{d}}}"));                                     // in brackets, so a digit behind it is a letter
        it.next();                                                              // the digit is read
      }                                                                         // both know \1 to \9
      Some('&') if pg => { out.push_str("${0}"); it.next(); }                   // PostgreSQL's whole match
      Some(c) if !pg && c != '\\' => {                                          // ClickHouse drops the backslash before any other letter
        out.push_str(if c == '$' { "$$" } else { "" });                         // a dollar is a letter
        if c != '$' { out.push(c); }                                            // so is the rest
        it.next();                                                              // that letter is read
      }                                                                         // PostgreSQL keeps it
      next => {                                                                 // a backslash as a letter
        if next == Some('\\') { it.next(); }                                    // two stand for one
        out.push_str("\\${__}");                                                // kept away from a digit behind it
      }                                                                         // anything else goes on as it is
    }                                                                           // the backslash is read
  }                                                                             // all letters
  out                                                                           // for the engine
}                                                                               // dialect.rs tests it beside the patterns

/// ClickHouse's pattern of LIKE for an engine that takes any sign behind a backslash as it is: there a backslash is a letter, unless %, _ or a
/// second one follows.
pub fn like_text(p: &str) -> String {                                           // p: as the server gets it
  let (mut out, mut it) = (String::new(), p.chars().peekable());                // letter by letter
  while let Some(c) = it.next() {                                               // until the end
    out.push(c);                                                                // every letter stays
    if c != '\\' { continue; }                                                  // only this one has two meanings
    out.push(it.next_if(|n| matches!(n, '%' | '_' | '\\'))                      // an escape: both signs
      .unwrap_or('\\'));                                                        // a letter: doubled, so it stands for itself
  }                                                                             // the text is read
  out                                                                           // for the engine's LIKE
}                                                                               // a pattern without a backslash is unchanged

fn build_registry() -> (Vec<ScalarUDF>, Vec<AggregateUDF>) {                    // makes them all
  let mut scalars = Vec::with_capacity(35);                                     // room for most of the functions below; the list grows if needed
  for (name, unit) in [                                                         // TIME(p): a column of type TIME rounded to p digits
    ("time_ms", TimeUnit::Millisecond),                                         // up to 3 digits it is an L time
    ("time_round", TimeUnit::Nanosecond)                                        // with more it is a timespan
  ] {                                                                           // one function for each
    let to = if unit == TimeUnit::Millisecond { DataType::Time32(unit) }        // 32 bits hold milliseconds
      else { DataType::Time64(unit) };                                          // nanoseconds need 64
    scalars.push(scalar_udf(name, 2, to.clone(), move |args| {                  // the time and its digits
      let n = batch_len(args);                                                  // how many times to round
      let t: Time64NanosecondArray = cast_as(&to_array(&args[0], n)?,           // L's minute, second and time all arrive as this
        &DataType::Time64(TimeUnit::Nanosecond), "time")?;                      // in the finest unit
      let p: Int64Array = cast_as(&to_array(&args[1], n)?,                      // how many digits to keep
        &DataType::Int64, "digits")?;                                           // behind the seconds
      if t.iter().flatten().any(|t| t.unsigned_abs() >= i64::MAX as u64) {      // the largest and smallest values
        return exec_err!("an infinite time cannot be cast");                    // as every other cast says
      }                                                                         // only finite times are left
      let out: Time64NanosecondArray = t.iter().zip(p.iter()).map(|(t, p)|      // time and digits side by side
        t.zip(p).map(|(t, p)| {                                                 // only when both are there
        let u = 10i64.pow(9 - p.clamp(0, 9) as u32);                            // the unit left
        (t + u / 2).div_euclid(u) * u                                           // half goes up
      })).collect();                                                            // the rounded times
      Ok(ColumnarValue::Array(cast(&out, &to)?))                                // in the type that the digits ask for
    }));                                                                        // each of the two closures owns its own `to`
  }                                                                             // both of them

  let texts: [(&str, fn(&str) -> String); 3] = [                                // texts that a server reads by its own rule
    ("re_new_ch", |t| new_text(t, false)),                                      // the new text of ClickHouse's replaceRegexpAll
    ("re_new_pg", |t| new_text(t, true)),                                       // of PostgreSQL's regexp_replace
    ("like_ch", like_text)];                                                    // the pattern of ClickHouse's LIKE
  for (name, f) in texts {                                                      // for a text from a column; a literal is done at once
    scalars.push(scalar_udf(name, 1, DataType::Utf8, move |args| {              // called by the dialect, not by a user
      let t: StringArray = cast_as(&to_array(&args[0], batch_len(args))?,       // one text for all rows, or one for each
        &DataType::Utf8, "text")?;                                              // symbols too
      Ok(ColumnarValue::Array(Arc::new(t.iter()                                 // text by text
        .map(|t| t.map(f)).collect::<StringArray>())))                          // a null stays one
    }));                                                                        // the engine works a constant out once
  }                                                                             // all three

  for (name, step) in [                                                         // ClickHouse's toStartOf functions of a fixed length
    ("toStartOfSecond", NS_PER_SEC),                                            // cuts the fraction of a second
    ("toStartOfMinute", NS_PER_MIN),                                            // cuts the seconds
    ("toStartOfFiveMinutes", 5 * NS_PER_MIN),                                   // :00, :05, :10 and so on
    ("toStartOfTenMinutes", 10 * NS_PER_MIN),                                   // :00, :10, :20 and so on
    ("toStartOfFifteenMinutes", 15 * NS_PER_MIN),                               // :00, :15, :30 and :45
    ("toStartOfHour", NS_PER_HOUR),                                             // cuts the minutes
    ("toStartOfDay", NS_PER_DAY),                                               // midnight, still as a timestamp
  ] {                                                                           // one function for each length
    scalars.push(scalar_udf(name, 1, TS_NS, move |args| {                       // takes and gives a timestamp
      let ts: TimestampNanosecondArray =                                        // the argument may be a date as well
        cast_as(&to_array(&args[0], batch_len(args))?, &TS_NS, "timestamp")?;   // text that is no timestamp is an error
      let out: TimestampNanosecondArray = ts                                    // the start of each one's interval
        .try_unary(|ns| floor_to(ns, step))?;                                   // a null stays one
      Ok(ColumnarValue::Array(Arc::new(out)))                                   // a column of timestamps
    }));                                                                        // an interval never crosses a day unless it is one
  }                                                                             // weeks and months do not fit here: their start needs a calendar

  for (name, mode) in [                                                         // the lengths that the calendar decides
    ("toStartOfMonth", 0u8),                                                    // the first of the month
    ("toStartOfQuarter", 1),                                                    // of January, April, July or October
    ("toStartOfYear", 2),                                                       // the first of January
  ] {                                                                           // mode tells them apart
    scalars.push(scalar_udf(name, 1, DataType::Date32, move |args| {            // takes a date or a timestamp, gives a date
      let ds: Date32Array =                                                     // as days since 1970
        cast_as(&to_array(&args[0], batch_len(args))?,                          // the time of day is dropped
          &DataType::Date32, "date")?;                                          // text that is no date is an error
      let out: Date32Array = ds                                                 // the first day of each one's period
        .iter()                                                                 // day by day
        .map(|opt| {                                                            // opt is None for a null
          opt.map(|d| {                                                         // which stays one
            let (y, m, _) = civil_from_days(d as i64);                          // the day of the month plays no part
            let tm = match mode {                                               // the month in which the period starts
              0 => m,                                                           // its own
              1 => ((m - 1) / 3) * 3 + 1,                                       // 1, 4, 7 or 10
              _ => 1,                                                           // January
            };                                                                  // months count from 1 here
            crate::bridge::month_first(                                         // the first day of that month
              (y - 2000) * 12 + i64::from(tm) - 1) as i32                       // counted in months from 2000
          })                                                                    // the time of day has no part in the result
        })                                                                      // the closure is called for nulls too, but `map` skips them
        .collect();                                                             // the first days
      Ok(ColumnarValue::Array(Arc::new(out)))                                   // a column of dates
    }));                                                                        // `mode` is fixed for each of the three names
  }                                                                             // all three answer with a date, not a timestamp

  for (name, ym_only) in [("toYYYYMMDD", false), ("toYYYYMM", true)] {          // a date as a readable number
    scalars.push(scalar_udf(name, 1, DataType::Int64, move |args| {             // one argument, a bigint back
      let ds: Date32Array =                                                     // what to write as digits
        cast_as(&to_array(&args[0], batch_len(args))?,                          // a timestamp counts by its day
          &DataType::Date32, "date")?;                                          // and unreadable text is an error
      let out: Int64Array = ds                                                  // the numbers
        .iter()                                                                 // one for each date
        .map(|opt| {                                                            // a null date
          opt.map(|d| {                                                         // gives a null number
            let (y, m, day) = civil_from_days(d as i64);                        // the parts of the date
            if ym_only {                                                        // toYYYYMM
              y * 100 + m as i64                                                // so 2024-03-15 gives 202403
            } else {                                                            // toYYYYMMDD
              y * 10_000 + m as i64 * 100 + day as i64                          // and here 20240315
            }                                                                   // a year before 0 would give a negative number
          })                                                                    // no text is made on the way
        })                                                                      // an empty row stays empty
        .collect();                                                             // gathered into a column
      Ok(ColumnarValue::Array(Arc::new(out)))                                   // as bigints
    }));                                                                        // a million dates give a million plain numbers
  }                                                                             // both are numbers that sort like the dates

  scalars.push(scalar_udf("toUnixTimestamp", 1, DataType::Int64, |args| {       // seconds since 1970
    let ts: TimestampNanosecondArray =                                          // the point in time
      cast_as(&to_array(&args[0], batch_len(args))?, &TS_NS, "timestamp")?;     // a date is its midnight
    let out: Int64Array = ts.iter()                                             // nanoseconds
      .map(|v| v.map(|ns| ns.div_euclid(NS_PER_SEC))).collect();                // whole seconds, rounded down
    Ok(ColumnarValue::Array(Arc::new(out)))                                     // a column of bigints
  }));                                                                          // a value before 1970 gives a negative number

  scalars.push(scalar_udf("fromUnixTimestamp", 1, TS_NS, |args|                 // seconds since 1970 to a timestamp
    Ok(ColumnarValue::Array(epoch(                                              // toDateTime reads a number the same way
      &to_array(&args[0], batch_len(args))?)?))));                              // a number that is out of range is an error

  scalars.push(scalar_udf("ch_interval", 3, TS_NS, |args| {                     // toStartOfInterval: time, count, seconds of a unit
    let n = batch_len(args);                                                    // one start for each of them
    let ts: TimestampNanosecondArray = cast_as(&to_array(&args[0], n)?,         // the times
      &TS_NS, "timestamp")?;                                                    // or dates
    let k: Int64Array = cast_as(&to_array(&args[1], n)?,                        // how many units: a literal, as a column
      &DataType::Int64, "count")?;                                              // the dialect lets only positive ones in
    let u: Int64Array = cast_as(&to_array(&args[2], n)?,                        // the seconds of one unit
      &DataType::Int64, "unit")?;                                               // 1, 60, 3600 or 86400
    if k.values().iter().chain(u.values()).any(|n| *n <= 0) {                   // a query may call it by its own name too
      return exec_err!("ch_interval: a count and a unit above 0 are needed");   // no interval has the length 0
    }                                                                           // every length is above 0
    let mut out = Vec::with_capacity(n);                                        // one start for each time
    for i in 0..n {                                                             // count and unit may differ from row to row
      if ts.is_null(i) {                                                        // a null time has no interval
        out.push(0);                                                            // the number under a null is never read
        continue;                                                               // on to the next time
      }                                                                         // there is a time
      let (t, u) = (ts.value(i), u.value(i));                                   // one of them
      let Some(step) = k.value(i).checked_mul(u)                                // the length of the interval in seconds
        .and_then(|s| s.checked_mul(NS_PER_SEC)) else {                         // in nanoseconds
        return exec_err!("ch_interval: longer than 292 years");                 // which 64 bits do not hold
      };                                                                        // it fits
      let day = if u == 3_600 { floor_to(t, NS_PER_DAY)? }                      // hours start again at midnight
        else { 0 };                                                             // the others are counted from 1970
      out.push(day + floor_to(t - day, step)?);                                 // the start
    }                                                                           // `out` has n numbers now
    Ok(ColumnarValue::Array(Arc::new(TimestampNanosecondArray::new(             // as timestamps
      out.into(), ts.nulls().cloned()))))                                       // null where the time was
  }));                                                                          // a null time answers null, whatever its count is

  scalars.push(scalar_udf("ch_substring", 3, DataType::Utf8, |args| {           // text, first letter, how many
    let n = batch_len(args);                                                    // as many texts as the longest argument
    let s: StringArray = cast_as(&to_array(&args[0], n)?,                       // what the letters are taken from
      &DataType::Utf8, "text")?;                                                // symbols too
    let from: Int64Array = cast_as(&to_array(&args[1], n)?,                     // counted from 1, or from the end below 0
      &DataType::Int64, "offset")?;                                             // one for each text
    let many: Int64Array = cast_as(&to_array(&args[2], n)?,                     // how many letters
      &DataType::Int64, "length")?;                                             // below 0: stop that many before the end
    let out: StringArray = (0..n).map(|i|                                       // letters, not bytes: an umlaut is one
      (!s.is_null(i) && !from.is_null(i) && !many.is_null(i)).then(|| {         // null when one is
      let (s, f, m) = (s.value(i), from.value(i), many.value(i));               // one row
      let len = s.chars().count() as i64;                                       // its letters
      let a = if f < 0 { len.saturating_add(f) } else { f - 1 };                // the first letter, from 0
      let b = if f == 0 { a }                                                   // no letter has the number 0, so the answer is empty
        else if m < 0 { len.saturating_add(m) }                                 // before the end of the text
        else { a.saturating_add(m) };                                           // or m letters on
      s.chars().skip(a.max(0) as usize)                                         // a start before the text is the first letter
        .take((b - a.max(0)).max(0) as usize).collect::<String>()               // what lies between
    })).collect();                                                              // a text may come out empty, which is not null
    Ok(ColumnarValue::Array(Arc::new(out)))                                     // as text
  }));                                                                          // ClickHouse's rules: a start of 0 gives an empty text

  scalars.push(scalar_udf("dateDiff", 3, DataType::Int64, |args| {              // dateDiff('hour', from, to)
    let len = batch_len(args);                                                  // rows of the batch
    let units: StringArray = cast_as(&to_array(&args[0], len)?,                 // the unit, usually one for all rows
      &DataType::Utf8, "unit")?;                                                // a name
    let times = |a: ArrayRef| -> DfResult<(Int64Array, i64)> {                  // the numbers as they are stored, and the nanoseconds in one step of them
      let unit = match a.data_type() {                                          // what one step of the stored number is
        DataType::Date32 => NS_PER_DAY,                                         // a date counts as its midnight
        DataType::Timestamp(TimeUnit::Second, _) => NS_PER_SEC,                 // DateTime
        DataType::Timestamp(TimeUnit::Millisecond, _) => 1_000_000,             // DateTime64(3)
        DataType::Timestamp(TimeUnit::Microsecond, _) => 1_000,                 // DateTime64(6)
        _ => 1,                                                                 // a timestamp of L, and what can be read as one
      };                                                                        // a Date64 or a text takes the last arm
      Ok((if unit == 1 { cast_as::<TimestampNanosecondArray>(&a,                // a text, for one
        &TS_NS, "time")?.reinterpret_cast() }                                   // the numbers behind it
        else { cast_as(&a, &DataType::Int64, "time")? }, unit))                 // the number that is there
    };                                                                          // the unit is a property of the column, not of a row
    let (t1, u1) = times(to_array(&args[1], len)?)?;                            // from
    let (t2, u2) = times(to_array(&args[2], len)?)?;                            // to: the answer is positive when this is later
    let (mut name, mut step) = ("", 0);                                         // the unit of the row before, and its length
    let mut out = Vec::with_capacity(len);                                      // one count for each row
    for i in 0..len {                                                           // pair by pair
      if !units.is_null(i) && (step == 0 || units.value(i) != name) {           // another unit than in the row before
        name = units.value(i);                                                  // it is looked up once
        step = match name.to_ascii_lowercase().as_str() {                       // the length of the unit in nanoseconds
          "nanosecond" | "nanoseconds" | "ns" => 1,                             // the unit of a timestamp itself
          "microsecond" | "microseconds" | "us" => 1_000,                       // a thousand of them
          "millisecond" | "milliseconds" | "ms" => 1_000_000,                   // a million
          "second" | "seconds" | "ss" | "s" => NS_PER_SEC,                      // the second and its short names
          "minute" | "minutes" | "mi" | "n" => NS_PER_MIN,                      // mi and n are accepted beside the word
          "hour" | "hours" | "hh" | "h" => NS_PER_HOUR,                         // hh as in other SQL dialects
          "day" | "days" | "dd" | "d" => NS_PER_DAY,                            // the day, from midnight to midnight
          "week" | "weeks" | "wk" => 7 * NS_PER_DAY,                            // it starts on a Monday, see below
          u => return exec_err!("dateDiff: unsupported unit '{u}'"),            // months have no fixed length
        };                                                                      // `name` keeps the unit for the next row
      }                                                                         // the unit is known
      if units.is_null(i) || t1.is_null(i) || t2.is_null(i) {                   // something is unknown
        out.push(None);                                                         // and so is the difference
        continue;                                                               // on to the next pair
      }                                                                         // from here on all three are present
      let at = |t: i64, u: i64| (t as i128 * u as i128                          // in 128 bits: the years 1900 and 2299 fit too
        + if step == 7 * NS_PER_DAY { 3 * NS_PER_DAY as i128 } else { 0 })      // 1970 began on a Thursday, a week on Monday
        .div_euclid(step as i128);                                              // the number of the unit that t lies in
      let Ok(n) = i64::try_from(at(t2.value(i), u2) - at(t1.value(i), u1))      // how many boundaries are crossed
      else {                                                                    // or too many for 64 bits
        return exec_err!("dateDiff: the count of nanoseconds is too large");    // more than 292 years apart
      };                                                                        // it fits into 64 bits
      out.push(Some(n));                                                        // below 0 when the second time is the earlier one
    }                                                                           // the units of a batch may differ from row to row
    Ok(ColumnarValue::Array(Arc::new(Int64Array::from(out))))                   // the counts, null where a value was
  }));                                                                          // it counts boundaries, not full units: 23:59 to 00:01 is one day

  for (name, target) in [                                                       // ClickHouse's casts by function
    ("toInt8", DataType::Int8),                                                 // from -128 to 127
    ("toInt16", DataType::Int16),                                               // 16 bits, signed
    ("toInt32", DataType::Int32),                                               // 32 bits, signed
    ("toInt64", DataType::Int64),                                               // 64 bits, a bigint
    ("toUInt8", DataType::UInt8),                                               // from 0 to 255
    ("toUInt16", DataType::UInt16),                                             // 16 bits, no sign
    ("toUInt32", DataType::UInt32),                                             // 32 bits, no sign
    ("toUInt64", DataType::UInt64),                                             // 64 bits; the rules then cast it to a bigint
    ("toFloat32", DataType::Float32),                                           // a real
    ("toFloat64", DataType::Float64),                                           // a double precision
    ("toString", DataType::Utf8),                                               // the rules write out a float before it gets here
    ("toDate", DataType::Date32),                                               // days
    ("toDateTime", TS_NS),                                                      // whole seconds, held in nanoseconds
  ] {                                                                           // the name and the type it makes
    let dt = target.clone();                                                    // one for the body, one for the declaration
    scalars.push(scalar_udf(name, 1, target, move |args| {                      // toInt8(x) and so on
      let mut arr = to_array(&args[0], batch_len(args))?;                       // what the caller wants to convert
      if dt == TS_NS && arr.data_type().is_numeric() {                          // toDateTime(1700000000)
        return Ok(ColumnarValue::Array(epoch(&arr)?));                          // seconds, where a cast would take nanoseconds
      }                                                                         // text goes on to the cast, which reads it as a date and time
      if dt == DataType::Date32 && arr.data_type().is_numeric() {               // days, or from 65536 on seconds
        let v: Int64Array = cast_as(&arr, &DataType::Int64, "bigint")?;         // the number without its fraction
        arr = Arc::new(v.unary::<_, Int64Type>(|x|                              // ClickHouse tells them apart by size
          if x < 65_536 { x } else { x / 86_400 }));                            // days in either case
      }                                                                         // the cast knows days
      if let Some(gone) = dt.is_integer()                                       // how many of 64 bits the type has no room for
        .then(|| 64 - 8 * dt.primitive_width().unwrap_or(8))                    // from its width in bytes
        .filter(|g| *g > 0) {                                                   // a narrow integer keeps the low bits
        let sign = dt.is_signed_integer();                                      // whether the top bit left is a sign
        let v: Int64Array = cast_as(&arr, &DataType::Int64, "bigint")?;         // all 64 bits first; floats are cut
        arr = Arc::new(v.unary::<_, Int64Type>(|x|                              // the bits that do not fit are pushed out
          if sign { x << gone >> gone }                                         // 200 is -56 as an Int8
          else { ((x << gone) as u64 >> gone) as i64 }));                       // 300 is 44 as a UInt8
      }                                                                         // now it fits
      let out = cast(arr.as_ref(), &dt)?;                                       // the wanted type; unreadable text is an error, not a null
      if dt != TS_NS { return Ok(ColumnarValue::Array(out)); }                  // only a DateTime needs more
      let ts: TimestampNanosecondArray = cast_as(&out,                          // a DateTime has whole seconds
        &TS_NS, "timestamp")?;                                                  // the type it has already
      Ok(ColumnarValue::Array(Arc::new(ts                                       // an infinite one is cut like any other number
        .unary::<_, TimestampNanosecondType>(|t|                                // each point in time
          t.div_euclid(NS_PER_SEC) * NS_PER_SEC))))                             // without the fraction
    }));                                                                        // each closure owns its target type
  }                                                                             // toDecimal and the like are not in the table

  for (name, or_zero) in [("intDiv", false), ("intDivOrZero", true)] {          // ClickHouse's division to an integer
    scalars.push(scalar_udf(name, 2, DataType::Int64, move |args| {             // a bigint, whatever the arguments are
      let len = batch_len(args);                                                // as many quotients as rows
      let (a, b) = (to_array(&args[0], len)?, to_array(&args[1], len)?);        // the dividends and the divisors
      let none = |by_0: bool, why| if or_zero && by_0 { Ok(0) }                 // intDivOrZero answers 0 where there is no quotient
        else { Err(ArrowError::ComputeError(String::from(why))) };              // intDiv stops the query, as in ClickHouse
      const BIG: &str = "the quotient does not fit into Int64";                 // too large for the answer
      const LOW: f64 = i64::MIN as f64;                                         // -2^63; a bigint ends just below 2^63
      let types = [a.data_type(), b.data_type()];                               // they choose how it divides
      if !types.iter().all(|t| t.is_numeric()                                   // a number on both sides
        || matches!(t, DataType::Boolean | DataType::Null)) {                   // true counts as 1; a null has no quotient
        return exec_err!("{name}: two numbers are needed");                     // no text and no time, as in ClickHouse
      }                                                                         // both can be divided
      let scale = types.iter().filter_map(|t| match t {                         // the digits behind the point
        DataType::Decimal32(_, s) | DataType::Decimal64(_, s)                   // of a decimal of any width
        | DataType::Decimal128(_, s) | DataType::Decimal256(_, s)               // the narrow and the wide ones
          => Some(*s),                                                          // as its type says
        _ => None,                                                              // no other number has a scale
      }).max();                                                                 // the longer of the two
      let out: Int64Array = if types.iter().any(|t| t.is_floating()) {          // the fraction of a float counts: 9 / 1.5 is 6
        let f = |x| cast_as::<Float64Array>(x, &DataType::Float64, "f");        // for a float a loss of digits past 2^53 is accepted
        try_binary(&f(&a)?, &f(&b)?, |a: f64, b: f64| match a / b {             // nulls are not looked at
          _ if b == 0.0 => none(true, "division by zero"),                      // 1.0 / 0.0 would be inf, not an error
          q if (LOW..-LOW).contains(&q) => Ok(q as i64),                        // `as` drops the fraction, so -7.5 gives -7
          _ => none(false, BIG),                                                // too large, or not a number
        })?                                                                     // Arrow skips the closure where a side is null
      } else if let Some(s) = scale {                                           // a decimal: both as integers of the same scale
        let d = DataType::Decimal128(38, s.max(0));                             // in 128 bits, so that the division is exact
        let n = |x| cast_as::<Decimal128Array>(x, &d, "d");                     // one that does not fit is an error
        try_binary(&n(&a)?, &n(&b)?, |a: i128, b: i128| a.checked_div(b)        // decimals: the scales cancel, so the quotient is whole
          .and_then(|q| i64::try_from(q).ok()).map_or_else(                     // the answer has 64 bits
            || none(b == 0, if b == 0 { "division by zero" }                    // checked_div is None for 0 and for the one overflow
              else { BIG }), Ok))?                                              // or one that is too large
      } else {                                                                  // two integers
        let n = |x| cast_as::<Int64Array>(x, &DataType::Int64, "n");            // every digit counts
        try_binary(&n(&a)?, &n(&b)?, |a: i64, b: i64| a.checked_div(b)          // -7 / 2 is -3, as in ClickHouse
          .map_or_else(|| none(true, if b == 0 { "division by zero" }           // intDivOrZero gives 0 for the overflow as well
            else { BIG }), Ok))?                                                // the smallest bigint divided by -1
      };                                                                        // all three ways give the same type and keep the nulls
      Ok(ColumnarValue::Array(Arc::new(out)))                                   // a column with its nulls
    }));                                                                        // `or_zero` is the only difference between the two
  }                                                                             // the operator / is planned elsewhere, not by these

  scalars.push(scalar_udf("divide", 2, DataType::Float64, |args| {              // ClickHouse's a / b as a function
    let len = batch_len(args);                                                  // one quotient for each
    let a: Float64Array = cast_as(&to_array(&args[0], len)?,                    // what is divided
      &DataType::Float64, "f64")?;                                              // integers become floats
    let b: Float64Array = cast_as(&to_array(&args[1], len)?,                    // by what
      &DataType::Float64, "f64")?;                                              // so nothing is cut
    Ok(ColumnarValue::Array(Arc::new((0..len).map(|i|                           // row by row, as a / b
      (!a.is_null(i) && !b.is_null(i)).then(|| a.value(i) / b.value(i)))        // by zero: inf or nan
      .collect::<Float64Array>())))                                             // null when either side is
  }));                                                                          // always a float, so divide(7, 2) is 3.5
  for name in ["mod", "modulo"] {                                               // registered for their names: see `meaning` in rewrite.rs
    scalars.push(scalar_udf(name, 2, DataType::Float64, |_|                     // the plan has % in its place
      exec_err!("mod is planned as %")));                                       // so this body is never reached
  }                                                                             // both names exist, so the planner accepts the call

  let size = |a: ArrayRef| -> DfResult<ArrayRef> {                              // the bytes of a text or the values of an array
    let a = if matches!(a.data_type(), DataType::List(_)                        // an array
      | DataType::LargeList(_) | DataType::Utf8 | DataType::Binary              // a text, or bytes that need not be a text
      | DataType::LargeBinary | DataType::BinaryView) { a }                     // all of them have a length
      else { cast(&a, &DataType::Utf8)? };                                      // a symbol is a text
    Ok(cast(&length(&a)?, &DataType::Int64)?)                                   // a null has no length
  };                                                                            // a dictionary was cast to text, so its keys do not count
  scalars.push(scalar_udf("ch_length", 1, DataType::Int64, move |args|          // ClickHouse's length
    Ok(ColumnarValue::Array(size(                                               // which counts bytes, not letters
      to_array(&args[0], batch_len(args))?)?))));                               // of each row's value
  for (name, want_empty) in [("empty", true), ("notEmpty", false)] {            // of a text or an array
    scalars.push(scalar_udf(name, 1, DataType::Boolean, move |args| {           // yes or no
      let n: Int64Array = cast_as(&size(                                        // how long each value is
        to_array(&args[0], batch_len(args))?)?, &DataType::Int64, "length")?;   // in bytes or items
      Ok(ColumnarValue::Array(Arc::new(n.iter()                                 // length by length
        .map(|n| n.map(|n| (n == 0) == want_empty))                             // null for null
        .collect::<BooleanArray>())))                                           // one answer for each row
    }));                                                                        // `size` is copied into the closure, for it holds nothing
  }                                                                             // a NULL text is neither empty nor not empty

  scalars.push((*datafusion::functions::math::signum()).clone()                 // the engine's signum
    .with_aliases(["sign"]));                                                   // under PostgreSQL's name too

  let aggs = vec![                                                              // the functions of many rows
    (*datafusion::functions_aggregate::bool_and_or::bool_and_udaf()).clone()    // the engine's bool_and
      .with_aliases(["every"]),                                                 // the SQL standard's name
    (*datafusion::functions_aggregate::variance::var_samp_udaf()).clone()       // the engine's var_samp
      .with_aliases(["variance"]),                                              // PostgreSQL's older name
    AggregateUDF::from(ArgExtremaUdaf::new("argmin", false)),                   // the value beside the smallest key
    AggregateUDF::from(ArgExtremaUdaf::new("argmax", true)),                    // the value beside the largest key
    AggregateUDF::from(UniqUdaf::new("uniq")),                                  // ClickHouse's estimate; here the count is exact
    AggregateUDF::from(UniqUdaf::new("uniqexact")),                             // the count of distinct values
    make_quantile("quantile_val", false),                                       // quantile(p)(x): between two values if need be
    make_quantile("quantile_exact", true),                                      // quantileExact(p)(x): always one of the values
  ];                                                                            // the engine's other aggregates stay beside them

  (scalars, aggs)                                                               // both lists, to be kept for the process
}                                                                               // it runs once; the lists are cloned into each session

// ── Functions the dialect rules call (rewrite.rs) ────────────────────────────

/// A call of one of the functions above or below, by name.
pub fn call(name: &str, args: Vec<Expr>) -> Expr {                              // for the rules
  static OWN: OnceLock<Vec<ScalarUDF>> = OnceLock::new();                       // no statement can name these
  let f = OWN.get_or_init(number_functions).iter()                              // those that only the rules call
    .chain(&UDF_REGISTRY.get_or_init(build_registry).0)                         // and those that a query can call too
    .find(|f| f.name() == name);                                                // each name is there once
  f.expect("a known function").call(args)                                       // the rules name only those that exist
}                                                                               // a missing name is a bug of ours, hence the panic

/// What an overflow in `names` is called: the type as PostgreSQL says it, and the columns it came from.
fn overflow(t: &DataType, names: &str) -> DataFusionError {                     // names: none for constants
  let t = match t {                                                             // the type that was too small, as PostgreSQL says it
    DataType::Int16 => "smallint",                                              // 2 bytes
    DataType::Int64 => "bigint",                                                // 8 bytes
    _ => "integer"                                                              // 4 bytes
  };                                                                            // the names that a CREATE TABLE has
  DataFusionError::Execution(if names.is_empty() { format!("{t} out of range") }// constants only
    else { format!("{t} out of range: column {names}") })                       // where to look
}                                                                               // the same wording as an overflow in sum

/// l op r as arith('op|columns', l, r). A chain a + b - c is one call,
/// arith('+-|a, b, c', a, b, c): the planner's work grows with the cube of nested calls.
pub fn arith(l: Expr, op: Operator, r: Expr) -> Expr {                          // the operands have one type
  let names = |e: &Expr| e.column_refs().into_iter()                            // the columns of an operand, for an error
    .map(|c| c.name.clone()).collect::<BTreeSet<_>>();                          // each once, in order
  let text = |ops: &str, cols: BTreeSet<String>|                                // the first argument of the call
    format!("{ops}{op}|{}",                                                     // the operators so far and this one
      cols.into_iter().collect::<Vec<_>>().join(", "));                         // then the columns
  match l {                                                                     // l may be a chain already
    Expr::ScalarFunction(mut f) if f.func.name() == "arith" => {                // one more link, not a call inside a call
      let mut cols = names(&r);                                                 // of the new operand
      f.args[1..].iter().for_each(|e| cols.extend(names(e)));                   // and of the others
      if let Expr::Literal(ScalarValue::Utf8(Some(ops)), _) = &mut f.args[0] {  // the text it was made with
        *ops = text(ops.split('|').next().unwrap_or(""), cols);                 // one more operator
      }                                                                         // args[0] holds the new text now
      f.args.push(r);                                                           // and operand
      Expr::ScalarFunction(f)                                                   // still one call
    }                                                                           // one level deeper would cost the planner far more than one operand
    l => {                                                                      // a new one
      let cols = &names(&l) | &names(&r);                                       // of both sides
      call("arith", vec![lit(text("", cols)), l, r])                            // one operator
    }                                                                           // the first link of a possible chain
  }                                                                             // both arms return a call of `arith`
}                                                                               // the caller has cast l and r already

/// The operand type of checked integer arithmetic, or None for any other expression.
pub fn int_arith(e: &Expr) -> Option<&DataType> {                               // the rules cast every operand to one type
  match e {                                                                     // only the calls made by the rules
    Expr::ScalarFunction(f) if f.func.name() == "arith" => match &f.args[1] {   // the first operand
      Expr::Cast(c) if c.field.data_type().is_integer() =>                      // the cast that the rules put there
        Some(c.field.data_type()),                                              // has the type
      _ => None,                                                                // decimal arithmetic in floats
    },                                                                          // args[0] is the text with the operators
    _ => None,                                                                  // another expression
  }                                                                             // a bare column is no arithmetic, whatever its type
}                                                                               // so the caller knows how to cast one more operand

fn decimal(v: f64) -> f64 {                                                     // the result of decimal arithmetic in binary: 0.30000000000000004 is 0.3
  let s: f64 = if v.fract() == 0.0 { v }                                        // a whole number is exact
    else { format!("{v:.14e}").parse().unwrap_or(v) };                          // the same with 15 digits
  if (s - v).abs() <= 4.0 * f64::EPSILON * v.abs() { s } else { v }             // only when that is as near as binary gets
}                                                                               // past 15 digits a double is left as computed

fn eval_arith(args: &[ColumnarValue]) -> DfResult<ColumnarValue> {              // one pass, which takes the place of a tree of calls
  let ColumnarValue::Scalar(ScalarValue::Utf8(Some(ops))) = &args[0] else {     // a literal made by the rules
    return exec_err!("arith: operators expected")                               // which no query can write
  };                                                                            // a wrong first argument is a bug of the rules
  let (ops, names) = ops.split_once('|').unwrap_or((ops, ""));                  // the operators, and the columns for an error
  let mut acc = args[1].clone();                                                // the first operand
  for (op, x) in ops.bytes().zip(&args[2..]) {                                  // the others with their operators
    let f = match op {                                                          // these kernels report an overflow
      b'+' => add,                                                              // the sum
      b'-' => sub,                                                              // the difference
      _ => mul as fn(&dyn Datum, &dyn Datum) -> Result<ArrayRef, ArrowError>    // the product
    };                                                                          // every one of them takes a constant on either side
    acc = apply(&acc, x, f)                                                     // on columns, constants or one of each
      .map_err(|_| overflow(&args[1].data_type(), names))?;                     // the only way they can fail
    acc = match acc {                                                           // floats stand for decimals
      ColumnarValue::Array(a) if a.data_type() == &DataType::Float64 =>         // a column of them
        ColumnarValue::Array(Arc::new(                                          // every value is cleaned
          cast_as::<Float64Array>(&a, &DataType::Float64, "float")?             // a double already
            .unary::<_, Float64Type>(decimal))),                                // 0.1 + 0.2 is 0.3
      ColumnarValue::Scalar(ScalarValue::Float64(Some(v))) =>                   // a constant
        ColumnarValue::Scalar(ScalarValue::Float64(Some(decimal(v)))),          // cleaned in the same way
      acc => acc,                                                               // integers are exact
    };                                                                          // `acc` is clean before the next operator uses it
  }                                                                             // next operand
  Ok(acc)                                                                       // the result
}                                                                               // the type is still that of the first operand

fn floats(name: &str, arity: usize,                                             // makes a function f(x) or f(x, digits)
  f: impl Fn(f64, i64) -> f64 + Send + Sync + 'static) -> ScalarUDF {           // from what it does to one value
  scalar_udf(name, arity, DataType::Float64, move |args| {                      // the answer is a float
    let len = batch_len(args);                                                  // how often a constant is repeated
    let x: Float64Array = cast_as(&to_array(&args[0], len)?,                    // what is rounded, cut or taken the root of
      &DataType::Float64, "float")?;                                            // a real becomes a double
    if args.len() == 1 {                                                        // no digits
      return Ok(ColumnarValue::Array(Arc::new(                                  // a null value gives a null answer
        x.unary::<_, Float64Type>(|v| f(v, 0)))));                              // f does not look at the 0
    }                                                                           // with digits
    let n: Int64Array = cast_as(&to_array(&args[1], len)?,                      // how many digits to keep
      &DataType::Int64, "digits")?;                                             // one count for each row
    let out: Float64Array = binary(&x, &n, &f)?;                                // null when either is
    Ok(ColumnarValue::Array(Arc::new(out)))                                     // the length is that of the batch
  })                                                                            // `f` was moved in, so the closure owns it
}                                                                               // the digits, where there are some, are cast to bigints

fn texts(name: &str,                                                            // makes a function that writes a float as text
  f: fn(f64, bool, &str, &str) -> String) -> ScalarUDF {                        // from the value, is it a real, 0.01 and 1e-2
  scalar_udf(name, 1, DataType::Utf8, move |args| {                             // the answer is text
    let a = to_array(&args[0], batch_len(args))?;                               // kept in their own type, to tell a real from a double
    let x: Float64Array = cast_as(&a, &DataType::Float64, "float")?;            // for a real only its size and sign are used
    let real = a.as_any().downcast_ref::<Float32Array>();                       // a real has fewer digits
    let one = |i: usize| match real {                                           // the shortest digits that read back
      Some(r) => f(x.value(i), true, &r.value(i).to_string(),                   // 0.1, not 0.10000000149011612
        &format!("{:e}", r.value(i))),                                          // and 1e-1
      None => f(x.value(i), false, &x.value(i).to_string(),                     // a double
        &format!("{:e}", x.value(i))),                                          // with its exponent
    };                                                                          // shortest forms, as Rust prints them
    let out: StringArray = (0..x.len()).map(|i|                                 // value by value
      (!x.is_null(i)).then(|| one(i))).collect();                               // the text of a null is null
    Ok(ColumnarValue::Array(Arc::new(out)))                                     // one text for each float
  })                                                                            // both texts are made, whichever `f` picks
}                                                                               // `f` is a plain function: no style needs a state

fn scaled(v: f64, n: i64, whole: impl Fn(f64) -> f64) -> f64 {                  // round v at n digits after the point
  if !v.is_finite() { return v; }                                               // infinities and NaN have no digits
  let p = 10f64.powi(n.clamp(-400, 400).unsigned_abs() as i32);                 // the power of ten
  let y = if n < 0 { v / p } else { v * p };                                    // the digits to keep stand before the point
  if !y.is_finite() || !p.is_finite() {                                         // the power or the product is too large for a double
    return if n < 0 { 0.0 } else { v };                                         // nothing is left, or nothing is cut
  }                                                                             // p and y are both finite from here on
  if n < 0 { whole(y) * p } else { whole(y) / p }                               // back
}                                                                               // scaling up and back can cost the last bit

fn stands_for(y: f64, x: f64) -> bool {                                         // a numeric held in a float: 267.49999999999994 is 267.5
  y.fract() != 0.0                                                              // an integer is itself
    && (y - x).abs() < (y.abs() * 4.0 * f64::EPSILON).min(0.125)                // a large number has few digits left
}                                                                               // four steps of a double at y: what one or two operations lose

fn remainder(x: f64, y: f64) -> f64 {                                           // of two numerics held in floats, with the sign of x
  let digits = |v: f64| {                                                       // v as an integer, and how many of its digits are behind the point
    let s = format!("{v:.14e}");                                                // the 15 digits that a double keeps
    let (m, e) = s.split_once('e')?;                                            // 1.25000000000000 and 0
    let m = m.replace('.', "");                                                 // the digits
    let short = m.trim_end_matches('0');                                        // those that count
    Some((short.parse::<i128>().unwrap_or(0),                                   // 125; a zero has no digits left
      (short.trim_start_matches('-').len() as i32 - 1                           // the digits behind the first one
        - e.parse::<i32>().ok()?).clamp(-400, 400)))                            // less the exponent: 2
  };                                                                            // the fraction's length is below 0 for 1200
  let exact = || {                                                              // as integers over one power of ten
    let ((a, i), (b, j)) = (digits(x)?, digits(y)?);                            // both
    let n = i.max(j).max(0);                                                    // the digits behind the point
    let up = |v: i128, k: i32| 10i128.checked_pow((n - k) as u32)               // the zeros that are missing
      .and_then(|p| v.checked_mul(p));                                          // none when 128 bits are too few
    format!("{}e-{n}", up(a, i)?.checked_rem(up(b, j)?)?)                       // the remainder of the integers
      .parse::<f64>().ok()                                                      // read as it is written
  };                                                                            // None when a number has no exponent or 128 bits overflow
  if x.fract() == 0.0 && y.fract() == 0.0 { x % y }                             // integers are exact
    else { exact().unwrap_or(x % y) }                                           // and floats too far apart for 128 bits are taken as they are
}                                                                               // y is not 0: the caller has refused that

fn half_away(y: f64) -> f64 {                                                   // a half goes away from zero
  let t = y.trunc();                                                            // towards zero
  if stands_for(y, t + 0.5f64.copysign(y)) { t + y.signum() }                   // a half: one further from zero
    else { y.round() }                                                          // anything else goes to the nearest
}                                                                               // the opposite of round_ties_even for 0.5, 2.5 and so on

fn cut(y: f64) -> f64 {                                                         // the digits behind the point go
  if stands_for(y, y.round()) { y.round() } else { y.trunc() }                  // 28.999999999999996 is 29
}                                                                               // below 0 it goes up, as trunc in SQL

fn round_items(a: &ArrayRef, whole: fn(f64) -> f64)                             // the numbers in an array, or in arrays of arrays
  -> DfResult<ArrayRef> {                                                       // rounded by `whole`
  let DataType::List(item) = a.data_type() else {                               // the numbers themselves
    return Ok(cast(&cast_as::<Float64Array>(a, &DataType::Float64, "float")?    // any numeric type, through a double
      .unary::<_, Float64Type>(whole), a.data_type())?);                        // and back in their own type
  };                                                                            // else one level more
  let l: ListArray = cast_as(a, a.data_type(), "array")?;                       // the arrays
  Ok(Arc::new(ListArray::try_new(Arc::clone(item), l.offsets().clone(),         // arrays of the same lengths
    round_items(l.values(), whole)?, l.nulls().cloned())?))                     // with new items, and null where they were
}                                                                               // the nesting may be of any depth

/// The text of a timestamp without the offset at its end:
/// a timestamp without a time zone ignores it.
pub fn no_zone(s: &str) -> &str {                                               // other text as it is
  let Some(t) = s.find(':') else { return s };                                  // the time of day starts before it
  match s[t..].find(['+', '-', 'Z', 'z']) {                                     // what stands behind the time
    Some(i) if s[t + i + 1..].trim_end().chars()                                // the rest of the text
      .all(|c| c.is_ascii_digit() || c == ':') =>                               // is an offset: +05, -03:30 or Z
      s[..t + i].trim_end(),                                                    // what stands before it
    _ => s,                                                                     // no offset, or text that the parser refuses
  }                                                                             // the colon keeps the hyphens of the date out of the search
}                                                                               // the caller reads what is left as a timestamp

/// Bytes from their text: '\x0405' in hexadecimal, or the letters themselves,
/// with \\ for one backslash and \001 for a byte in octal.
fn bytes(s: &str) -> Option<Vec<u8>> {                                          // none when it is neither
  if let Some(h) = s.strip_prefix("\\x") {                                      // hexadecimal
    let h = h.chars().filter(|c| !c.is_whitespace())                            // blanks may stand between the digits
      .map(|c| c.to_digit(16).map(|d| d as u8))                                 // from 0 to 15
      .collect::<Option<Vec<u8>>>()?;                                           // none if a letter is no digit
    return (h.len() % 2 == 0).then(||                                           // an odd count is no text of bytes
      h.chunks(2).map(|p| p[0] << 4 | p[1]).collect());                         // two digits for each byte
  }                                                                             // letters
  let (mut b, mut out) = (s.as_bytes(), Vec::with_capacity(s.len()));           // what is left, and the bytes
  while !b.is_empty() {                                                         // one after the other
    let (c, n) = match b {                                                      // the byte and the letters it takes
      [b'\\', b'\\', ..] => (b'\\', 2),                                         // one backslash
      [b'\\', i @ b'0'..=b'3', j @ b'0'..=b'7', k @ b'0'..=b'7', ..] =>         // three octal digits, up to \377
        ((i - b'0') << 6 | (j - b'0') << 3 | (k - b'0'), 4),                    // three bits from each of the last two
      [b'\\', ..] => return None,                                               // nothing else follows a backslash
      _ => (b[0], 1),                                                           // itself
    };                                                                          // c is the byte, n how much of the text to skip
    out.push(c);                                                                // the byte
    b = &b[n..];                                                                // the rest
  }                                                                             // `b` is empty: all of the text was read
  Some(out)                                                                     // as many bytes as the text named
}                                                                               // the caller words the error for text that is neither

/// Did a cast to a float make infinity of a finite value, or zero of another one?
fn lost(a: &ArrayRef, r: &ArrayRef) -> DfResult<bool> {                         // before and after
  if let (Some(a), Some(r)) = (a.as_any().downcast_ref::<ListArray>(),          // arrays
    r.as_any().downcast_ref::<ListArray>()) {                                   // which the cast left as long as they were
    let items = |l: &ListArray| l.values().slice(                               // the items in use
      l.value_offsets()[0] as usize,                                            // from the first item of the first array
      (l.value_offsets()[l.len()] - l.value_offsets()[0]) as usize);            // to the last one of the last
    return lost(&items(a), &items(r));                                          // one by one
  }                                                                             // plain values
  let r: Float64Array = cast_as(r, &DataType::Float64, "float")?;               // a real is a double as well
  if !r.values().iter().any(|v| v.is_infinite() || *v == 0.0) {                 // nothing that could be a loss
    return Ok(false);                                                           // so the values before the cast need no look
  }                                                                             // else the values before the cast decide
  if a.data_type().is_numeric() {                                               // from a number
    let a: Float64Array = cast_as(a, &DataType::Float64, "float")?;             // as a double
    return Ok(a.iter().zip(&r).any(|p| matches!(p, (Some(a), Some(r))           // any pair without a null
      if (r.is_infinite() && a.is_finite()) || (r == 0.0 && a != 0.0))));       // it was finite, or not zero
  }                                                                             // from text
  let a: StringArray = cast_as(a, &DataType::Utf8, "text")?;                    // the digits
  let digit = |s: &str| s.split(['e', 'E']).next()                              // the part before the exponent
    .is_some_and(|m| m.contains(|c: char| matches!(c, '1'..='9')));             // zero has no such digit
  Ok(a.iter().zip(&r).any(|p| matches!(p, (Some(a), Some(r))                    // the same for text
    if (r.is_infinite() && !a.to_ascii_lowercase().contains("inf"))             // '1e999', but not 'infinity'
      || (r == 0.0 && digit(a)))))                                              // '1e-999', but not '0.0'
}                                                                               // a null on either side is no loss

fn number_functions() -> Vec<ScalarUDF> {                                       // by the rule that uses them
  vec![                                                                         // arithmetic, floats and text
    ScalarUDF::from(FnScalarUdf {                                               // + - * in a chain
      name: "arith".into(),                                                     // see the function of that name
      ret: DataType::Null,                                                      // the type of the first operand, which is the second argument
      sig: Signature::variadic_any(Volatility::Immutable),                      // as many operands as the chain has
      eval: Arc::new(eval_arith) }),                                            // one function for a whole chain of + - * /
    floats("round_even", 2, |v, n| scaled(v, n, f64::round_ties_even)),         // round of a double precision
    floats("round_numeric", 2, |v, n| scaled(v, n, half_away)),                 // a half goes away from zero, as PostgreSQL has it
    floats("trunc_numeric", 2, |v, n| scaled(v, n, cut)),                       // trunc(x, n) is of numerics only
    floats("root", 1, |v, _| v.sqrt()),                                         // ClickHouse's sqrt
    scalar_udf("above_zero", 1, DataType::Float64, |args| {                     // the argument of a logarithm in PostgreSQL
      let x: Float64Array = cast_as(&to_array(&args[0], batch_len(args))?,      // the arguments
        &DataType::Float64, "float")?;                                          // a decimal or an integer comes as a double, too
      if let Some(v) = x.iter().flatten().find(|v| *v <= 0.0) {                 // the first that has no logarithm
        return exec_err!("cannot take logarithm of {}",                         // the wording of PostgreSQL's error
          if v == 0.0 { "zero" } else { "a negative number" });                 // which of the two it was
      }                                                                         // all are above 0, or null
      Ok(ColumnarValue::Array(Arc::new(x)))                                     // passed on unchanged to the engine's ln or log
    }),                                                                         // only the PostgreSQL rules wrap a logarithm in it
    floats("to_numeric", 1, |v, _| v),                                          // unchanged: the name tells the rules that this float is numeric
    scalar_udf("mod_numeric", 2, DataType::Float64, |args| {                    // x % y of numerics
      let n = batch_len(args);                                                  // as many remainders
      let x: Float64Array = cast_as(&to_array(&args[0], n)?,                    // what is divided
        &DataType::Float64, "float")?;                                          // a numeric held in a float
      let y: Float64Array = cast_as(&to_array(&args[1], n)?,                    // by what
        &DataType::Float64, "float")?;                                          // held in the same way
      let out: Float64Array = try_binary(&x, &y, |x, y|                         // only pairs without a null
        if y == 0.0 { Err(ArrowError::DivideByZero) }                           // an error, as for integers
        else { Ok(remainder(x, y)) })?;                                         // of the decimal values
      Ok(ColumnarValue::Array(Arc::new(out)))                                   // one remainder for each pair
    }),                                                                         // the plain % of the engine is binary and would show it
    texts("numeric_text", |_, _, plain, _| plain.to_string()),                  // never an exponent
    texts("pg_text", |v, real, plain, exp| {                                    // as PostgreSQL prints a float
      let Some((m, x)) = exp.split_once('e')                                    // the digits and the exponent
        .and_then(|(m, x)| Some((m, x.parse::<i32>().ok()?))) else {            // no exponent: not a finite number
        return if v.is_nan() { "NaN" }                                          // PostgreSQL's names of the special values
          else if v > 0.0 { "Infinity" }                                        // above every number
          else { "-Infinity" }.to_string();                                     // below every number
      };                                                                        // m and x are the digits and the exponent
      if (-4..if real { 6 } else { 15 }).contains(&x) { plain.to_string() }     // 0.0001, 100000
        else { format!("{m}e{}{:02}",                                           // too small or too large to write out
          if x < 0 { '-' } else { '+' }, x.abs()) }                             // 1e+15, 1e-05
    }),                                                                         // a negative number has its sign in `plain` and `m`
    texts("ch_text", |v, _, plain, exp| {                                       // as ClickHouse prints a float
      let small = v != 0.0 && v.abs() < 1e-6;                                   // below, an exponent is shorter
      if !v.is_finite() { plain.to_ascii_lowercase() }                          // inf, -inf and nan
        else if small || v.abs() >= 1e21 { exp.to_string() }                    // 1e21, without a plus sign
        else { plain.to_string() }                                              // every other number is written out
    }),                                                                         // a real gives its own shortest digits here too
    scalar_udf("float_numeric", 1, DataType::Float64, |args| {                  // a float as numeric keeps the digits that are certain
      let a = to_array(&args[0], batch_len(args))?;                             // real or double, which decides the digits
      let n = if a.data_type() == &DataType::Float32 { 5 } else { 14 };         // 6 digits of a real, 15 of a double
      let x: Float64Array = cast_as(&a, &DataType::Float64, "float")?;          // widened only after the choice of n
      Ok(ColumnarValue::Array(Arc::new(x.unary::<_, Float64Type>(|v|            // rounded through text, digit by digit
        format!("{v:.n$e}").parse().unwrap_or(v)))))                            // infinities are read back as they are
    }),                                                                         // 0.1 as a real becomes 0.1, not 0.10000000149
    ScalarUDF::from(FnScalarUdf {                                               // the items of arrays as whole numbers, still in their type
      name: "round_items".into(),                                               // for CAST(ARRAY[1.5, 2.5] AS int[])
      ret: DataType::Null,                                                      // the type of the second argument, the arrays
      sig: Signature::any(2, Volatility::Immutable),                            // whether the items are numeric, and the arrays
      eval: Arc::new(|args| {                                                   // all arrays of a batch at once
        let ColumnarValue::Scalar(ScalarValue::Boolean(Some(numeric)))          // the kind of the items
          = args[0] else {                                                      // a constant that the rule wrote
          return exec_err!("round_items: a constant was expected")              // it cannot differ from row to row
        };                                                                      // `numeric` is known for the whole batch
        Ok(ColumnarValue::Array(round_items(&to_array(&args[1], 1)?,            // the items, as `round` does
          if numeric { half_away } else { f64::round_ties_even })?))            // 2.5 is 3 as numeric, 2 as a double
    }) }),                                                                      // the shape of the arrays does not change
    ScalarUDF::from(FnScalarUdf {                                               // a cast to a float that refuses what a float cannot hold
      name: "in_range".into(),                                                  // the second argument, a null, stands for the wanted type
      ret: DataType::Null,                                                      // so the answer has the type of that argument
      sig: Signature::any(2, Volatility::Immutable),                            // the value and the null
      eval: Arc::new(|args| {                                                   // a number, a text or an array of them
        let a = to_array(&args[0], batch_len(args))?;                           // before the cast
        let r = cast(a.as_ref(), &args[1].data_type())?;                        // and after it; unreadable text is an error
        if lost(&a, &r)? {                                                      // infinity or zero came out of another number
          return exec_err!("out of range for type {}",                          // worded as PostgreSQL does for its casts
            if r.data_type().to_string().contains("Float32") { "real" }         // alone or in an array
            else { "double precision" });                                       // the wider float
        }                                                                       // nulls and NaN have passed too
        Ok(ColumnarValue::Array(r))                                             // every value is near what it was
    }) }),                                                                      // a plain cast would answer inf or 0
    scalar_udf("no_zone", 1, DataType::Utf8, |args| {                           // see the function of that name
      let a: StringArray = cast_as(&to_array(&args[0], batch_len(args))?,       // the timestamps
        &DataType::Utf8, "text")?;                                              // as they were written
      Ok(ColumnarValue::Array(Arc::new(a.iter()                                 // a text without an offset is not changed
        .map(|s| s.map(no_zone)).collect::<StringArray>())))                    // without their offsets
    }),                                                                         // a cast to a timestamp follows
    scalar_udf("text_bytes", 1, DataType::Binary, |args| {                      // CAST(x AS bytea)
      let a: StringArray = cast_as(&to_array(&args[0], batch_len(args))?,       // bytea as a user types it
        &DataType::Utf8, "text")?;                                              // in PostgreSQL's two ways to write bytes
      let one = |s: &str| bytes(s).ok_or_else(||                                // the bytes, or an error
        DataFusionError::Execution(format!(                                     // the message of PostgreSQL
          "invalid input syntax for type bytea: \"{s}\"")));                    // with the text that is wrong
      let out = a.iter().map(|s| s.map(one).transpose())                        // a null has no bytes
        .collect::<DfResult<Vec<_>>>()?;                                        // the first error ends it
      Ok(ColumnarValue::Array(Arc::new(out.iter()                               // from the bytes of each row
        .map(|b| b.as_deref()).collect::<BinaryArray>())))                      // one column of them
    }),                                                                         // L stores the result as byte vectors
  ]                                                                             // not registered: only the rules reach them, through `call`
}                                                                               // `call` finds them by name

// ── sum with a check for overflow ────────────────────────────────────────────

const WIDE: DataType = DataType::Decimal128(38, 0);                             // 128 bits cannot overflow by adding bigints

/// The built-in sum of integers, kept in 128 bits; the answer is a bigint or an error.
#[derive(Debug, PartialEq, Eq, Hash)]                                           // the engine merges equal aggregates of one query
struct CheckedSum { sig: Signature }                                            // of the built-in

pub fn checked_sum() -> Arc<AggregateUDF> {                                     // one for the process
  static SUM: OnceLock<Arc<AggregateUDF>> = OnceLock::new();                    // built once
  Arc::clone(SUM.get_or_init(|| Arc::new(AggregateUDF::from(                    // shared by all queries
    CheckedSum { sig: sum_udaf().signature().clone() }))))                      // it takes what the built-in takes
}                                                                               // it replaces `sum` over integers in the rules

/// Whether an aggregate is this sum: the pushed form has to check as well.
pub fn is_checked(f: &AggregateUDF) -> bool {                                   // for the pushdown
  f.inner().is::<CheckedSum>()                                                  // by its type
}                                                                               // the name alone would not do: both are called sum

fn widen(values: &[ArrayRef]) -> DfResult<Vec<ArrayRef>> {                      // the argument for the inner sum
  let a: Int64Array = cast_as(&values[0], &DataType::Int64, "bigint")?;         // the signature made it a bigint
  Ok(vec![Arc::new(a.unary::<_, Decimal128Type>(|v| v as i128)                  // the same number in 128 bits
    .with_precision_and_scale(38, 0)?)])                                        // 38 digits, none behind the point
}                                                                               // the check for bigint comes only at the end

fn wide<T>(args: AccumulatorArgs, f: impl FnOnce(AccumulatorArgs) -> T)         // makes the inner sum with f
  -> T {                                                                        // which sees decimals
  f(AccumulatorArgs {                                                           // the same call
    return_field: Arc::new(Field::new(args.name, WIDE, true)),                  // the inner sum is chosen by this type
    ..args })                                                                   // the rest is as it was
}                                                                               // only the declared result changes, not the argument

impl AggregateUDFImpl for CheckedSum {                                          // everything but the state is the built-in's
  fn name(&self) -> &str { "sum" }                                              // so the column is named as before
  fn signature(&self) -> &Signature { &self.sig }                               // integers become bigint
  fn return_type(&self, _: &[DataType]) -> DfResult<DataType> {                 // for the plan
    Ok(DataType::Int64)                                                         // a bigint, however narrow the argument
  }                                                                             // the engine's own sum says the same
  fn state_fields(&self, args: StateFieldsArgs)                                 // what the partitions exchange
    -> DfResult<Vec<Arc<Field>>> {                                              // the columns of a partial sum
    sum_udaf().state_fields(StateFieldsArgs {                                   // those of the built-in
      return_field: Arc::new(Field::new(args.name, WIDE, true)),                // for decimals
      ..args })                                                                 // and the rest of the call
  }                                                                             // so a partial sum can pass the range of a bigint
  fn accumulator(&self, args: AccumulatorArgs)                                  // no groups, or DISTINCT
    -> DfResult<Box<dyn Accumulator>> {                                         // adds up one group
    let name = summed(&args);                                                   // the message names the column, if there is one
    Ok(Box::new(CheckedAcc(                                                     // a check around the built-in
      wide(args, |a| sum_udaf().accumulator(a))?, name)))                       // which adds in 128 bits
  }                                                                             // each partition has one of these
  fn create_sliding_accumulator(&self, args: AccumulatorArgs)                   // a moving window
    -> DfResult<Box<dyn Accumulator>> {                                         // which also takes rows away
    let name = summed(&args);                                                   // taken before `args` is moved
    Ok(Box::new(CheckedAcc(                                                     // the same check
      wide(args, |a| sum_udaf().create_sliding_accumulator(a))?, name)))        // around the built-in's window form
  }                                                                             // only frames that move their start need it
  fn groups_accumulator_supported(&self, args: AccumulatorArgs) -> bool {       // can one object add up all groups
    !args.is_distinct                                                           // as the built-in: DISTINCT needs a set for each group
  }                                                                             // false sends the engine to `accumulator` above
  fn create_groups_accumulator(&self, args: AccumulatorArgs)                    // GROUP BY
    -> DfResult<Box<dyn GroupsAccumulator>> {                                   // adds up all groups at once
    let name = summed(&args);                                                   // all groups share one column
    Ok(Box::new(CheckedAcc(                                                     // the check once more
      wide(args, |a| sum_udaf().create_groups_accumulator(a))?, name)))         // around the built-in's grouped form
  }                                                                             // the fast path for GROUP BY
}                                                                               // plain, windowed and grouped sums all go through the check

/// An accumulator whose argument is widened and whose answer is checked,
/// and the column it adds up.
struct CheckedAcc<A: ?Sized>(Box<A>, String);                                   // for one group or for many

fn summed(args: &AccumulatorArgs) -> String {                                   // the column a sum adds up, if it is one
  let mut e = Arc::clone(&args.exprs[0]);                                       // its argument
  while let (None, [x]) = (e.downcast_ref::<Column>(),                          // not a column yet
    e.children().as_slice()) {                                                  // but made of one other expression, such as a cast
    let x = Arc::clone(x); e = x;                                               // look inside it
  }                                                                             // only a chain of one-argument expressions is followed
  e.downcast_ref::<Column>()                                                    // what is left
    .map_or(String::new(), |c| c.name().to_string())                            // no name for a constant or for a + b
}                                                                               // an error without a name still names the type

fn fits(v: i128, name: &str) -> DfResult<i64> {                                 // a bigint or an error, never a wrapped sum
  i64::try_from(v).map_err(|_| overflow(&DataType::Int64, name))                // as PostgreSQL words it
}                                                                               // 128 bits hold 2^64 bigints, so v itself is right

impl fmt::Debug for CheckedAcc<dyn Accumulator> {                               // the planner prints accumulators
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }    // the inner one
}                                                                               // the name is not shown

impl Accumulator for CheckedAcc<dyn Accumulator> {                              // one group at a time
  fn update_batch(&mut self, v: &[ArrayRef]) -> DfResult<()> {                  // more rows
    self.0.update_batch(&widen(v)?)                                             // are added in 128 bits
  }                                                                             // so it cannot overflow before the end
  fn retract_batch(&mut self, v: &[ArrayRef]) -> DfResult<()> {                 // rows that left the window
    self.0.retract_batch(&widen(v)?)                                            // are taken away in 128 bits
  }                                                                             // a sum out of range may come back into it
  fn supports_retract_batch(&self) -> bool {                                    // can rows be taken away
    self.0.supports_retract_batch()                                             // when the inner one can
  }                                                                             // the engine asks before it picks this form
  fn merge_batch(&mut self, s: &[ArrayRef]) -> DfResult<()> {                   // sums of other partitions
    self.0.merge_batch(s)                                                       // are wide already
  }                                                                             // only the rows of the argument need widening
  fn state(&mut self) -> DfResult<Vec<ScalarValue>> { self.0.state() }          // the sum so far, still wide
  fn size(&self) -> usize { self.0.size() }                                     // memory held
  fn evaluate(&mut self) -> DfResult<ScalarValue> {                             // the answer
    match self.0.evaluate()? {                                                  // in 128 bits
      ScalarValue::Decimal128(None, ..) => Ok(ScalarValue::Int64(None)),        // no rows, or only nulls
      ScalarValue::Decimal128(Some(v), ..) =>                                   // the exact sum
        Ok(ScalarValue::Int64(Some(fits(v, &self.1)?))),                        // as a bigint, if it fits
      v => exec_err!("sum: unexpected state {v:?}"),                            // the inner sum returns decimals
    }                                                                           // the name of the column is in self.1
  }                                                                             // the state stays: a window adds rows and asks again
}                                                                               // used without GROUP BY, for DISTINCT and for windows

impl GroupsAccumulator for CheckedAcc<dyn GroupsAccumulator> {                  // many groups at once
  fn update_batch(&mut self, v: &[ArrayRef], g: &[usize],                       // the rows and the group of each
    f: Option<&BooleanArray>, n: usize) -> DfResult<()> {                       // which rows count, and how many groups there are
    self.0.update_batch(&widen(v)?, g, f, n)                                    // each row is added to its group in 128 bits
  }                                                                             // the inner one also keeps the groups without a value
  fn merge_batch(&mut self, s: &[ArrayRef], g: &[usize], n: usize)              // partial sums and their groups
    -> DfResult<()> {                                                           // from other partitions
    self.0.merge_batch(s, g, n)                                                 // they are wide already
  }                                                                             // the group numbers are those of this partition
  fn state(&mut self, e: EmitTo) -> DfResult<Vec<ArrayRef>> {                   // the sums so far, of all or the first groups
    self.0.state(e)                                                             // still wide
  }                                                                             // what it gives out is removed from the inner state
  fn convert_to_state(&self, v: &[ArrayRef], f: Option<&BooleanArray>)          // when there is a group for nearly every row
    -> DfResult<Vec<ArrayRef>> {                                                // each row becomes a partial sum of its own
    self.0.convert_to_state(&widen(v)?, f)                                      // a wide one
  }                                                                             // it saves the hash table when grouping does not pay
  fn size(&self) -> usize { self.0.size() }                                     // memory held
  fn evaluate(&mut self, e: EmitTo) -> DfResult<ArrayRef> {                     // the answers
    let a: Decimal128Array = cast_as(&self.0.evaluate(e)?, &WIDE, "sum")?;      // in 128 bits
    let out: Int64Array = a.try_unary(|v| fits(v, &self.1))?;                   // each must fit; nulls are not looked at
    Ok(Arc::new(out))                                                           // bigints
  }                                                                             // one sum out of range fails the query, not only its group
}                                                                               // every method but evaluate only widens or passes on

/// Seconds since 1970 as timestamps; one that L cannot hold is an error.
fn epoch(secs: &ArrayRef) -> DfResult<ArrayRef> {                               // any numbers
  let s: Int64Array = cast_as(secs, &DataType::Int64, "seconds")?;              // without a fraction
  let out: TimestampNanosecondArray = s.try_unary(|s|                           // nulls are not looked at
    s.checked_mul(NS_PER_SEC).ok_or_else(||                                     // years from 1677 to 2262 fit in 64 bits
      DataFusionError::Execution("timestamp out of range".to_string())))?;      // any other is refused
  Ok(Arc::new(out))                                                             // in nanoseconds
}                                                                               // shared by toDateTime and fromUnixTimestamp

fn civil_from_days(z: i64) -> (i64, u32, u32) {                                 // year, month and day of a day counted from 1970
  let z = z + 719_468;                                                          // counted from 0000-03-01, so that a leap day ends a year
  let era = if z >= 0 { z } else { z - 146_096 } / 146_097;                     // the Gregorian calendar repeats every 400 years
  let doe = (z - era * 146_097) as u64;                                         // the day within these 400 years, never below 0
  let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;            // the year within them, without the leap days before it
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);                            // the day of the year that starts in March
  let mp = (5 * doy + 2) / 153;                                                 // its month from 0: five months have 153 days
  let d = doy - (153 * mp + 2) / 5 + 1;                                         // the day of the month, from 1
  let m = if mp < 10 { mp + 3 } else { mp - 9 };                                // March is 0, and January is 10
  (yoe as i64 + era * 400 + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)     // January and February belong to the next year
}                                                                               // right for years before 0 as well

/// Times, timespans and timestamps as the integers they are made of, a uuid as its text; anything else as it is.
fn lanes(a: &ArrayRef) -> DfResult<ArrayRef> {                                  // for ordering and hashing
  Ok(match a.data_type() {                                                      // only types that Arrow's hash or order below cannot take change
    DataType::Time32(_) | DataType::Time64(_) | DataType::Duration(_)           // times of day and timespans
      | DataType::Timestamp(..) => cast(a, &DataType::Int64)?,                  // the same count, infinities included
    DataType::FixedSizeBinary(16) => uuid_text(a)?,                             // 36 characters
    _ => Arc::clone(a),                                                         // not a time
  })                                                                            // texts and numbers keep their own order
}                                                                               // the shape and the nulls are unchanged

// ── Aggregate UDAFs: argMin / argMax (exact 64-bit OrdKey) ───────────────────

#[derive(Copy, Clone, Debug, PartialEq)]                                        // cheap to pass by value
enum OrdKey {                                                                   // the key of a row, by which argMin and argMax choose
  I64(i64),                                                                     // integers, dates and times: all 64 bits are compared
  F64(f64),                                                                     // floats and decimals
}                                                                               // all keys of one column are of one kind

impl OrdKey {                                                                   // how keys compare
  #[inline]                                                                     // it runs once for each row
  fn is_better(a: Self, b: Self, is_max: bool) -> bool {                        // does a replace b
    let ord = match (a, b) {                                                    // a before b, after it or the same
      (Self::I64(x), Self::I64(y)) => x.cmp(&y),                                // as integers, so large ones stay apart
      (Self::F64(x), Self::F64(y)) => x.total_cmp(&y),                          // in the total order of floats
      (Self::I64(x), Self::F64(y)) => (x as f64).total_cmp(&y),                 // a mix, which one column never gives
      (Self::F64(x), Self::I64(y)) => x.total_cmp(&(y as f64)),                 // the same mix the other way round
    };                                                                          // -0.0 sorts below 0.0 here
    if is_max { ord.is_gt() } else { ord.is_lt() }                              // a tie is not better: the first row stays
  }                                                                             // strict, so equal keys never replace each other
}                                                                               // argMin and argMax differ in this one flag

#[derive(Debug)]                                                                // the engine asks for it
struct ArgExtremaAcc {                                                          // the best row so far of one group
  is_max: bool,                                                                 // argMax, else argMin
  val_type: DataType,                                                           // the type of the answer
  best_key: Option<OrdKey>,                                                     // none until a row takes part
  best_val: ScalarValue,                                                        // the value beside that key
}                                                                               // one is allocated for each group

impl ArgExtremaAcc {                                                            // what both ways to add rows share
  fn new(is_max: bool, val_type: DataType) -> Self {                            // for a group without rows
    let best_val = ScalarValue::try_from(&val_type)                             // a null of the answer's type
      .unwrap_or(ScalarValue::Null);                                            // or one without a type
    Self { is_max, val_type, best_key: None, best_val }                         // the answer when no row takes part
  }                                                                             // the answer has its type even without rows

  #[inline]                                                                     // the loop over a batch, made for each type of key
  fn scan(&mut self, vals: &dyn Array,                                          // finds the best row of a batch
    mut next_key: impl FnMut(usize) -> Option<OrdKey>)                          // the key of a row, none for a null
    -> Option<usize> {                                                          // none when no row beats the ones before
    let (is_max, mut best, mut win) = (self.is_max, self.best_key, None);       // copies for the loop
    let nulls = vals.logical_nulls();                                           // of a dictionary too
    for i in 0..vals.len() {                                                    // in the order of the rows
      if nulls.as_ref().is_some_and(|n| n.is_null(i)) {                         // a row without a value
        continue;                                                               // does not take part, whatever its key
      }                                                                         // a value is there
      let Some(cand) = next_key(i) else { continue };                           // nor does one without a key
      if best.map_or(true, |cur| OrdKey::is_better(cand, cur, is_max)) {        // the first, or a better one
        best = Some(cand);                                                      // the key to beat from now on
        win = Some(i);                                                          // the row it stands in
      }                                                                         // a worse or equal row leaves the state alone
    }                                                                           // `win` is the last row that improved the key
    self.best_key = best;                                                       // for the next batch
    win                                                                         // the caller takes the value from this row
  }                                                                             // merge_batch uses it on partial states
}                                                                               // only the reading of keys differs between the callers

macro_rules! scan_int_key {                                                     // the scan for one type of integer keys
  ($self:ident, $keys:ident, $n:ident, $ty:ty, $conv:expr) => {{                // the state, the keys, the values, the array type, the cast to 64 bits
    let a = $keys.as_any().downcast_ref::<$ty>().unwrap();                      // the type was matched by the caller
    if a.null_count() == 0 {                                                    // the usual column
      let s = a.values();                                                       // the bare numbers
      $self.scan($n.as_ref(), |i| Some(OrdKey::I64(($conv)(s[i]))))             // no key needs a test for null
    } else {                                                                    // some keys are null
      $self.scan($n.as_ref(), |i|                                               // a null key is no key
        (!a.is_null(i)).then(|| OrdKey::I64(($conv)(a.value(i)))))              // the others in 64 bits
    }                                                                           // both arms give the winning row, or none
  }};                                                                           // the closure is compiled for each integer type
}                                                                               // every integer type is compared in 64 bits

impl Accumulator for ArgExtremaAcc {                                            // how the engine feeds argMin and argMax
  fn update_batch(&mut self, values: &[ArrayRef]) -> DfResult<()> {             // the values and the keys of more rows
    let (vals, keys) = (&values[0], &lanes(&values[1])?);                       // times are ordered as integers
    let win = match keys.data_type() {                                          // the best row of the batch, by the type of the keys
      DataType::Int64 => scan_int_key!(self, keys, vals, Int64Array,            // bigints, times and timestamps
        |v: i64| v),                                                            // are 64 bits wide already
      DataType::Int32 => scan_int_key!(self, keys, vals, Int32Array,            // integers of 4 bytes
        |v: i32| v as i64),                                                     // become 8 bytes wide
      DataType::Int16 => scan_int_key!(self, keys, vals, Int16Array,            // integers of 2 bytes
        |v: i16| v as i64),                                                     // keep their sign when they are widened
      DataType::Int8 => scan_int_key!(self, keys, vals, Int8Array,              // integers of one byte with a sign
        |v: i8| v as i64),                                                      // below 0 stay below 0
      DataType::UInt64 => scan_int_key!(self, keys, vals, UInt64Array,          // may be too large for a bigint
        |v: u64| (v ^ 1 << 63) as i64),                                         // so the top bit is turned: the order stays the same
      DataType::UInt32 => scan_int_key!(self, keys, vals, UInt32Array,          // 4 bytes without a sign
        |v: u32| v as i64),                                                     // fit in 8 bytes with one
      DataType::UInt16 => scan_int_key!(self, keys, vals, UInt16Array,          // 2 bytes without a sign
        |v: u16| v as i64),                                                     // fit as well
      DataType::UInt8 => scan_int_key!(self, keys, vals, UInt8Array,            // one byte without a sign
        |v: u8| v as i64),                                                      // from 0 to 255
      DataType::Date32 => scan_int_key!(self, keys, vals, Date32Array,          // dates
        |v: i32| v as i64),                                                     // as days since 1970
      DataType::Float64 => {                                                    // double precision
        let a = keys.as_any().downcast_ref::<Float64Array>().unwrap();          // the keys as doubles
        self.scan(vals.as_ref(), |i| {                                          // `vals` decides about nulls first
          (!a.is_null(i) && !a.value(i).is_nan())                               // NaN is a null key
            .then(|| OrdKey::F64(a.value(i)))                                   // any other is compared as it is
        })                                                                      // one comparison a row, without allocation
      }                                                                         // a column of NaN only gives no answer
      DataType::Float32 => {                                                    // kept in four bytes: only the key found is widened
        let a = keys.as_any().downcast_ref::<Float32Array>().unwrap();          // the keys as reals
        self.scan(vals.as_ref(), |i| {                                          // the same scan
          (!a.is_null(i) && !a.value(i).is_nan())                               // null and NaN take no part
            .then(|| OrdKey::F64(a.value(i) as f64))                            // a double holds every real exactly
        })                                                                      // no digit is lost by the widening
      }                                                                         // below: refused types, then those that need a cast
      t if !t.is_numeric() && *t != DataType::Boolean => return exec_err!(      // text would read as null
        "argMin and argMax cannot order by a value of type {t}"),               // so it is refused
      _ => {                                                                    // decimals and booleans
        let c = cast(keys.as_ref(), &DataType::Float64)?;                       // as doubles: true is 1
        let a = c.as_any().downcast_ref::<Float64Array>().unwrap();             // the converted keys
        self.scan(vals.as_ref(), |i| {                                          // the scan of the doubles
          (!a.is_null(i) && !a.value(i).is_nan())                               // the same rule as for floats
            .then(|| OrdKey::F64(a.value(i)))                                   // a long decimal loses its last digits here
        })                                                                      // `c` must live until the scan is over
      }                                                                         // true wins over false in argMax
    };                                                                          // `best_key` is already up to date, the value is not
    if let Some(i) = win {                                                      // this batch has a better row
      let sv = ScalarValue::try_from_array(vals.as_ref(), i)?;                  // the value in it
      self.best_val = sv.cast_to(&self.val_type).unwrap_or(sv);                 // a symbol becomes a text
    }                                                                           // otherwise the old answer stays
    Ok(())                                                                      // the state is up to date
  }                                                                             // states and batches use the same scan

  fn evaluate(&mut self) -> DfResult<ScalarValue> {                             // the answer of the group
    Ok(self.best_val.clone())                                                   // null when no row took part
  }                                                                             // cloned, since a window asks more than once
  fn size(&self) -> usize {                                                     // for the engine's count of memory
    std::mem::size_of_val(self)                                                 // a long text in the value is not counted
  }                                                                             // the engine only needs the order of magnitude
  fn state(&mut self) -> DfResult<Vec<ScalarValue>> {                           // what another partition needs to go on
    let (ki, kf, kind) = match self.best_key {                                  // a key of either kind in fixed columns
      None => (None, None, 0u8),                                                // no row so far
      Some(OrdKey::I64(v)) => (Some(v), None, 1),                               // an integer key
      Some(OrdKey::F64(v)) => (None, Some(v), 2),                               // a float key
    };                                                                          // a kind is needed: None in both columns means no row
    Ok(vec![                                                                    // in the order of state_fields
      self.best_val.clone(),                                                    // already in the type of the answer
      ScalarValue::Int64(ki),                                                   // key_i64
      ScalarValue::Float64(kf),                                                 // key_f64
      ScalarValue::UInt8(Some(kind)),                                           // key_kind
    ])                                                                          // merge_batch reads them by position, not by name
  }                                                                             // the partitions agree on these four types
  fn merge_batch(&mut self, states: &[ArrayRef]) -> DfResult<()> {              // the best rows of other partitions
    let kis = states[1].as_any().downcast_ref::<Int64Array>().unwrap();         // the integer keys
    let kfs = states[2].as_any().downcast_ref::<Float64Array>().unwrap();       // the float keys
    let kinds = states[3].as_any().downcast_ref::<UInt8Array>().unwrap();       // which of the two counts
    let win = self.scan(states[0].as_ref(), |i| {                               // as if they were rows
      if kinds.is_null(i) {                                                     // a partial state without a kind
        return None;                                                            // has no key
      }                                                                         // `value` is safe to read from here on
      match kinds.value(i) {                                                    // as `state` wrote it
        1 if !kis.is_null(i) => Some(OrdKey::I64(kis.value(i))),                // 1 is an integer
        2 if !kfs.is_null(i) => Some(OrdKey::F64(kfs.value(i))),                // 2 is a float
        _ => None,                                                              // 0 is a partition where no row took part
      }                                                                         // an unknown kind counts as no row
    });                                                                         // the scan skips partitions whose value is null
    if let Some(i) = win {                                                      // one of them is better
      self.best_val = ScalarValue::try_from_array(states[0].as_ref(), i)?;      // its value has the final type already
    }                                                                           // otherwise nothing changes
    Ok(())                                                                      // merged
  }                                                                             // on a tie the partition read first wins
}                                                                               // the value is only fetched for a winner, once a batch

#[derive(Debug, PartialEq, Eq, Hash)]                                           // two equal calls in one query share a state
struct ArgExtremaUdaf {                                                         // the declaration of argMin or argMax
  name: String,                                                                 // argmin or argmax
  is_max: bool,                                                                 // which of the two
  sig: Signature,                                                               // two arguments
}                                                                               // the planner sees it, the accumulator does the work

impl ArgExtremaUdaf {                                                           // how it is made
  fn new(name: &str, is_max: bool) -> Self {                                    // once for each of the two
    Self { name: name.to_string(), is_max,                                      // the value and the key can have any type
      sig: Signature::any(2, Volatility::Immutable) }                           // the same rows give the same answer
  }                                                                             // a query's argMin is looked up in lower case
}                                                                               // both live in the registry for the whole process

impl AggregateUDFImpl for ArgExtremaUdaf {                                      // what the planner asks
  fn name(&self) -> &str { &self.name }                                         // the name in a query
  fn signature(&self) -> &Signature { &self.sig }                               // any value, any key
  fn return_type(&self, arg_types: &[DataType]) -> DfResult<DataType> {         // that of the first argument
    match &arg_types[0] {                                                       // the value to return
      DataType::Dictionary(_, val) => Ok((**val).clone()),                      // a symbol comes out as text
      other => Ok(other.clone()),                                               // anything else as it is
    }                                                                           // symbols are kept as text, not as a number of one batch
  }                                                                             // the evaluated value is cast to it
  fn state_fields(&self,                                                        // what the partitions exchange
    args: datafusion::logical_expr::function::StateFieldsArgs)                  // with the type of the answer
    -> DfResult<Vec<Arc<Field>>> {                                              // four columns
    Ok(vec![                                                                    // one row for each group and partition
      Arc::new(Field::new("val", args.return_type().clone(), true)),            // the best value
      Arc::new(Field::new("key_i64", DataType::Int64, true)),                   // its key, when that is an integer
      Arc::new(Field::new("key_f64", DataType::Float64, true)),                 // or when it is a float
      Arc::new(Field::new("key_kind", DataType::UInt8, false)),                 // 0 none, 1 integer, 2 float
    ])                                                                          // the names are never read, the order is
  }                                                                             // a key fits into one row whatever its type is
  fn accumulator(&self,                                                         // the state of one group
    acc: datafusion::logical_expr::function::AccumulatorArgs)                   // with the type of the answer
    -> DfResult<Box<dyn Accumulator>> {                                         // the engine keeps one for each
    Ok(Box::new(ArgExtremaAcc::new(                                             // without a row yet
      self.is_max, acc.return_field.data_type().clone())))                      // the type from return_type
  }                                                                             // one box a group: there is no form for many groups at once
}                                                                               // they differ in is_max and in the name

// ── Exact distinct count UDAF (`uniq`, `uniqExact`) ──────────────────────────

#[derive(Debug, Default)]                                                       // starts with empty sets
struct UniqAcc {                                                                // the distinct values of one group; a column fills one of the sets
  int_set: HashSet<i64>,                                                        // integers and times
  bits_set: HashSet<u64>,                                                       // floats by their bits
  str_set: HashSet<String>,                                                     // texts
}                                                                               // all three at once would be a bug: a column has one type

impl UniqAcc {                                                                  // the set of texts
  #[inline]                                                                     // it is called in the loops below
  fn insert_str(&mut self, s: &str) {                                           // adds a text
    if !self.str_set.contains(s) {                                              // a new one only
      self.str_set.insert(s.to_owned());                                        // so a repeated text is not copied
    }                                                                           // either way the set holds it now
  }                                                                             // a lookup first, for most texts repeat
}                                                                               // numbers go into their sets directly

macro_rules! insert_int_uniq {                                                  // adds a column of integers
  ($self:ident, $arr:ident, $ty:ty, $conv:expr) => {{                           // the state, the column, its array type, the cast to 64 bits
    let pa = $arr.as_any().downcast_ref::<$ty>().unwrap();                      // the arm of the match has checked the type
    if pa.null_count() == 0 {                                                   // no null in it
      for &v in pa.values() { $self.int_set.insert(($conv)(v)); }               // every number
    } else {                                                                    // with nulls
      for i in 0..pa.len() {                                                    // the values under nulls are not meant to be read
        if !pa.is_null(i) { $self.int_set.insert(($conv)(pa.value(i))); }       // a null is not counted
      }                                                                         // the test for null costs more than the loop without it
    }                                                                           // the numbers are in the set whichever loop ran
  }};                                                                           // the block has no value
}                                                                               // each arm below names the cast that its type needs

impl Accumulator for UniqAcc {                                                  // how the engine feeds uniq
  fn update_batch(&mut self, values: &[ArrayRef]) -> DfResult<()> {             // more rows of the group
    let arr = &lanes(&values[0])?;                                              // times are counted as integers
    if arr.is_empty() {                                                         // an empty batch
      return Ok(());                                                            // adds nothing
    }                                                                           // there are rows
    match arr.data_type() {                                                     // the set depends on the type
      DataType::Dictionary(k, v)                                                // symbols: numbers that stand for texts
        if **k == DataType::Int32 && **v == DataType::Utf8 => {                 // in the form the bridge makes
        let da = arr.as_any()                                                   // the column of symbols
          .downcast_ref::<DictionaryArray<Int32Type>>().unwrap();               // the guard has checked it
        let vals = da.values().as_any()                                         // the texts, each stored once
          .downcast_ref::<StringArray>().unwrap();                              // checked as well
        let keys = da.keys();                                                   // the number of the text in each row
        let mut seen = vec![false; vals.len()];                                 // a dictionary may hold texts that no row has
        if keys.null_count() == 0 {                                             // no row is null
          for &k in keys.values() {                                             // only numbers are looked at, no text
            if let Some(s) = seen.get_mut(k as usize) { *s = true; }            // this text occurs
          }                                                                     // a number out of range is skipped, not an error
        } else {                                                                // some rows are null
          for i in 0..keys.len() {                                              // the keys are read one by one because of the nulls
            if !keys.is_null(i) {                                               // a null symbol is not counted
              if let Some(s) = seen.get_mut(keys.value(i) as usize) {           // the flag of its text
                *s = true;                                                      // it occurs
              }                                                                 // `get_mut` guards against a damaged number
            }                                                                   // one flag is written, whatever the length of the text
          }                                                                     // the flags cost one byte for each text
        }                                                                       // now every text in use is marked
        for (k, hit) in seen.into_iter().enumerate() {                          // k is the place in the dictionary
          if hit && !vals.is_null(k) { self.insert_str(vals.value(k)); }        // once, however many rows have it
        }                                                                       // each text was looked up at most once for this batch
      }                                                                         // other dictionaries fall to the last arm
      DataType::Utf8 => {                                                       // plain text
        let sa = arr.as_any().downcast_ref::<StringArray>().unwrap();           // the texts in the column
        for i in 0..sa.len() {                                                  // each text
          if !sa.is_null(i) { self.insert_str(sa.value(i)); }                   // nulls are left out
        }                                                                       // an empty text is a value and counts
      }                                                                         // no null text gets into the set
      DataType::LargeUtf8 => {                                                  // text with 64-bit offsets
        let sa = arr.as_any().downcast_ref::<LargeStringArray>().unwrap();      // the long column
        for i in 0..sa.len() {                                                  // one by one
          if !sa.is_null(i) { self.insert_str(sa.value(i)); }                   // nulls do not count
        }                                                                       // the length of the offsets makes no difference to the count
      }                                                                         // the text itself is the same as in the arm above
      DataType::Utf8View => {                                                   // text that points into shared buffers
        let sa = arr.as_any().downcast_ref::<StringViewArray>().unwrap();       // the views
        for i in 0..sa.len() {                                                  // view by view
          if !sa.is_null(i) { self.insert_str(sa.value(i)); }                   // but no null
        }                                                                       // short texts lie in the view, long ones in its buffers
      }                                                                         // the three text arms fill the same set
      DataType::Int64 => insert_int_uniq!(self, arr, Int64Array, |v: i64| v),   // bigints, times and timestamps
      DataType::Int32 => insert_int_uniq!(self, arr, Int32Array,                // the same set for narrower integers
        |v: i32| v as i64),                                                     // as 64 bits
      DataType::Int16 => insert_int_uniq!(self, arr, Int16Array,                // smallints
        |v: i16| v as i64),                                                     // are counted by value
      DataType::Int8 => insert_int_uniq!(self, arr, Int8Array,                  // signed bytes
        |v: i8| v as i64),                                                      // from -128 to 127
      DataType::UInt32 => insert_int_uniq!(self, arr, UInt32Array,              // 32 bits without a sign
        |v: u32| v as i64),                                                     // always fit in 64
      DataType::UInt16 => insert_int_uniq!(self, arr, UInt16Array,              // 16 bits without a sign
        |v: u16| v as i64),                                                     // never turn negative
      DataType::UInt8 => insert_int_uniq!(self, arr, UInt8Array,                // 8 bits without a sign
        |v: u8| v as i64),                                                      // stay from 0 to 255
      DataType::Date32 => insert_int_uniq!(self, arr, Date32Array,              // dates
        |v: i32| v as i64),                                                     // are counted as days
      DataType::Float64 | DataType::Float32 => {                                // both kinds of floats
        let fa: Float64Array = cast_as(arr, &DataType::Float64, "uniq f64")?;   // a real and its double count alike
        for i in 0..fa.len() {                                                  // float by float
          if !fa.is_null(i) {                                                   // a null is no value
            let v = fa.value(i);                                                // one float
            if !v.is_nan() {                                                    // NaN is not counted: it stands for a null
              self.bits_set.insert((if v == 0.0 { 0.0 } else { v }).to_bits()); // -0.0 and 0.0 are one value
            }                                                                   // NaN payloads are not told apart either
          }                                                                     // only numbers were added
        }                                                                       // `bits_set` now covers this batch
      }                                                                         // decimals are not here: they are counted by their text
      DataType::Binary | DataType::LargeBinary | DataType::BinaryView           // bytes, which need not be a text
      | DataType::FixedSizeBinary(_) => {                                       // a uuid is a text by now, see lanes
        let ba: BinaryArray = cast_as(arr, &DataType::Binary, "uniq bin")?;     // as one kind of bytes
        for b in ba.iter().flatten() {                                          // a null is not counted
          self.insert_str(&b.iter().map(|&b| b as char).collect::<String>());   // one letter for each byte: different bytes stay different
        }                                                                       // the letters are a stand-in, never shown to a user
      }                                                                         // str_set holds them, as no column mixes texts and bytes
      _ => {                                                                    // booleans, decimals and the rest
        let sa: StringArray = cast_as(arr, &DataType::Utf8, "uniq str")?;       // compared by their text
        for i in 0..sa.len() {                                                  // every row
          if !sa.is_null(i) { self.insert_str(sa.value(i)); }                   // that has a text
        }                                                                       // `sa` is a copy made for this batch only
      }                                                                         // 1.50 and 1.5 have one scale in a column, so one text
    }                                                                           // the last arm takes every type, so none is refused
    Ok(())                                                                      // all rows are in a set
  }                                                                             // nothing is counted yet, only collected

  fn evaluate(&mut self) -> DfResult<ScalarValue> {                             // the count
    Ok(ScalarValue::Int64(Some((self.int_set.len() + self.bits_set.len()        // two of the three are empty
      + self.str_set.len()) as i64)))                                           // 0 when there was no value
  }                                                                             // a column has one type, so nothing is counted in two sets
  fn size(&self) -> usize {                                                     // an estimate for the engine's memory limit
    std::mem::size_of_val(self)                                                 // the state itself, without what its sets hold
      + (self.int_set.len() + self.bits_set.len()) * 16                         // 16 bytes for a number
      + self.str_set.len() * 32                                                 // 32 for a text, without its letters
  }                                                                             // good enough to stop a query before the memory ends
  fn state(&mut self) -> DfResult<Vec<ScalarValue>> {                           // the sets, for another partition
    let i_el: Vec<_> = self.int_set.iter()                                      // the integers
      .map(|&v| ScalarValue::Int64(Some(v))).collect();                         // as single values
    let b_el: Vec<_> = self.bits_set.iter()                                     // the floats
      .map(|&v| ScalarValue::UInt64(Some(v))).collect();                        // still as bits
    let s_el: Vec<_> = self.str_set.iter()                                      // without order, which the merge does not need
      .map(|s| ScalarValue::Utf8(Some(s.clone()))).collect();                   // copied out of the set
    Ok(vec![                                                                    // one array for each set
      ScalarValue::List(ScalarValue::new_list(&i_el, &DataType::Int64, true)),  // ints
      ScalarValue::List(ScalarValue::new_list(&b_el, &DataType::UInt64, true)), // bits
      ScalarValue::List(ScalarValue::new_list(&s_el, &DataType::Utf8, true)),   // strs
    ])                                                                          // merge_batch takes them in this order
  }                                                                             // it can be large: all distinct values travel
  fn merge_batch(&mut self, states: &[ArrayRef]) -> DfResult<()> {              // the sets of other partitions
    let ints = states[0].as_any().downcast_ref::<ListArray>().unwrap();         // one array of integers for each partition
    let bits = states[1].as_any().downcast_ref::<ListArray>().unwrap();         // one of floats
    let strs = states[2].as_any().downcast_ref::<ListArray>().unwrap();         // and one of texts
    for i in 0..ints.len() {                                                    // partition by partition
      if !ints.is_null(i) {                                                     // its integers
        let v = ints.value(i);                                                  // the items of this array
        let pa = v.as_any().downcast_ref::<Int64Array>().unwrap();              // bigints, as `state` made them
        for j in 0..pa.len() {                                                  // integer by integer
          if !pa.is_null(j) { self.int_set.insert(pa.value(j)); }               // known ones change nothing
        }                                                                       // the set took each of them once
      }                                                                         // a null array would mean an empty set
      if !bits.is_null(i) {                                                     // its floats
        let v = bits.value(i);                                                  // their array
        let pa = v.as_any().downcast_ref::<UInt64Array>().unwrap();             // 64 bits each
        for j in 0..pa.len() {                                                  // pattern by pattern
          if !pa.is_null(j) { self.bits_set.insert(pa.value(j)); }              // equal floats have equal bits here
        }                                                                       // both partitions wrote -0.0 as 0.0
      }                                                                         // NaN was left out before it was sent
      if !strs.is_null(i) {                                                     // its texts
        let v = strs.value(i);                                                  // the array of them
        let sa = v.as_any().downcast_ref::<StringArray>().unwrap();             // plain texts
        for j in 0..sa.len() {                                                  // word by word
          if !sa.is_null(j) { self.insert_str(sa.value(j)); }                   // copied when it is new
        }                                                                       // a text that is here already is not copied
      }                                                                         // all three sets of partition i are in
    }                                                                           // a value that two of them have was counted once
    Ok(())                                                                      // the sets are one
  }                                                                             // the count is taken only after the last merge
}                                                                               // there is no form for many groups at once

#[derive(Debug, PartialEq, Eq, Hash)]                                           // so uniq(x) twice in a query is counted once
struct UniqUdaf {                                                               // the declaration of uniq or uniqExact
  name: String,                                                                 // uniq or uniqexact
  sig: Signature,                                                               // one argument
}                                                                               // the name is all that tells the two apart

impl UniqUdaf {                                                                 // how the declaration is made
  fn new(name: &str) -> Self {                                                  // once for each name
    Self { name: name.to_string(),                                              // the same count under both names
      sig: Signature::any(1, Volatility::Immutable) }                           // of a column of any type
  }                                                                             // it holds no state of a query
}                                                                               // uniq and uniqExact are two of these

impl AggregateUDFImpl for UniqUdaf {                                            // what the planner asks about uniq
  fn name(&self) -> &str { &self.name }                                         // the name to look up
  fn signature(&self) -> &Signature { &self.sig }                               // a single argument
  fn return_type(&self, _: &[DataType]) -> DfResult<DataType> {                 // whatever is counted
    Ok(DataType::Int64)                                                         // the count is a bigint
  }                                                                             // so it is never null, not even over no rows
  fn state_fields(&self, _: datafusion::logical_expr::function::StateFieldsArgs)// the exchanged columns
    -> DfResult<Vec<Arc<Field>>> {                                              // one for each set
    let lf = |n, dt| Arc::new(Field::new(n,                                     // a column of arrays
      DataType::List(Arc::new(Field::new("item", dt, true))), true));           // with items of type dt
    Ok(vec![lf("ints", DataType::Int64), lf("bits", DataType::UInt64),          // integers, bits of floats
      lf("strs", DataType::Utf8)])                                              // and texts, in the order of `state`
  }                                                                             // items may be null by type, though none ever is
  fn accumulator(&self, _: datafusion::logical_expr::function::AccumulatorArgs) // a new group
    -> DfResult<Box<dyn Accumulator>> {                                         // counts on its own
    Ok(Box::new(UniqAcc::default()))                                            // with nothing counted
  }                                                                             // the engine drops it with the group
}                                                                               // the name aside, both declarations are the same

// ── Exact quantile UDAF (`quantile_val(expr, level)`) ────────────────────────

#[derive(Debug, Default)]                                                       // no level and no values
struct QuantileAcc {                                                            // all values of one group: an exact quantile needs them
  exact: bool,                                                                  // one of the values, never between two
  level: Option<f64>,                                                           // 0.5 is the median; it comes with the first row
  vals: Vec<f64>,                                                               // not sorted until the end
}                                                                               // memory grows with the group, 8 bytes a value

impl QuantileAcc {                                                              // what both ways of adding values share
  fn set_level(&mut self, l: Option<f64>) -> DfResult<()> {                     // the first one counts, the others must be the same
    let l = l.unwrap_or(f64::NAN);                                              // a null is no level
    if !(0.0..=1.0).contains(&l) || l != *self.level.get_or_insert(l) {         // NaN lies in no range
      return exec_err!("quantile: the level is one number from 0 to 1");        // a column of levels has no meaning
    }                                                                           // the level is good
    Ok(())                                                                      // and known from here on
  }                                                                             // the check is the same for rows and for partitions
}                                                                               // the level is part of the state, as it is no constant to the engine

impl Accumulator for QuantileAcc {                                              // how the engine feeds the quantiles
  fn update_batch(&mut self, values: &[ArrayRef]) -> DfResult<()> {             // values, and the level beside each
    let nums: Float64Array = cast_as(&values[0],                                // in no order yet
      &DataType::Float64, "quantile val")?;                                     // are doubles by the declaration
    let lvls: Float64Array = cast_as(&values[1],                                // the level, the same in every row
      &DataType::Float64, "quantile lvl")?;                                     // a double too
    for i in 0..nums.len() {                                                    // value after value
      self.set_level((!lvls.is_null(i)).then(|| lvls.value(i)))?;               // every row has to agree
      if !nums.is_null(i) && !nums.value(i).is_nan() {                          // a null or NaN has no place in the order
        self.vals.push(nums.value(i));                                          // kept for the end
      }                                                                         // the level of a skipped row was still checked
    }                                                                           // the first level is kept in self.level
    Ok(())                                                                      // nothing else to do yet
  }                                                                             // sorting waits, for more batches may come
  fn evaluate(&mut self) -> DfResult<ScalarValue> {                             // the quantile of the group
    if self.vals.is_empty() {                                                   // no value, or only nulls
      return Ok(ScalarValue::Float64(None));                                    // has no quantile
    }                                                                           // from here on there is at least one
    self.vals.sort_by(f64::total_cmp);                                          // from the smallest to the largest
    let n = self.vals.len();                                                    // how many
    if self.exact {                                                             // quantileExact
      return Ok(ScalarValue::Float64(Some(self.vals[                            // one of the values
        ((self.level.unwrap_or(0.5) * n as f64) as usize).min(n - 1)])));       // the larger middle one for 0.5
    }                                                                           // below: quantile, which may lie between two values
    let pos = self.level.unwrap_or(0.5) * (n - 1) as f64;                       // where it lies, from 0 for the first to n - 1 for the last
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);                 // the places on both sides
    let (a, b, f) =                                                             // the values there, and how far it is from a to b
      (self.vals[lo], self.vals[hi], pos - lo as f64);                          // 0 when the level hits a value exactly
    Ok(ScalarValue::Float64(Some(if a == b { a }                                // also when both are the same infinity
      else if (b - a).is_finite() { a + f * (b - a) }                           // on the line between them
      else { a * (1.0 - f) + b * f })))                                         // -1e308 and 1e308: their distance is no double
  }                                                                             // `vals` stays sorted, which later rows do not mind
  fn size(&self) -> usize {                                                     // memory in use
    std::mem::size_of_val(self) + self.vals.capacity() * 8                      // 8 bytes for each value there is room for
  }                                                                             // the capacity, not the length: that is what is allocated
  fn state(&mut self) -> DfResult<Vec<ScalarValue>> {                           // the values so far, for another partition
    let el: Vec<_> = self.vals.iter()                                           // not sorted
      .map(|&v| ScalarValue::Float64(Some(v))).collect();                       // each as a single value
    Ok(vec![                                                                    // two columns
      ScalarValue::List(ScalarValue::new_list(&el, &DataType::Float64, true)),  // the array of values
      ScalarValue::Float64(self.level),                                         // the level, null when no row came
    ])                                                                          // their types stand in make_quantile
  }                                                                             // every value travels: an exact quantile has no shorter form
  fn merge_batch(&mut self, states: &[ArrayRef]) -> DfResult<()> {              // the values of other partitions
    let list_arr = states[0].as_any().downcast_ref::<ListArray>().unwrap();     // an array from each
    let lvls = states[1].as_any().downcast_ref::<Float64Array>().unwrap();      // and its level
    for i in 0..list_arr.len() {                                                // one partition after the other
      if !lvls.is_null(i) {                                                     // that partition has seen a row
        self.set_level(Some(lvls.value(i)))?;                                   // its level is the level here
      }                                                                         // a partition without rows has none
      if !list_arr.is_null(i) {                                                 // there are values
        let inner = list_arr.value(i);                                          // those of this partition
        let fa = inner.as_any().downcast_ref::<Float64Array>().unwrap();        // its doubles
        for j in 0..fa.len() {                                                  // a null one is not a value and is skipped
          if !fa.is_null(j) { self.vals.push(fa.value(j)); }                    // behind the ones that are here
        }                                                                       // behind them the order is broken again, until evaluate
      }                                                                         // its level was compared before its values came in
    }                                                                           // all of them had one level, or the query has failed
    Ok(())                                                                      // all values are here
  }                                                                             // the order of the partitions does not matter
}                                                                               // min and max are the levels 0 and 1

fn make_quantile(name: &str, exact: bool) -> AggregateUDF {                     // the declaration of a quantile
  create_udaf(                                                                  // by the engine's short form
    name,                                                                       // the name that the dialect writes
    vec![DataType::Float64, DataType::Float64],                                 // the value and the level: the planner casts them
    Arc::new(DataType::Float64),                                                // the answer is a double
    Volatility::Immutable,                                                      // it depends on the values only
    Arc::new(move |_|                                                           // for each group
      Ok(Box::new(QuantileAcc { exact, ..Default::default() }))),               // without values
    Arc::new(vec![                                                              // what the partitions exchange, as `state` writes it
      DataType::List(Arc::new(Field::new("item", DataType::Float64, true))),    // the values as an array
      DataType::Float64,                                                        // and the level
    ]),                                                                         // the same order as in merge_batch
  )                                                                             // create_udaf writes the declaration that uniq spells out above
}                                                                               // both quantiles differ only in `exact`
