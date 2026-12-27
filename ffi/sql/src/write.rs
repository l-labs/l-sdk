//! What changes the workspace: INSERT, CREATE and DROP. Everything is checked and built first and stored last,
//! so a statement that fails has changed nothing.

use crate::catalog::{                                                           // how a name becomes a table
  resolve_table, run, workspace_val, ResolvedTable, StorageKind};               // and how L is asked about it
use crate::bridge::{arrow_to_sql_type_name, coerce, finite};                    // the names of types and the passes around L's types
use crate::dialect::DialectMode;                                                // whose casts apply
use crate::{rewrite, views};                                                    // the rules of the dialects and small helpers
use arrow::array::{new_null_array, Array, ArrayRef};                            // the columns of a batch
use arrow::datatypes::{                                                         // column types
  DataType, Field, IntervalUnit, Schema, SchemaRef, TimeUnit};                  // with their names and units
use arrow::record_batch::RecordBatch;                                           // rows between the planner and L
use datafusion::common::{plan_err, Result as DfResult};                         // the planner's errors
use datafusion::logical_expr::LogicalPlan;                                      // what the passes work on
use datafusion::prelude::SessionContext;                                        // makes expressions that run
use l::sys::*;                                                                  // L's type numbers
use l::{Attr, Bool, Conn, Ctx, Sym, Val, ValRef};                               // values of L
use std::collections::HashMap;                                                  // bound names
use std::sync::Arc;                                                             // shared schemas

/// Rows on their way into L: a schema and its batches.
pub type Rows = (SchemaRef, Vec<RecordBatch>);                                  // always handled together
/// The tables a call brought with it, by exact name.
pub type Bound<'ctx> = HashMap<String, ValRef<'ctx>>;                           // from .sql.queryTables

/// What a name stands for in the workspace: a view, a table, or some other variable.
fn kind_of<'ctx>(                                                               // asked before a name is made or dropped
  ctx: &'ctx Ctx, conn: &mut Conn<'ctx>, name: &str                             // the name to look up in L
) -> Result<Option<&'static str>, String> {                                     // none when it is free
  if views().contains_key(name) {                                               // views are kept by the plugin
    return Ok(Some("view"));                                                    // and come first, as in a query
  }                                                                             // not a view
  let Some(v) = workspace_val(ctx, conn, name)? else { return Ok(None) };       // nothing has the name
  let t = run(conn, "{.Q.qt x}", &[v.as_ref()])                                 // L's own test for a table
    .and_then(|r| r.unbox::<Bool>()).map_err(|e| e.to_string())?;               // its answer
  Ok(Some(if bool::from(t) { "table" } else { "variable" }))                    // functions and lists are variables
}                                                                               // the plugin and L are asked in the order a query asks them

/// May CREATE `want` use this name? True when it is there already and may be replaced or left alone.
pub fn creatable<'ctx>(                                                         // asked before anything is built
  ctx: &'ctx Ctx, conn: &mut Conn<'ctx>, bound: &Bound<'ctx>,                   // L, and the tables of the call
  name: &str, want: &str                                                        // want: table or view
) -> Result<bool, String> {                                                     // an error when the name is not to be had
  if name.is_empty() || name.contains('.') {                                    // a dot means a namespace in L
    return Err(format!("invalid {want} name '{name}'"));                        // the name of a new table or view has none, and is not empty
  }                                                                             // a plain name
  if bound.contains_key(name) {                                                 // it would hide the new one
    return Err(format!("'{name}' is a table of this call only"));               // so the new one could not be seen
  }                                                                             // a workspace name
  match kind_of(ctx, conn, name)? {                                             // what is there now
    Some(k) if k != want =>                                                     // something else has the name
      Err(format!("'{name}' already exists and is a {k}, not a {want}")),       // never overwritten
    k => Ok(k.is_some()),                                                       // free, or one of the same kind
  }                                                                             // a table and a view cannot share a name
}                                                                               // with IF NOT EXISTS the caller stops at true

/// DROP TABLE or DROP VIEW: every name is checked before the first one goes.
pub fn drop_names<'ctx>(                                                        // all of them or none
  ctx: &'ctx Ctx, conn: &mut Conn<'ctx>,                                        // where the names are looked up
  names: &[String], if_exists: bool,                                            // the names, and whether IF EXISTS was written
  bound: &Bound<'ctx>, want: &str                                               // the tables of the call; want: table or view
) -> Result<Val<'ctx>, String> {                                                // the names dropped
  let mut gone: Vec<Sym<'_>> = Vec::new();                                      // what will go
  for name in names {                                                           // look at all of them first
    if bound.contains_key(name) {                                               // a table of the call
      return Err(format!("'{name}' is a table of this call only"));             // the workspace's own must not go instead
    }                                                                           // no table of the call has the name
    if name.contains('.') {                                                     // it would be deleted from another namespace
      return Err(format!("'{name}' is in a namespace of its own: \
        DROP takes only names of the current one"));                            // so L has to do it
    }                                                                           // a plain name
    match kind_of(ctx, conn, name)? {                                           // what is there
      Some(k) if k == want => gone.push(Sym::new(name.as_bytes())),             // this one goes
      Some(k) => return Err(format!("'{name}' is a {k}, not a {want}")),        // IF EXISTS does not excuse this
      None if if_exists => {}                                                   // nothing to do
      None => return Err(format!("{want} '{name}' not found")),                 // nothing has gone yet
    }                                                                           // the name can be dropped, or is to be skipped
  }                                                                             // the first bad name ends the statement with all still there
  let col = ctx.array(&gone, Attr::None).map_err(|e| e.to_string())?;           // as symbols
  let answer = ctx.table(&[(b"dropped", col.as_ref())], 0)                      // a table with one column
    .map_err(|e| e.to_string())?;                                               // made before anything goes
  if want == "view" {                                                           // views live in the plugin
    crate::views_store().write()                                                // no other thread reads them meanwhile
      .map_err(|_| "views lock poisoned".to_string())?                          // a thread failed while it held the lock
      .retain(|n, _| !names.contains(n));                                       // all at once
  } else if !gone.is_empty() {                                                  // tables live in the workspace
    run(conn, "{![system\"d\";();0b;distinct x]}", &[col.as_ref()])             // one delete for all, in the current namespace
      .map_err(|e| format!("drop table: {e}"))?;                                // where names are looked up and stored
  }                                                                             // the names are gone
  Ok(answer)                                                                    // what was dropped, for the answer to the statement
}                                                                               // names that IF EXISTS passed over are not in it

/// The table an INSERT writes to: one of the call's tables, or one of the workspace.
pub fn target<'ctx>(                                                            // found before the query runs
  ctx: &'ctx Ctx, conn: &mut Conn<'ctx>,                                        // where the workspace is
  bound: &Bound<'ctx>, name: &str                                               // the tables of the call, and the name in the INSERT
) -> Result<ResolvedTable<'ctx>, String> {                                      // with its columns
  if !bound.contains_key(name) && views().contains_key(name) {                  // a view has no rows of its own
    return Err(format!("INSERT into view '{name}' is not supported"));          // so there is nowhere to write
  }                                                                             // not a view, or hidden by a table of the call
  let t = resolve_table(ctx, conn, name, bound)?;                               // where the name is bound
  match t.kind {                                                                // only tables in memory grow
    StorageKind::InMemory | StorageKind::Keyed => Ok(t),                        // these do
    k => Err(format!("INSERT into {} table '{name}' is not supported",          // these are files
      k.as_str())),                                                             // such as a splayed one
  }                                                                             // no other kind is changed in place
}                                                                               // the caller must let go of it before `put`

/// Type families that assignment does not cross. Text (6) reads into any scalar, and any scalar prints into text.
fn family(dt: &DataType) -> u8 {                                                // 0 is a null without a type
  match dt {                                                                    // by what the value means
    DataType::Null => 0,                                                        // fits everywhere
    DataType::Boolean => 2,                                                     // no number
    DataType::Date32 | DataType::Date64 | DataType::Timestamp(..) => 3,         // points in time
    DataType::Time32(_) | DataType::Time64(_)                                   // times of day
      | DataType::Duration(_) | DataType::Interval(_) => 4,                     // and spans
    DataType::List(_) | DataType::LargeList(_)                                  // arrays
      | DataType::FixedSizeList(..) => 5,                                       // also those of one length
    DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View                   // text
      | DataType::Dictionary(..) => 6,                                          // and symbols
    DataType::Binary | DataType::LargeBinary | DataType::BinaryView             // bytes
      | DataType::FixedSizeBinary(_) => 7,                                      // and uuids
    t if t.is_numeric() => 1,                                                   // numbers
    _ => 8,                                                                     // structs and the like
  }                                                                             // a new Arrow type counts as one that fits nowhere
}                                                                               // equal numbers may be assigned to one another

/// The columns `from` cast for assignment. The casts are those a SELECT would run, with the rules of the dialect: they are planned by the
/// same passes, here over a table of one column, so that an error can name the column of the target.
fn assign(                                                                      // for one column of the target
  session: &SessionContext, mode: DialectMode,                                  // what makes the casts run, and whose rules they follow
  from: &[ArrayRef], numeric: bool, to: &DataType                               // numeric: floats that stand for numerics
) -> Result<Vec<ArrayRef>, String> {                                            // as many arrays, or an error
  use DataType::*;                                                              // the names below are types
  let given = from.first().map_or(&Null, |a| a.data_type());                    // what the query made
  let (f, t) = (family(given), family(to));                                     // may it be assigned at all
  if f == 0 {                                                                   // NULL without a type, or no rows
    return Ok(from.iter().map(|a| new_null_array(to, a.len())).collect());      // is NULL of the column's type
  }                                                                             // a typed column
  if !(f == t                                                                   // the same family
    || (t == 6 && f != 5 && f != 8)                                             // printed into text, but no array or struct
    || (f == 6 && t != 5)                                                       // read from text, but no array
    || matches!((given, to), (Timestamp(..), Time32(_) | Time64(_)))) {         // a timestamp has a time of day
    return Err(format!("cannot store {} in a column of type {}",                // such as a number in a date
      arrow_to_sql_type_name(given), arrow_to_sql_type_name(to)));              // both by their SQL names
  }                                                                             // it may
  let steps = match (given, to) {                                               // the types on the way
    _ if given == to => return Ok(from.to_vec()),                               // most columns are as they should be
    (Dictionary(..), _) if t != 6 => vec![Utf8, to.clone()],                    // a symbol becomes plain text, and that is read
    (_, Dictionary(..)) if f != 6 => vec![Utf8, to.clone()],                    // for a column of symbols the value is printed first
    (Time32(_) | Time64(_), Duration(_)) =>                                     // a time of day is a span from midnight
      vec![Time64(TimeUnit::Nanosecond), Int64, to.clone()],                    // counted in nanoseconds
    _ => vec![to.clone()],                                                      // one step
  };                                                                            // each is a CAST
  let run = || -> DfResult<Vec<ArrayRef>> {                                     // plan them, then run them
    let (plan, schema) = rewrite::casts_of(given, numeric, steps, mode)?;       // with the meaning of the dialect
    let LogicalPlan::Projection(p) = finite(coerce(plan)?)?                     // L's types and the check for infinities
      else { return plan_err!("a projection was expected") };                   // casts_of makes nothing else
    let e = session.create_physical_expr(                                       // a plain expression: no plan runs for a few values
      p.expr[0].clone().unalias(), p.input.schema())?;                          // the casts, over the column v
    from.iter().map(|a| e.evaluate(&RecordBatch::try_new(                       // batch by batch
      Arc::clone(&schema), vec![Arc::clone(a)])?)?                              // a table with the one column
      .into_array(a.len())).collect()                                           // one value for each row, also from a constant
  };                                                                            // a missing row count is never guessed: `into_array` is told
  run().map_err(|e| e.to_string())                                              // a value that does not fit is an error, never a null or another value
}                                                                               // the caller adds the column's name

/// The rows of an INSERT in the target's column order and types.
pub fn fit(                                                                     // between the query and `put`
  session: &SessionContext, mode: DialectMode,                                  // for the casts
  t: &ResolvedTable<'_>, named: &[String],                                      // the target; named: the column list, or none
  exact: &[bool], (src, batches): Rows                                          // exact: which values are numeric; then the rows themselves
) -> Result<Rows, String> {                                                     // ready to be written
  let n = src.fields().len();                                                   // values in each row
  for (i, c) in named.iter().enumerate() {                                      // the column list must make sense
    if !t.cols.iter().any(|x| x.name == *c) || named[..i].contains(c) {         // unknown, or there twice
      return Err(format!(                                                       // PostgreSQL refuses both
        "column \"{c}\" of table '{}' is unknown or named twice", t.name));     // with the table in the error
    }                                                                           // a good one
  }                                                                             // next name
  if if named.is_empty() { n > t.cols.len() } else { n != named.len() } {       // a short row without a list ends in nulls
    return Err(format!("INSERT has {n} values for {} columns",                  // too many or too few
      if named.is_empty() { t.cols.len() } else { named.len() }));              // of the table or of the list
  }                                                                             // the counts agree
  let (mut fields, mut cols) = (Vec::new(), vec![Vec::new(); batches.len()]);   // the new schema and columns
  for (i, ci) in t.cols.iter().enumerate() {                                    // every column of the table
    let from = if named.is_empty() { (i < n).then_some(i) }                     // by place: none behind the last value
      else { named.iter().position(|c| *c == ci.name) };                        // or by name: none when it is not listed
    let given = from.map_or(&DataType::Null, |j| src.field(j).data_type());     // their type
    let string = ci.l_kind == L_LIST && (ci.elem_l_type == Some(L_CHAR)         // a column of strings
      || (ci.elem_l_type.is_none() && matches!(family(given), 0 | 6)));         // or an empty one that is given text or nulls
    let to = match t.schema.field(i).data_type() {                              // what L is handed
      _ if string => DataType::Utf8,                                            // strings, never symbols
      _ if ci.l_kind == L_LIST && ci.elem_l_type.is_none() => given.clone(),    // an empty untyped column takes the values' type
      DataType::Duration(_) if matches!(given,                                  // an interval for a timespan
        DataType::Utf8 | DataType::Interval(_)) =>                              // as text or as itself
        DataType::Interval(IntervalUnit::MonthDayNano),                         // '1 day' has days
      dt => dt.clone(),                                                         // the type a query reads
    };                                                                          // each keeps the values as L would show them
    let new = match from {                                                      // the column in its new type
      Some(j) => assign(session, mode,                                          // cast or refused
        &batches.iter().map(|b| Arc::clone(b.column(j))).collect::<Vec<_>>(),   // the column in every batch
        exact.get(j) == Some(&true), &to)                                       // whether it is numeric, and the type wanted
        .map_err(|e| format!("column \"{}\": {e}", ci.name))?,                  // the error names the column
      None => batches.iter()                                                    // not given
        .map(|b| new_null_array(&to, b.num_rows())).collect(),                  // so null in every row
    };                                                                          // one array for each batch
    cols.iter_mut().zip(new).for_each(|(c, a)| c.push(a));                      // beside the columns before
    fields.push(t.schema.field(i).clone()                                       // its name and L type
      .with_data_type(to).with_nullable(true));                                 // as it was cast, and it may hold nulls
  }                                                                             // next column
  let schema = Arc::new(Schema::new(fields));                                   // the target's
  let rows = cols.into_iter()                                                   // the columns of each batch
    .map(|c| RecordBatch::try_new(Arc::clone(&schema), c))                      // one batch for each
    .collect::<Result<_, _>>().map_err(|e| e.to_string())?;                     // all of them, or the first error
  keyed(&t.pk_cols, (schema, rows))                                             // ready, when no key is null
}                                                                               // no old row has been touched yet

/// The rows as they are, or an error when a key column holds a null. L cannot tell a null boolean, byte or string from a value, so it is asked here.
pub fn keyed(keys: &[String], rows: Rows) -> Result<Rows, String> {             // the rows of an INSERT or of CREATE TABLE AS
  for b in &rows.1 {                                                            // every batch
    for (f, a) in rows.0.fields().iter().zip(b.columns()) {                     // every column
      if keys.contains(f.name()) && a.logical_null_count() > 0 {                // a null key
        return Err(format!("null value in key column \"{}\"", f.name()));       // PostgreSQL refuses it too
      }                                                                         // a value in every row
    }                                                                           // next column
  }                                                                             // next batch
  Ok(rows)                                                                      // as they came
}                                                                               // NaN and the empty symbol are left to PUT, which L runs

/// The columns of a CREATE TABLE: one declared TIME is L's time, which has milliseconds.
pub fn times(src: &Schema) -> Arc<Schema> {                                     // every other column stays
  let fields: Vec<Field> = src.fields().iter().map(|f| match f.data_type() {    // look at each column
    DataType::Time64(_) => f.as_ref().clone()                                   // TIME
      .with_data_type(DataType::Time32(TimeUnit::Millisecond)),                 // in milliseconds
    _ => f.as_ref().clone(),                                                    // every other type can be stored as it is
  }).collect();                                                                 // the new columns
  Arc::new(Schema::new(fields))                                                 // of the table
}                                                                               // a TIME that a query gives is not changed, so it stays a timespan

/// How rows become a table.
pub struct Put<'a> {                                                            // the parts of `put` that differ between statements
  pub old: bool,                                                                // an INSERT: the table is there and has the say about its columns
  pub keys: &'a [String],                                                       // its key columns, or those of PRIMARY KEY
  pub sort: &'a [String],                                                       // ORDER BY of a ClickHouse CREATE TABLE
  pub append: bool,                                                             // the old rows stay
}                                                                               // with `old` false and no keys, the rows are the table

/// The one place that builds and stores a table. The last row of a repeated key wins.
/// In the q code: t the table's name, or a table of the call itself, o there is an old one, k keys, s sort columns, d new rows, a append.
// f makes column v of name c an enumeration when the old column t is one, or fails; every other column is right already. Only g looks at the old
// table, and it is over before the upsert: L grows a column in place when nobody else holds it, and makes all columns fit before it changes one.
// Then: no key that is null in L only, as the empty symbol, the null uuid or a NaN; append;
// or an empty keyed table takes the rows, or they are the table; ORDER BY; store.
const PUT: &str = r#"{[t;o;k;s;d;a]
 f:{[c;t;v]
  if[(type t)within 20 76h;:.[$;(key t;v);{[c;e]'"column \"",string[c],
    "\" takes only values of its enumeration"}c]];
  v};
 g:{[f;t;d]
  $[count d;flip cols[t]!f'[cols t;value flip 0#0!t;value flip d];0#0!t]};
 if[o;d:g[f;$[-11h=type t;value t;t];d]];
 if[count k;if[count b:k where{$[(type x)in 0 10h;0b;any null x]}each d k;
   '"null value in key column \"",string[first b],"\""]];
 if[a;:t upsert d];
 if[count k;d:(k xkey 0#d)upsert d];
 if[count s;d:s xasc d];
 $[-11h=type t;t set d;d]}"#;                                                   // a table of the call is answered, not stored

/// Write `new` into `to`. The answer is the name, as L's own `upsert` and `set` give it, or the new table when `to` is a table of the call.
pub fn put<'ctx>(                                                               // see PUT
  ctx: &'ctx Ctx, conn: &mut Conn<'ctx>,                                        // where the table goes
  to: ValRef<'_>, how: &Put<'_>, new: ValRef<'_>                                // a name or a table, the way, and the rows
) -> Result<Val<'ctx>, String> {                                                // the name or the new table
  let syms = |xs: &[String]| ctx.array(                                         // names as symbols
    &xs.iter().map(|x| Sym::new(x.as_bytes())).collect::<Vec<_>>(),             // from the bytes of each
    Attr::None).map_err(|e| e.to_string());                                     // with no promise about their order
  let flag = |b: bool| ctx.atom(Bool::from(b)).map_err(|e| e.to_string());      // a choice
  let (o, k, s, a) = (flag(how.old)?, syms(how.keys)?,                          // its arguments: o and k
    syms(how.sort)?, flag(how.append)?);                                        // s and a
  run(conn, PUT, &[to, o.as_ref(), k.as_ref(), s.as_ref(), new, a.as_ref()])    // t o k s d a
    .map_err(|e| e.to_string())                                                 // L's own message
}                                                                               // `new` is borrowed: the caller frees it after the store
