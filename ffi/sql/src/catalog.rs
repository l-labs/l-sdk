//! Dynamic zero-registration L table catalog, unified `LScanPlan`, and metadata builders.

use crate::bridge::{                                                            // the crossing from L columns to Arrow arrays
  apply_count_null_mask, arrow_to_sql_type_name, l_col_to_arrow,                // columns, and SQL's names of types
  l_type_to_arrow,                                                              // the Arrow type of an L type
  l_type_to_meta_char, meta_char_to_l_type, QueryArena,                         // the type letters of L's meta, and the lent columns
};                                                                              // the bridge alone knows the layouts of both sides
use crate::probes::{self, BridgeHow, STATS};                                    // trace probes, how a column crossed, the counters
use crate::pushdown::{self, ColInfo, CompiledAggPushdown, PushLiteral};         // filters and aggregates as L text
use arrow::array::{new_empty_array, ArrayRef};                                  // the arrays that DataFusion reads
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};                     // the names and types of columns
use arrow::record_batch::{RecordBatch, RecordBatchOptions};                     // rows as DataFusion takes them
use async_trait::async_trait;                                                   // lets a trait have async functions
use datafusion::catalog::Session;                                               // the session that asks for a scan
use datafusion::common::metadata::FieldMetadata;                                // field annotations an alias carries
use datafusion::common::tree_node::{Transformed, TreeNode, TreeNodeRecursion};  // plan walks and their control flow
use datafusion::common::stats::Precision;                                       // how sure a row count is
use datafusion::common::{                                                       // the engine's shared types
  Column, DataFusionError, Result as DfResult, Statistics, TableReference       // columns, errors, row estimates, table names
};                                                                              // the engine splits itself over many crates
use datafusion::datasource::{                                                   // what the engine calls a table
  provider_as_source, source_as_provider, TableProvider, TableType              // the trait, and its form inside a plan
};                                                                              // a scan holds the source form, the catalog the provider
use datafusion::execution::TaskContext;                                         // handed to every operator that runs
use datafusion::logical_expr::{                                                 // the plan before its operators are chosen
  Aggregate, Expr, LogicalPlan, LogicalPlanBuilder, Projection,                 // GROUP BY, expressions and column lists
  TableProviderFilterPushDown,                                                  // whether a scan applies a filter itself
  TableScan,                                                                    // the read of one table
};                                                                              // the rewrite of GROUP BY builds these nodes
use datafusion::physical_expr::{EquivalenceProperties, PhysicalExpr};           // scan ordering facts and expression nodes
use datafusion::physical_plan::statistics::StatisticsArgs;                      // which partition the planner asks about
use datafusion::physical_plan::stream::RecordBatchStreamAdapter;                // finished batches as a stream
use datafusion::physical_plan::{                                                // the operators that run
  DisplayAs, DisplayFormatType, ExecutionPlan, Partitioning, PlanProperties,    // an operator's text, and its facts for the planner
  SendableRecordBatchStream,                                                    // what an operator returns when it runs
};                                                                              // LScanPlan implements the last trait of them
use futures::stream;                                                            // makes a stream of the batches at hand
use l::sys::*;                                                                  // L's type numbers and flags
use l::{Attr, Bool, Char, Conn, Ctx, Sym, Target, Val, ValRef};                 // L values, and the calls into L
use std::any::Any;                                                              // to find out whether a table or an operator is ours
use std::collections::{HashMap, HashSet};                                       // columns by name, and sets of names
use std::fmt;                                                                   // the text of a scan in EXPLAIN
use std::sync::atomic::Ordering::Relaxed;                                       // counters that need no order among threads
use std::sync::{Arc, OnceLock};                                                 // shared values, and one that is set once
use std::time::Instant;                                                         // the clock for the report

#[derive(Copy, Clone, Debug, Eq, PartialEq)]                                    // a small tag, copied and compared freely
pub enum StorageKind {                                                          // where L keeps a table's rows
  InMemory,                                                                     // a plain table in memory
  Keyed,                                                                        // a table in memory with key columns
  Splayed,                                                                      // a directory with one file for each column
  Partitioned,                                                                  // split on disk into parts, such as one for each day
  Parquet,                                                                      // Parquet files that a file plugin shows as a table
}                                                                               // the kind decides which L text a scan needs

impl StorageKind {                                                              // how a kind is shown to the user
  pub fn as_str(self) -> &'static str {                                         // the word in the kind column of `.sql.tables[]`
    match self {                                                                // one word for each kind
      Self::InMemory => "in_memory",                                            // a plain table
      Self::Keyed => "keyed",                                                   // a table with keys
      Self::Splayed => "splayed",                                               // a directory of columns
      Self::Partitioned => "partitioned",                                       // a table in parts
      Self::Parquet => "parquet",                                               // a table over files
    }                                                                           // a view is no kind of storage: its row says "view"
  }                                                                             // lower case and one word, for a comparison in q
}                                                                               // the list of tables calls it for each row

pub struct ResolvedTable<'ctx> {                                                // a table that a statement names, as found in L
  pub name: String,                                                             // the name in the statement
  pub val: Val<'ctx>,                                                           // the L value, held while this lives
  pub kind: StorageKind,                                                        // where its rows are
  pub rows_est: usize,                                                          // how many rows it has
  pub cols: Vec<ColInfo>,                                                       // its columns in order, the keys first
  pub col_map: HashMap<String, ColInfo>,                                        // the same columns by exact name
  pub schema: SchemaRef,                                                        // the columns as SQL sees them
  pub pk_cols: Vec<String>,                                                     // the names of the key columns, empty without keys
}                                                                               // for one statement only: the next one asks L anew

#[derive(Clone, Debug)]                                                         // kept for the report of the query
#[allow(dead_code)]                                                             // the table's own row and column counts are kept but not read
pub struct ScanTelemetry {                                                      // what one scan did, for `.sql.last[]` and the probes
  pub table: String,                                                            // the table that was read
  pub pushed_expr: String,                                                      // the L text that ran, or how the columns were lent
  pub projected_cols: usize,                                                    // columns that the query reads
  pub total_cols: usize,                                                        // columns that the table has
  pub filter_count: usize,                                                      // filters that L applied
  pub rows_in: usize,                                                           // rows in the table
  pub rows_out: usize,                                                          // rows handed to DataFusion
  pub pushdown_ns: u64,                                                         // nanoseconds in L's own select
  pub bridge_ns: u64,                                                           // nanoseconds from L columns to Arrow arrays
  pub bridge_cols: Vec<(String, BridgeHow)>,                                    // each column and how it crossed
}                                                                               // the times are of this scan alone, not of the query

/// Apply a function, written in q, to `args`.
pub fn run<'ctx>(                                                               // every call of L code from the catalog
  conn: &mut Conn<'ctx>,                                                        // the connection to the interpreter
  code: &str,                                                                   // the text of the function
  args: &[ValRef<'_>]                                                           // what it is applied to
) -> l::Result<Val<'ctx>> {                                                     // its answer or L's own error
  let f = conn.eval(code)?;                                                     // L parses the q text into a function value
  conn.call(Target::Handle(f.as_ref()), args)                                   // on the interpreter thread
}                                                                               // an error of the q code comes back as text

/// The global of this exact name, if there is one. The name travels as a symbol, so any name is safe.
pub fn workspace_val<'ctx>(                                                     // a table or anything else
  ctx: &'ctx Ctx,                                                               // makes the symbol for the name
  conn: &mut Conn<'ctx>,                                                        // looks it up in L
  name: &str                                                                    // the exact name, upper and lower case differ
) -> Result<Option<Val<'ctx>>, String> {                                        // none when L has no such global
  if name.starts_with(':') {                                                    // L would open a file of that name
    return Err(format!("invalid table name '{name}'"));                         // so it is refused before L sees it
  }                                                                             // the name is safe to look up
  let nm = ctx.atom(Sym::new(name.as_bytes())).map_err(|e| e.to_string())?;     // the name
  let v = run(conn, concat!("{@[value;x;{[n;e]",                                // its value
    "$[e in(n;last\".\"vs n);(::);'e]}string x]}"), &[nm.as_ref()])             // :: when L says the name back: there is none; any other error is the value's own, as of a view
    .map_err(|e| format!("lookup '{name}': {e}"))?;                             // Ctrl-C or a limit can still end the call
  let m = v.info().map_err(|e| e.to_string())?;                                 // what came back
  Ok((!(m.kind == L_ATOM && m.r#type == L_ANY)).then_some(v))                   // :: is not a value
}                                                                               // whether it is a table is asked by the next function

/// Resolve a table by name from `bound_tables` or L's global workspace without
/// calling `l_parts` on splayed, partitioned, or Parquet tables.
pub fn resolve_table<'ctx>(                                                     // a name from the statement, with everything known of it
  ctx: &'ctx Ctx,                                                               // the context that owns the values
  conn: &mut Conn<'ctx>,                                                        // where L is asked
  name: &str,                                                                   // the name as SQL resolved it
  bound_tables: &HashMap<String, ValRef<'ctx>>,                                 // the tables handed to this call
) -> Result<ResolvedTable<'ctx>, String> {                                      // the table, or why there is none
  let val = match bound_tables.get(name) {                                      // the call's own tables come first
    Some(&vref) => ctx.keep(vref)                                               // one of them, held while the query runs
      .map_err(|e| format!("catalog keep '{name}': {e}"))?,                     // or L's reason why it cannot be held
    None => workspace_val(ctx, conn, name)?                                     // else a global
      .ok_or_else(|| format!("table '{name}' not found"))?,                     // neither has it
  };                                                                            // the value of the name
  resolve_table_val(ctx, conn, name, val)                                       // its kind, columns and types
}                                                                               // so a table that a call hands over hides a global of the same name

/// Introspect a live L table handle (in-memory, keyed, splayed, HDB, or Parquet).
pub fn resolve_table_val<'ctx>(                                                 // also for a table that has no name of its own
  ctx: &'ctx Ctx,                                                               // the owner of the values read here
  conn: &mut Conn<'ctx>,                                                        // the interpreter that knows the table
  name: &str,                                                                   // the name for messages and for the plan
  val: Val<'ctx>,                                                               // the table itself, which moves into the answer
) -> Result<ResolvedTable<'ctx>, String> {                                      // all of it, or the first thing that failed
  let cls = run(                                                                // which of the five kinds it is; -1: no table
    conn,                                                                       // L decides
    "{[t] $[1b~q:@[.Q.qp;t;0]; 2j; \
      99h=type t; $[98h=type key t; 3j; -1j]; \
      98h=type t; $[0<count @[{.Q.fh x};t;()]; 4j; 0b~q; 1j; 0j]; -1j]}",       // .Q.qp: 1b in parts, 0b splayed; .Q.fh: a file plugin's table
    &[val.as_ref()]                                                             // the value, not its name
  )                                                                             // .Q.fh is trapped, for without a file plugin it may not exist
    .map_err(|e| format!("catalog classify '{name}': {e}"))?                    // L's own error, with the table's name
    .unbox::<i64>()                                                             // the number of the kind
    .map_err(|e| format!("catalog classify '{name}': {e}"))?;                   // it is always a long

  let kind = match cls {                                                        // the number as a kind
    0 => StorageKind::InMemory,                                                 // neither on disk nor keyed
    1 => StorageKind::Splayed,                                                  // a directory
    2 => StorageKind::Partitioned,                                              // parts on disk
    3 => StorageKind::Keyed,                                                    // a dictionary from a table to a table
    4 => StorageKind::Parquet,                                                  // a file plugin answered
    _ => return Err(format!("'{name}' is not a table")),                        // a list, a number, a dictionary of other things
  };                                                                            // no other number comes from the text above

  let (cols, rows_est) = match kind {                                           // the columns, and how many rows
    StorageKind::InMemory =>                                                    // its columns can be looked at one by one
      introspect_in_memory(ctx, val.as_ref(), name, false)?,                    // none of them is a key
    StorageKind::Keyed => {                                                     // two tables side by side
      let (ktbl, vtbl) = ctx                                                    // the key columns and the others
        .parts(val.as_ref())                                                    // the key columns as a table, the others as a table
        .map_err(|e| format!("catalog keyed parts '{name}': {e}"))?;            // or says why it cannot
      let (mut kcols, rows) =                                                   // the key columns, which come first
        introspect_in_memory(ctx, ktbl.as_ref(), name, true)?;                  // both sides have the same number of rows
      let (vcols, _) =                                                          // the other columns
        introspect_in_memory(ctx, vtbl.as_ref(), name, false)?;                 // their row count is known already
      kcols.extend(vcols);                                                      // one list, as the columns stand in L
      (kcols, rows)                                                             // all columns, and the rows of the key side
    }                                                                           // L keeps the two sides as a dictionary of tables
    StorageKind::Splayed | StorageKind::Partitioned | StorageKind::Parquet => { // the three on disk
      introspect_mapped(ctx, conn, val.as_ref(), name)?                         // described by L's meta instead
    }                                                                           // their columns would be mapped by a look at each
  };                                                                            // rows_est is L's own count in all cases

  let mut fields = Vec::with_capacity(cols.len());                              // one Arrow field for each column
  let mut col_map = HashMap::with_capacity(cols.len());                         // by exact name: two columns may differ only in case
  let mut pk_cols = Vec::new();                                                 // the key columns in their order

  for ci in &cols {                                                             // every column in order
    if ci.is_key {                                                              // part of the key
      pk_cols.push(ci.name.clone());                                            // an INSERT refuses rows with a null in one of these
    }                                                                           // the columns of a view or a plain table are never keys
    let dt = l_type_to_arrow(ci.l_kind, ci.l_type, ci.elem_l_type);             // the type that SQL sees
    let mut md = HashMap::with_capacity(4);                                     // notes that travel with the column through the plan
    md.insert(                                                                  // which L type it was, so an answer can have it again
      "l.type".to_string(), (ci.l_char as char).to_string()                     // the letter as in L's meta
    );                                                                          // the bridge needs it to make a month from a date again
    md.insert(                                                                  // whether it is part of the key
      "l.key".to_string(), if ci.is_key { "1" } else { "0" }.to_string()        // notes are text, so 1 or 0
    );                                                                          // shown with the schema; no rule here reads it back
    md.insert(                                                                  // sorted, unique, parted or grouped
      "l.attr".to_string(), attr_code_str(ci.attr).to_string()                  // one letter, or nothing
    );                                                                          // for the reader of a plan, as the engine knows no such attribute
    md.insert(                                                                  // whether L holds it compressed
      "l.stored".to_string(), if ci.stored { "1" } else { "0" }.to_string()     // 1: Arrow gets a decoded copy
    );                                                                          // the scan asks L again, so this is only information
    fields.push(Field::new(&ci.name, dt, !ci.no_nulls).with_metadata(md));      // nullable unless L knows that it has no null
    col_map.insert(ci.name.clone(), ci.clone());                                // for the lookups of the filters
  }                                                                             // the fields stand in the same order as `cols`

  Ok(ResolvedTable {                                                            // all that a query needs to know of the table
    name: name.to_string(),                                                     // as the statement spells it
    val,                                                                        // the handle that keeps the rows alive
    kind,                                                                       // decides how a scan is written
    rows_est,                                                                   // the planner's row count
    cols,                                                                       // in the order of the table
    col_map,                                                                    // by name
    schema: Arc::new(Schema::new(fields)),                                      // names, types and notes
    pk_cols,                                                                    // empty when it has none
  })                                                                            // no row was read so far, except to see the type of a list
}                                                                               // a second statement does all of this again, for the table may have changed

pub fn list_workspace_tables(                                                   // for `.sql.tables[]`, SHOW TABLES and information_schema
  conn: &mut Conn<'_>                                                           // the interpreter
) -> Result<Vec<String>, String> {                                              // the names of the tables, without a namespace in front
  let v = conn                                                                  // what L answers
    .eval(b"tables[]")                                                          // L lists the tables of the current namespace
    .map_err(|e| format!("catalog tables[]: {e}"))?;                            // say which call failed
  read_sym_names(v.as_ref(), "tables[]")                                        // symbols to Rust strings
}                                                                               // tables of other namespaces are found by their full name only

/// Build the workspace catalog table `([] table; kind; rows; cols; keys)` for `.sql.tables[]`.
pub fn build_tables_list_val<'ctx>(                                             // one row for each table and each view
  ctx: &'ctx Ctx,                                                               // where the answer is made
  conn: &mut Conn<'ctx>,                                                        // where the tables are looked up
  view_names: &[String],                                                        // the SQL views, which L does not know
) -> Result<Val<'ctx>, String> {                                                // the L table
  let ws_names = list_workspace_tables(conn)?;                                  // the tables of L's current namespace
  let total = ws_names.len() + view_names.len();                                // so many rows
  let (mut t_names, mut kinds, mut rows, mut ncols, mut nkeys) = (              // one list for each column of the answer
    Vec::with_capacity(total),                                                  // room for the names
    Vec::with_capacity(total),                                                  // for the kinds
    Vec::with_capacity(total),                                                  // for the row counts
    Vec::with_capacity(total),                                                  // for the column counts
    Vec::with_capacity(total),                                                  // for the counts of key columns
  );                                                                            // they grow in step, one entry for each table
  let empty_bound = HashMap::new();                                             // only globals are listed, not a call's own tables
  for name in ws_names {                                                        // each global table
    if let Ok(rt) = resolve_table(ctx, conn, &name, &empty_bound) {             // one that cannot be read is left out
      t_names.push(rt.name);                                                    // its name
      kinds.push(rt.kind.as_str().to_string());                                 // its kind as a word
      rows.push(rt.rows_est as i64);                                            // L's own count, whatever the field's name says
      ncols.push(rt.cols.len() as i64);                                         // its columns, the keys among them
      nkeys.push(rt.pk_cols.len() as i64);                                      // how many of them are keys
    }                                                                           // the list is for a person, so one bad table must not hide the rest
  }                                                                             // a table dropped since the list was made counts as unreadable
  for vn in view_names {                                                        // then the views
    t_names.push(vn.clone());                                                   // the view's name
    kinds.push("view".to_string());                                             // a kind of its own
    rows.push(i64::MIN);                                                        // L's null: the count is unknown until the view runs
    ncols.push(i64::MIN);                                                       // null too, for the view is not planned here
    nkeys.push(0);                                                              // a view never has keys
  }                                                                             // the lists have `total` entries, less the unreadable tables

  let syms_t: Vec<Sym<'_>> =                                                    // the names as L symbols
    t_names.iter().map(|s| Sym::new(s.as_bytes())).collect();                   // they borrow the text until L copies it
  let syms_k: Vec<Sym<'_>> =                                                    // the kinds as symbols
    kinds.iter().map(|s| Sym::new(s.as_bytes())).collect();                     // few different words, so symbols suit them
  let c_t = ctx.array(&syms_t, Attr::None).map_err(|e| e.to_string())?;         // the column of names
  let c_k = ctx.array(&syms_k, Attr::None).map_err(|e| e.to_string())?;         // the column of kinds
  let c_r = ctx.array(&rows, Attr::None).map_err(|e| e.to_string())?;           // the row counts, longs
  let c_c = ctx.array(&ncols, Attr::None).map_err(|e| e.to_string())?;          // the column counts, longs
  let c_pk = ctx.array(&nkeys, Attr::None).map_err(|e| e.to_string())?;         // the key counts, longs
  ctx.table(                                                                    // the five columns as one table
    &[                                                                          // names of the answer's columns with their values
      (b"table", c_t.as_ref()),                                                 // what to write after FROM
      (b"kind", c_k.as_ref()),                                                  // how it is stored
      (b"rows", c_r.as_ref()),                                                  // null for a view
      (b"cols", c_c.as_ref()),                                                  // null for a view as well
      (b"keys", c_pk.as_ref()),                                                 // zero without keys
    ],                                                                          // the order is that of the README
    0,                                                                          // the answer itself is not keyed
  )                                                                             // L checks that the lengths agree
  .map_err(|e| format!("tables catalog: {e}"))                                  // or says what is wrong
}                                                                               // five columns, and a row for each name

/// Build rich column metadata table for `.sql.meta[tbl]` and SQL `DESCRIBE tbl`.
pub fn build_table_meta_val<'ctx>(                                              // one row for each column
  ctx: &'ctx Ctx,                                                               // where the answer is built
  tbl: &ResolvedTable<'ctx>                                                     // the table to describe
) -> Result<Val<'ctx>, String> {                                                // the description as an L table
  let n = tbl.cols.len();                                                       // as many rows as the table has columns
  let (                                                                         // a list for each column of the description
    mut names, mut lchars, mut sql_ts, mut arr_ts,                              // the name, and the type in L, SQL and Arrow
    mut nullables, mut is_keys, mut attrs,                                      // may be null, is a key, its attribute
    mut storeds, mut bridges                                                    // is compressed, how it crosses
  ) = (                                                                         // all of the same length
    Vec::with_capacity(n),                                                      // borrowed from the catalog entry
    Vec::with_capacity(n),                                                      // L type letters
    Vec::with_capacity(n),                                                      // SQL types
    Vec::with_capacity(n),                                                      // Arrow types
    Vec::with_capacity(n),                                                      // null or not
    Vec::with_capacity(n),                                                      // key or not
    Vec::with_capacity(n),                                                      // attributes
    Vec::with_capacity(n),                                                      // compressed or not
    Vec::with_capacity(n),                                                      // ways of crossing
  );                                                                            // filled in one loop, so they stay in step
  for (ci, fld) in tbl.cols.iter().zip(tbl.schema.fields().iter()) {            // a column with its SQL field
    names.push(ci.name.as_str());                                               // the name as in L
    lchars.push(Char(ci.l_char));                                               // the letter as in meta
    sql_ts.push(arrow_to_sql_type_name(fld.data_type()));                       // such as BIGINT or VARCHAR
    arr_ts.push(format!("{}", fld.data_type()));                                // the exact type inside the engine
    nullables.push(Bool::from(!ci.no_nulls));                                   // false only when L knows that there is no null
    is_keys.push(Bool::from(ci.is_key));                                        // true for a key column
    attrs.push(attr_code_str(ci.attr));                                         // s, u, p, g or nothing
    storeds.push(Bool::from(ci.stored));                                        // true when L holds it compressed
    bridges.push(expected_bridge_mode(ci));                                     // how a query is expected to read it
  }                                                                             // a table without columns gives an empty description
  build_meta_table_from_vecs(                                                   // the same layout as for a view
    ctx, &names, &lchars, &sql_ts, &arr_ts,                                     // the names and types
    &nullables, &is_keys, &attrs, &storeds, &bridges                            // the properties
  )                                                                             // one entry of each list describes one column
}                                                                               // no SQL runs for it

pub fn build_view_meta_val<'ctx>(                                               // `.sql.meta` and DESCRIBE for a view
  ctx: &'ctx Ctx,                                                               // where the table is made
  schema: &SchemaRef                                                            // the columns that the view's query returns
) -> Result<Val<'ctx>, String> {                                                // the same columns as for a table
  let n = schema.fields().len();                                                // columns of the view
  let names: Vec<&str> =                                                        // their names
    schema.fields().iter().map(|f| f.name().as_str()).collect();                // as the view's query gives them
  let lchars = vec![Char(b' '); n];                                             // blank: a view has no L column behind it
  let sql_ts: Vec<&str> = schema.fields().iter()                                // the SQL types
    .map(|f| arrow_to_sql_type_name(f.data_type())).collect();                  // by the same names as for a table
  let arr_ts: Vec<String> = schema.fields().iter()                              // the engine's types
    .map(|f| format!("{}", f.data_type())).collect();                           // written as Arrow writes them
  let nullables: Vec<Bool> = schema.fields().iter()                             // which can be null
    .map(|f| Bool::from(f.is_nullable())).collect();                            // as the planner worked it out
  let is_keys = vec![Bool::from(false); n];                                     // no column of a view is a key
  let attrs = vec![""; n];                                                      // nor does it have an attribute
  let storeds = vec![Bool::from(false); n];                                     // nothing is stored
  let bridges = vec!["view"; n];                                                // its columns are computed, not lent
  build_meta_table_from_vecs(                                                   // the layout that tables have
    ctx, &names, &lchars, &sql_ts, &arr_ts,                                     // what the columns are
    &nullables, &is_keys, &attrs, &storeds, &bridges                            // and what holds for each
  )                                                                             // only name and types tell something here
}                                                                               // DESCRIBE shows blanks where a table has more to say

#[allow(clippy::too_many_arguments)]                                            // one argument for each column of the answer
fn build_meta_table_from_vecs<'ctx>(                                            // the one place that knows this layout
  ctx: &'ctx Ctx,                                                               // where L makes the columns
  names: &[&str],                                                               // column names
  lchars: &[Char],                                                              // L's letters
  sql_ts: &[&str],                                                              // SQL type names
  arr_ts: &[String],                                                            // Arrow type names
  nullables: &[Bool],                                                           // may it hold a null
  is_keys: &[Bool],                                                             // is it part of the key
  attrs: &[&str],                                                               // sorted, unique, parted, grouped
  storeds: &[Bool],                                                             // is it compressed
  bridges: &[&str],                                                             // how it crosses into Arrow
) -> Result<Val<'ctx>, String> {                                                // the finished table
  let syms = |xs: &[&str]| -> Result<Val<'ctx>, String> {                       // words to a column of symbols
    let v: Vec<Sym<'_>> =                                                       // the words as symbols
      xs.iter().map(|s| Sym::new(s.as_bytes())).collect();                      // still the caller's text
    ctx.array(&v, Attr::None).map_err(|e| e.to_string())                        // L copies them
  };                                                                            // an error here is L's, such as no memory
  let arr_s: Vec<&str> = arr_ts.iter().map(String::as_str).collect();           // borrowed, as syms wants them
  let c_col = syms(names)?;                                                     // a symbol for each column
  let c_lt = ctx.array(lchars, Attr::None).map_err(|e| e.to_string())?;         // a text of one letter for each column
  let c_st = syms(sql_ts)?;                                                     // the types to write in SQL
  let c_at = syms(&arr_s)?;                                                     // the types as Arrow prints them
  let c_nu = ctx.array(nullables, Attr::None).map_err(|e| e.to_string())?;      // booleans
  let c_ik = ctx.array(is_keys, Attr::None).map_err(|e| e.to_string())?;        // booleans too
  let c_ar = syms(attrs)?;                                                      // the empty symbol where there is none
  let c_sd = ctx.array(storeds, Attr::None).map_err(|e| e.to_string())?;        // one more of booleans
  let c_br = syms(bridges)?;                                                    // the ways as symbols
  ctx.table(                                                                    // put them together
    &[                                                                          // in the order that the README gives
      (b"col", c_col.as_ref()),                                                 // the column's name
      (b"l_type", c_lt.as_ref()),                                               // its type in L
      (b"sql_type", c_st.as_ref()),                                             // its type in SQL
      (b"arrow_type", c_at.as_ref()),                                           // its type in the engine
      (b"nullable", c_nu.as_ref()),                                             // whether SQL must expect nulls
      (b"is_key", c_ik.as_ref()),                                               // whether it belongs to the key
      (b"attr", c_ar.as_ref()),                                                 // its attribute in L
      (b"stored", c_sd.as_ref()),                                               // whether it is compressed in L
      (b"bridge", c_br.as_ref()),                                               // how a query gets at it
    ],                                                                          // a change here must go into the README too
    0,                                                                          // without a key
  )                                                                             // the lengths agree, for each list has one entry per column
  .map_err(|e| format!("meta table: {e}"))                                      // name the place in the error
}                                                                               // `.sql.meta` and DESCRIBE return it unchanged

fn expected_bridge_mode(ci: &ColInfo) -> &'static str {                         // foretold from the type, no row is read
  if ci.stored {                                                                // compressed in L
    return "stored_decode";                                                     // decoded into new memory
  }                                                                             // checked first: compression matters more than the type
  if ci.l_kind == L_LIST || matches!(ci.l_type, L_SYM | L_ENUM | L_CHAR) {      // lists and text
    return "dict_or_string";                                                    // Arrow gets a dictionary, strings or lists of its own
  }                                                                             // a stored list was handled above
  if matches!(                                                                  // converted lane by lane
    ci.l_type, L_DATE | L_MONTH | L_TIMESTAMP | L_DATETIME                      // L counts days and time from 2000, Arrow from 1970
      | L_MINUTE | L_SECOND | L_TIME                                            // times of day become nanoseconds
  ) {                                                                           // their lanes are 4 or 8 bytes with another start or unit
    return "epoch_shift";                                                       // a copy in Arrow's units
  }                                                                             // what is left has the same lanes in both
  if ci.no_nulls || matches!(ci.l_type, L_BOOL | L_BYTE) {                      // L is sure that there is no null, or the type has none
    "zero_copy"                                                                 // shown as lent without a bitmap of nulls, a boolean too
  } else {                                                                      // a null is possible
    "zero_copy_bitmap"                                                          // shown as lent, with a bitmap that marks the nulls
  }                                                                             // a decision at the scan may still differ, as nulls are looked for
}                                                                               // `.sql.last[]` tells what really happened

fn attr_code_str(a: u8) -> &'static str {                                       // L's attribute as its letter
  match a as u32 {                                                              // the numbers of L's C interface
    L_SORTED => "s",                                                            // in ascending order
    L_UNIQUE => "u",                                                            // no value twice
    L_PARTED => "p",                                                            // equal values stand together
    L_GROUPED => "g",                                                           // L keeps an index of the rows of each value
    _ => "",                                                                    // without an attribute
  }                                                                             // a view shows the same empty text
}                                                                               // `attr_sym_to_code` reads the same letters

fn attr_sym_to_code(s: &str) -> u8 {                                            // the way back, for what meta prints
  match s {                                                                     // by its letter
    "s" => L_SORTED as u8,                                                      // sorted
    "u" => L_UNIQUE as u8,                                                      // unique
    "p" => L_PARTED as u8,                                                      // parted
    "g" => L_GROUPED as u8,                                                     // grouped
    _ => 0,                                                                     // none
  }                                                                             // an unknown letter counts as no attribute
}                                                                               // only tables on disk need it: in memory L gives the number

fn read_sym_names(val: ValRef<'_>, who: &str) -> Result<Vec<String>, String> {  // a list of symbols as Rust strings; who: for messages
  let mlen = val.info()                                                         // what L says of the list
    .map_err(|e| format!("{who}: {e}"))?.len as usize;                          // how many names
  let mut syms = vec![Sym::new(b""); mlen];                                     // room for the symbols
  if mlen > 0 {                                                                 // an empty list may have no type to read by
    val.read(0, &mut syms).map_err(|e| format!("{who}: {e}"))?;                 // all of them at once
  }                                                                             // without names the answer is an empty list
  syms.into_iter()                                                              // each in turn
    .map(|s| Ok(String::from_utf8_lossy(                                        // bytes that are no UTF-8 become a replacement sign
      s.as_bytes().map_err(|e| format!("{who}: {e}"))?                          // the letters, which L still owns
    ).into_owned()))                                                            // a copy that outlives the L value
    .collect()                                                                  // the names, or the first error
}                                                                               // callers add the table's name through `who`

fn sample_list_elem_type(                                                       // what the rows of a list column hold, from a few of them
  ctx: &Ctx,                                                                    // gives the items
  col: ValRef<'_>,                                                              // the list column
  len: usize                                                                    // the loop stops earlier once 16 items have told their type
) -> Option<u32> {                                                              // the type of an item's values, none when they disagree
  let mut found: Option<u32> = None;                                            // the type seen so far
  let mut seen = 0;                                                             // items that have a type
  for i in 0..len {                                                             // empty items say nothing, so look past them
    if seen == 16 { break; }                                                    // enough to know; the scan checks every item
    let Ok(item) = ctx.item(col, i) else { continue };                          // an item that L cannot give is passed over
    let Ok(im) = item.info() else { continue };                                 // one without a description too
    seen += usize::from(im.kind != L_LIST || im.len > 0);                       // an empty list has no type
    if im.kind == L_VECTOR {                                                    // a vector in this row
      match found {                                                             // against the rows before
        None => found = Some(im.r#type),                                        // the first one decides
        Some(prev) if prev == im.r#type => {}                                   // the same again
        Some(_) => return None,                                                 // two types: the column has none in common
      }                                                                         // the types agree so far
    } else if im.kind == L_ATOM && im.r#type == L_CHAR {                        // a single character is a text of length one
      match found {                                                             // text, as a string would be
        None => found = Some(L_CHAR),                                           // the first item with a type
        Some(L_CHAR) => {}                                                      // text before, text now
        Some(_) => return None,                                                 // text among numbers
      }                                                                         // a character fits only to text
    }                                                                           // a symbol or a number alone in a row tells nothing
  }                                                                             // up to 16 items were seen, or the column has ended
  found                                                                         // none also when no item says anything
}                                                                               // the scan refuses a row of another type later

fn introspect_in_memory(                                                        // a table whose columns are at hand
  ctx: &Ctx,                                                                    // where the columns are kept
  tbl: ValRef<'_>,                                                              // the table, or one side of a keyed one
  name: &str,                                                                   // its name, for messages
  is_key: bool,                                                                 // whether these are the key columns
) -> Result<(Vec<ColInfo>, usize), String> {                                    // the columns, and the number of rows
  let (names_val, _) = ctx                                                      // the names come first, then the columns
    .parts(tbl)                                                                 // L's two halves of a table
    .map_err(|e| format!("catalog parts '{name}': {e}"))?;                      // say whose table failed
  let names = read_sym_names(names_val.as_ref(), name)?;                        // as text
  let mut cols = Vec::with_capacity(names.len());                               // one entry for each name
  let mut rows = 0usize;                                                        // stays 0 for a table without columns
  for (idx, cname) in names.into_iter().enumerate() {                           // the columns in order
    let cval = ctx                                                              // the column's value
      .field(tbl, cname.as_bytes())                                             // looked up by its name
      .map_err(|e| format!("catalog field '{name}.{cname}': {e}"))?;            // name the table and the column
    let cm = cval                                                               // what L knows of it
      .info()                                                                   // its kind, type, attribute, flags and length
      .map_err(|e| format!("catalog info '{name}.{cname}': {e}"))?;             // name them here too
    if idx == 0 {                                                               // the first column
      rows = cm.len as usize;                                                   // gives the row count, for all are equally long
    }                                                                           // the other columns are not compared with it
    let elem_l_type = if cm.kind == L_LIST {                                    // a list says nothing of what is in it
      sample_list_elem_type(ctx, cval.as_ref(), cm.len as usize)                // so look at some of its rows
    } else {                                                                    // a vector has one type for all
      None                                                                      // nothing to add
    };                                                                          // a guess that the scan checks again
    let l_char = l_type_to_meta_char(cm.kind, cm.r#type, elem_l_type);          // the letter that meta would print
    cols.push(ColInfo {                                                         // what the pushdown and the scan need to know
      name: cname,                                                              // with the case it has in L
      l_kind: cm.kind,                                                          // a vector or a list
      l_type: cm.r#type,                                                        // the type of its values
      elem_l_type,                                                              // for a list, the type inside its rows
      l_char,                                                                   // for the user
      no_nulls: cm.no_nulls(),                                                  // true only when L is sure of it
      is_key,                                                                   // as the caller said
      attr: cm.attr as u8,                                                      // L's number for it
      stored: cm.flags & L_STORED != 0,                                         // whether it is compressed
    });                                                                         // `col_map` gets a copy under the same name
  }                                                                             // an empty table still has its columns
  Ok((cols, rows))                                                              // the columns and the row count
}                                                                               // no column was read as a whole

fn introspect_mapped<'ctx>(                                                     // a table on disk, described by L's meta
  ctx: &'ctx Ctx,                                                               // makes the items of L's answer
  conn: &mut Conn<'ctx>,                                                        // runs meta in L
  tbl: ValRef<'_>,                                                              // the table that is mapped
  name: &str,                                                                   // its name, for the errors
) -> Result<(Vec<ColInfo>, usize), String> {                                    // the same facts as for a table in memory
  let res = run(                                                                // what L says of its columns
    conn,                                                                       // in one call
    "{[t] m:0!meta t; (m`c; m`t; m`a; count t; keys t)}",                       // names, letters, attributes, rows, keys
    &[tbl]                                                                      // the table itself
  )                                                                             // five items
    .map_err(|e| format!("catalog meta '{name}': {e}"))?;                       // L refused, so the table cannot be described
  let names = read_sym_names(                                                   // first the names
    ctx.item(res.as_ref(), 0)                                                   // item 0 of the answer
      .map_err(|e| format!("catalog names '{name}': {e}"))?.as_ref(),           // a list of symbols
    name,                                                                       // whose names they are
  )?;                                                                           // as many as there are columns, partition column included
  let types_val = ctx.item(res.as_ref(), 1)                                     // then the type letters
    .map_err(|e| format!("catalog types '{name}': {e}"))?;                      // one text, a letter for each column
  let tlen = types_val.info()                                                   // its description
    .map_err(|e| format!("catalog types info '{name}': {e}"))?.len as usize;    // how many letters
  let mut tchars = vec![Char(b' '); tlen];                                      // blank until they are read
  if tlen > 0 {                                                                 // a table without columns has none
    types_val.read(0, &mut tchars)                                              // copy the letters
      .map_err(|e| format!("catalog types read '{name}': {e}"))?;               // or the reason they cannot be read
  }                                                                             // a missing letter is treated below
  let attrs = read_sym_names(                                                   // the attributes as symbols
    ctx.item(res.as_ref(), 2)                                                   // item 2 of the answer
      .map_err(|e| format!("catalog attrs '{name}': {e}"))?.as_ref(),           // empty symbols where there is none
    name,                                                                       // whose attributes they are
  )?;                                                                           // in memory the number comes from L itself, here only the letter
  let rows = ctx                                                                // the row count
    .item(res.as_ref(), 3)                                                      // item 3 of the answer, counted by L
    .map_err(|e| format!("catalog count '{name}': {e}"))?                       // or the table's name with the error
    .unbox::<i64>()                                                             // a long
    .map_err(|e| format!("catalog count '{name}': {e}"))?                       // it is never anything else
    .max(0) as usize;                                                           // never below zero
  let key_set: HashSet<String> = read_sym_names(                                // the names of the key columns
    ctx.item(res.as_ref(), 4)                                                   // the last item
      .map_err(|e| format!("catalog keys '{name}': {e}"))?.as_ref(),            // empty for a table without keys
    name,                                                                       // whose keys they are
  )                                                                             // an error here does not stop the statement
  .unwrap_or_default()                                                          // if they cannot be read, the table counts as one without
  .into_iter()                                                                  // one name after the other
  .collect();                                                                   // a set, to ask by name

  let cols = names                                                              // put the facts of each column together
    .into_iter()                                                                // meta's order is the table's order
    .enumerate()                                                                // its place in the other lists
    .map(|(i, cname)| {                                                         // `i` finds its letter and its attribute
      let ch = tchars.get(i).map_or(b's', |c| c.0);                             // its letter; a missing one counts as a symbol
      let (l_kind, l_type, elem_l_type) = meta_char_to_l_type(ch);              // what the letter stands for
      ColInfo {                                                                 // one entry of the catalog
        is_key: key_set.contains(&cname),                                       // looked up in the set
        attr: attrs.get(i).map_or(0, |s| attr_sym_to_code(s)),                  // back to L's number
        name: cname,                                                            // the name moves in, so it comes after the lookups
        l_kind,                                                                 // vector or list, by the letter
        l_type,                                                                 // the values' type
        elem_l_type,                                                            // upper case letters name the type inside a list
        l_char: ch,                                                             // as meta gives it
        no_nulls: false,                                                        // meta does not say, so nulls are expected
        stored: false,                                                          // meta does not say this either: the scan finds out
      }                                                                         // every field has a value, if only the careful one
    })                                                                          // the lists are as long as meta has rows
    .collect();                                                                 // all columns
  Ok((cols, rows))                                                              // with the row count
}                                                                               // no file of a column was opened for it

// ── Unified TableProvider & ExecutionPlan (`LScanExec` / `LAggScanExec`) ─────

#[derive(Debug)]                                                                // the trait below asks for it
pub struct LTableProvider {                                                     // what DataFusion knows an L table by
  pub table_id: usize,                                                          // its place in the list of the query's tables
  pub name: String,                                                             // for messages, EXPLAIN and the probes
  pub schema: SchemaRef,                                                        // its columns as SQL sees them
  pub col_map: HashMap<String, ColInfo>,                                        // to look up the columns of a filter
  pub target_partitions: usize,                                                 // into how many parts a scan is cut, one for each worker
  pub rows: usize,                                                              // the table's length, or what a pushed aggregate may return
  pub agg: Option<CompiledAggPushdown>,                                         // set when the table stands for a GROUP BY that runs in L
}                                                                               // the rows are not in it: `populate_plan_scans` fetches them

#[async_trait]                                                                  // scan is an async function of the trait
impl TableProvider for LTableProvider {                                         // the questions that DataFusion asks of a table
  fn schema(&self) -> SchemaRef {                                               // which columns are there
    Arc::clone(&self.schema)                                                    // shared, not copied
  }                                                                             // filters may name columns that the query does not return
  fn table_type(&self) -> TableType {                                           // a table, a view or a temporary one
    TableType::Base                                                             // always a plain table
  }                                                                             // a view never becomes a table of this type
  fn supports_filters_pushdown(                                                 // which conditions of a WHERE the scan applies itself
    &self,                                                                      // the table that is asked
    filters: &[&Expr],                                                          // the conditions, one by one
  ) -> DfResult<Vec<TableProviderFilterPushDown>> {                             // an answer for each condition
    if self.agg.is_some() {                                                     // the rows are groups here, not rows of the table
      Ok(vec![TableProviderFilterPushDown::Unsupported; filters.len()])         // so the engine filters them
    } else {                                                                    // a table of L
      Ok(pushdown::classify_filters(&self.col_map, filters))                    // exact when L can test it as SQL does, else left to the engine
    }                                                                           // the engine plans a filter node for whatever is not exact
  }                                                                             // a filter that is not exact is tested by the engine again

  async fn scan(                                                                // the planner turns the table into an operator
    &self,                                                                      // the table to read
    _state: &dyn Session,                                                       // the session, which is not needed
    projection: Option<&[usize]>,                                               // column indices the query reads
    filters: &[Expr],                                                           // the conditions accepted above
    limit: Option<usize>,                                                       // rows that are enough, when the query says so
  ) -> DfResult<Arc<dyn ExecutionPlan>> {                                       // the operator that delivers the rows
    let proj_indices: Vec<usize> = match projection {                           // the columns in the order wanted
      Some(indices) => indices.to_vec(),                                        // own the borrowed indices
      None => (0..self.schema.fields().len()).collect(),                        // no list means every column
    };                                                                          // repeated or reordered columns are possible
    let proj_schema = if proj_indices.is_empty() {                              // the types of what comes out
      Arc::new(Schema::empty())                                                 // such as for count(*): rows without columns
    } else {                                                                    // the query reads some columns
      Arc::new(self.schema.project(&proj_indices)?)                             // the wanted columns with their notes
    };                                                                          // both forms have a row count, even without columns
    let partitions = self.target_partitions.max(1);                             // one part at least
    let props = Arc::new(PlanProperties::new(                                   // shared by every copy of the node
      EquivalenceProperties::new(Arc::clone(&proj_schema)),                     // no order of the rows is promised
      Partitioning::UnknownPartitioning(partitions),                            // parts by position, not by any value
      datafusion::physical_plan::execution_plan::EmissionType::Incremental,     // batches come one after the other
      datafusion::physical_plan::execution_plan::Boundedness::Bounded,          // and there is an end to them
    ));                                                                         // close the shared properties
    let kind = match &self.agg {                                                // a table or a pushed GROUP BY
      Some(compiled) => ScanKind::Agg {                                         // the GROUP BY was compiled when the plan was rewritten
        proj_indices,                                                           // which keys and aggregates are wanted
        compiled: compiled.clone(),                                             // the plan keeps its own copy
      },                                                                        // its WHERE is inside the compiled text
      None => {                                                                 // a plain read
        let compiled = pushdown::compile_filters(&self.col_map, filters);       // the conditions as L text
        if compiled.where_clauses.len() != filters.len() {                      // the optimizer changed an accepted filter, and L cannot test it
          return datafusion::common::plan_err!(                                 // nobody else would apply it
            "filter cannot run in the scan of {}: {filters:?}", self.name       // so an error, never too many rows
          );                                                                    // a wrong count of rows would go unnoticed
        }                                                                       // every filter is applied
        ScanKind::Table {                                                       // what L will be asked for
          proj_indices,                                                         // the columns to fetch
          pushed_where: compiled.where_clauses,                                 // the tests that a row must pass
          pushed_literals: compiled.literals,                                   // the constants in them, passed as arguments
        }                                                                       // `limit` is kept beside it, in the plan
      }                                                                         // GROUP BY never takes this way
    };                                                                          // the text is made now, L runs it later
    let kept = if matches!(                                                     // how many rows may pass
      &kind, ScanKind::Table { pushed_where, .. } if !pushed_where.is_empty()   // is there a filter
    ) { self.rows / 5 } else { self.rows };                                     // one row in five, as the engine guesses for its own filters
    Ok(Arc::new(LScanPlan {                                                     // the finished operator
      table_id: self.table_id,                                                  // finds the table again when the scan is filled
      table_name: self.name.clone(),                                            // for EXPLAIN and for errors
      proj_schema,                                                              // what each batch looks like
      kind,                                                                     // rows or groups
      limit,                                                                    // how many rows are enough
      partitions,                                                               // one stream for each
      rows: limit.map_or(kept, |l| kept.min(l)),                                // a guess for the planner
      props,                                                                    // for the planner's questions
      batches: Arc::new(OnceLock::new()),                                       // empty until L has run
    }))                                                                         // nothing was read: L runs after the plan is complete
  }                                                                             // each call makes an operator whose batches are its own
}                                                                               // the operator below is what really runs

#[derive(Debug)]                                                                // the plan that holds it is printed when debugging
pub enum ScanKind {                                                             // the two things that a scan can run in L
  Table {                                                                       // columns of the table, perhaps filtered
    proj_indices: Vec<usize>,                                                   // columns by their place in the table
    pushed_where: Vec<String>,                                                  // each condition as an L parse tree
    pushed_literals: Vec<PushLiteral>,                                          // the constants that the trees refer to by number
  },                                                                            // constants are kept apart from the text, so none has to be quoted
  Agg {                                                                         // GROUP BY and aggregates, done by L
    proj_indices: Vec<usize>,                                                   // the wanted results: first the keys, then the aggregates
    compiled: CompiledAggPushdown,                                              // the L text, its arguments and the names of its results
  },                                                                            // it stands alone: no filter or scan is needed below it
}                                                                               // the plan's name and its EXPLAIN line depend on it

#[derive(Debug)]                                                                // the trait of operators asks for it
pub struct LScanPlan {                                                          // the operator that reads L; the rows are put in before it runs
  pub table_id: usize,                                                          // which of the query's tables
  pub table_name: String,                                                       // its name in SQL
  pub proj_schema: SchemaRef,                                                   // the columns that come out
  pub kind: ScanKind,                                                           // what L does for it
  pub limit: Option<usize>,                                                     // the most rows that are needed
  pub partitions: usize,                                                        // how many streams it offers
  pub rows: usize,                                                              // about how many it returns
  props: Arc<PlanProperties>,                                                   // partitioning and ordering the planner reads
  batches: Arc<OnceLock<Vec<Vec<RecordBatch>>>>,                                // for each part its batches, set once
}                                                                               // the engine shares it among its threads, so it never changes but once

impl DisplayAs for LScanPlan {                                                  // its line in EXPLAIN
  fn fmt_as(                                                                    // the text of this operator
    &self, _t: DisplayFormatType, f: &mut fmt::Formatter                        // the same line for every form of EXPLAIN
  ) -> fmt::Result {                                                            // fails only when the writer does
    match &self.kind {                                                          // by what it runs
      ScanKind::Table { pushed_where, .. } => {                                 // a read of columns
        let cols: Vec<&str> = self.proj_schema.fields().iter()                  // the columns that leave the scan
          .map(|c| c.name().as_str()).collect();                                // by name
        write!(                                                                 // the table and its columns
          f, "LScanExec: table={}, cols=[{}]", self.table_name, cols.join(",")  // no space between the names
        )?;                                                                     // a write error ends the whole EXPLAIN
        if !pushed_where.is_empty() {                                           // only when L filters
          write!(f, ", pushed_where=[{}]", pushed_where.join(", "))?;           // the conditions as L gets them
        }                                                                       // a plain read of all rows shows no pushed_where
      }                                                                         // constants appear as numbers of arguments, not as values
      ScanKind::Agg { compiled, .. } => {                                       // a GROUP BY in L
        write!(                                                                 // the table and the size of the result
          f,                                                                    // where the text goes
          "LAggScanExec: table={}, groups={}, aggs={}",                         // its own name, so the pushdown can be seen
          self.table_name,                                                      // the table that L reads
          compiled.group_aliases.len(),                                         // the number of keys
          compiled.agg_specs.len()                                              // the number of aggregates
        )?;                                                                     // the results have generated names, so their number has to do
        if !compiled.where_clauses.is_empty() {                                 // was there a WHERE
          write!(f, ", pushed_where=[{}]", compiled.where_clauses.join(", "))?; // L applies it before it groups
        }                                                                       // a HAVING is a filter of the engine above this line
      }                                                                         // a limit follows for both kinds
    }                                                                           // row counts are not shown, for nothing has run
    if let Some(lim) = self.limit {                                             // a limit that reached the scan
      write!(f, ", limit={lim}")?;                                              // the number of rows
    }                                                                           // a limit above a join or a sort does not get here
    Ok(())                                                                      // all is written
  }                                                                             // the engine adds the line break and the indentation
}                                                                               // `.sql.explain[]` prints it with the plan

impl ExecutionPlan for LScanPlan {                                              // what DataFusion asks of every operator
  fn name(&self) -> &str {                                                      // the operator's name in a plan
    match self.kind {                                                           // one name for each of the two
      ScanKind::Table { .. } => "LScanExec",                                    // rows of a table
      ScanKind::Agg { .. } => "LAggScanExec",                                   // groups that L has made
    }                                                                           // EXPLAIN writes the same words
  }                                                                             // the errors of `execute` name the scan with it
  fn properties(&self) -> &Arc<PlanProperties> {                                // the facts fixed when the scan was planned
    &self.props                                                                 // shared by reference
  }                                                                             // they follow from the schema and the number of parts
  fn children(&self) -> Vec<&Arc<dyn ExecutionPlan>> {                          // operators that this one reads from
    vec![]                                                                      // none: the rows come from L
  }                                                                             // so the walks over a plan end here
  fn apply_expressions(                                                         // required of every node: visit the expressions it holds
    &self,                                                                      // the scan
    _f: &mut dyn FnMut(&Arc<dyn PhysicalExpr>) -> DfResult<TreeNodeRecursion>,  // the visitor, never called here
  ) -> DfResult<TreeNodeRecursion> {                                            // whether the walk goes on
    Ok(TreeNodeRecursion::Continue)                                             // pushed filters are L text, so there is nothing to visit
  }                                                                             // rules that rewrite expressions find nothing to change here
  fn with_new_children(                                                         // the planner may give an operator new inputs
    self: Arc<Self>,                                                            // this scan
    children: Vec<Arc<dyn ExecutionPlan>>,                                      // the inputs, which must be none
  ) -> DfResult<Arc<dyn ExecutionPlan>> {                                       // the operator to use from now on
    if !children.is_empty() {                                                   // a scan reads no other operator
      return Err(DataFusionError::Internal(                                     // a fault of the planner, not of the query
        format!("{} takes no children", self.name())                            // which operator it was
      ));                                                                       // the user should report it
    }                                                                           // an empty list is what a leaf gets
    Ok(self)                                                                    // nothing changed
  }                                                                             // the batches stay with the shared node
  /// About how many rows and bytes come out. The planner chooses the sides of a join by it, and without it would
  /// build the hash table on whichever table is written first. Marked inexact, so no answer is ever taken from it.
  fn statistics_from_inputs(                                                    // a scan has no inputs
    &self, _: &[Arc<Statistics>], args: &StatisticsArgs                         // so only the question counts
  ) -> DfResult<Arc<Statistics>> {                                              // the estimate
    let rows = args.partition()                                                 // one part, or all
      .map_or(self.rows, |_| self.rows.div_ceil(self.partitions));              // the parts are taken to be of equal size
    let mut st = Statistics::new_unknown(&self.proj_schema)                     // nothing about the columns
      .with_num_rows(Precision::Inexact(rows));                                 // only about how many rows
    st.calculate_total_byte_size(&self.proj_schema);                            // from the widths, where every column has one
    Ok(Arc::new(st))                                                            // for the planner alone
  }                                                                             // the row count of a filtered table is a guess of one in five
  fn execute(                                                                   // a worker asks for the rows of one part
    &self, partition: usize, _context: Arc<TaskContext>                         // the settings of the run are not needed
  ) -> DfResult<SendableRecordBatchStream> {                                    // the batches one by one
    let all = self.batches.get().ok_or_else(|| {                                // what L has put there
      DataFusionError::Execution(                                               // the plan ran before its scans were filled
        format!("{} '{}' was not populated", self.name(), self.table_name)      // which scan it was
      )                                                                         // `populate_plan_scans` runs before every plan, so this is a fault
    })?;                                                                        // the batches of every part
    let st = stream::iter(                                                      // no waiting: all batches are there
      all.get(partition).cloned().unwrap_or_default().into_iter().map(Ok)       // a batch is shared, its rows are not copied
    );                                                                          // a part without rows ends at once
    Ok(Box::pin(RecordBatchStreamAdapter::new(                                  // the batches with their schema
      Arc::clone(&self.proj_schema), st                                         // the schema is there even without a batch
    )))                                                                         // a second run of the same part gets the same batches
  }                                                                             // no call into L happens on a worker's thread
}                                                                               // the functions below fill it

/// Rewrite eligible single-table `LogicalPlan::Aggregate` nodes into native L pushdowns.
pub fn try_pushdown_aggregates(                                                 // runs after the engine's own rules
  plan: LogicalPlan,                                                            // the plan of the statement
  tables: &[StorageKind],                                                       // by table id
  target_partitions: usize,                                                     // how many parts the result is cut into
) -> Result<LogicalPlan, String> {                                              // the plan, with what L can group replaced
  plan.transform_up(|node| {                                                    // inner queries first
    let LogicalPlan::Aggregate(agg) = node else {                               // only GROUP BY and aggregates without one
      return Ok(Transformed::no(node));                                         // anything else stays
    };                                                                          // `agg` owns the node, so it can be put back
    match try_rewrite_one_agg(&agg, tables, target_partitions) {                // can L compute all of it as SQL does
      Some(rewritten) => Ok(Transformed::yes(rewritten)),                       // L does it, and this node is gone
      None => Ok(Transformed::no(LogicalPlan::Aggregate(agg))),                 // the engine does it, from a scan of the rows
    }                                                                           // both plans give the same rows and names
  })                                                                            // an aggregate over a pushed one is looked at too, and refused
  .map(|t| t.data)                                                              // the plan itself
  .map_err(|e| format!("agg pushdown rewrite: {e}"))                            // an error of the walk
}                                                                               // the scans are filled later, by `populate_plan_scans`

fn try_rewrite_one_agg(                                                         // none: the aggregate stays where it is
  agg: &Aggregate,                                                              // the aggregate
  tables: &[StorageKind],                                                       // by table id
  target_partitions: usize,                                                     // for the scan that replaces it
) -> Option<LogicalPlan> {                                                      // the plan that gives the same rows
  let (scan, proj_map) = extract_scan_and_proj(agg.input.as_ref())?;            // what it reads must be one table
  if scan.fetch.is_some() {                                                     // LIMIT in a subquery: the groups are over those rows only
    return None;                                                                // which the L text would not do
  }                                                                             // a LIMIT above the aggregate does not matter
  let provider = source_as_provider(&scan.source).ok()?;                        // the table behind the scan
  let lp = (provider.as_ref() as &dyn Any).downcast_ref::<LTableProvider>()?;   // only an L table can be pushed
  if lp.agg.is_some() {                                                         // it stands for a GROUP BY already
    return None;                                                                // one aggregate over another stays in the engine
  }                                                                             // its columns are c0, c1, which no global table has
  let kind = *tables.get(lp.table_id)?;                                         // how L stores it
  let subst = |exprs: &[Expr]| -> Option<Vec<Expr>> {                           // names of a subquery's columns to what they stand for
    match &proj_map {                                                           // is there a list of columns between
      Some(pm) => exprs.iter().map(|e| substitute_proj_cols(e, pm)).collect(),  // put the table's columns in their place
      None => Some(exprs.to_vec()),                                             // the names are the table's own
    }                                                                           // none when a name leads to an expression that cannot be moved
  };                                                                            // none when a column is not found in the list
  let compiled = pushdown::compile_agg_pushdown(                                // the L text, unless some part has no exact counterpart
    &lp.col_map,                                                                // types and nulls of the columns
    &scan.filters,                                                              // the WHERE that the scan had accepted
    &subst(&agg.group_expr)?,                                                   // the keys
    &subst(&agg.aggr_expr)?,                                                    // the aggregates
    kind == StorageKind::Keyed,                                                 // read through 0!
    kind == StorageKind::InMemory,                                              // the fast group-by applies
  )?;                                                                           // none: the engine computes it
  let out_count = agg.schema.fields().len();                                    // the columns of the aggregate
  if out_count != compiled.group_aliases.len() + compiled.agg_specs.len() {     // each must be a key or an aggregate
    return None;                                                                // otherwise L's results would not match them
  }                                                                             // ROLLUP adds a column for the grouping set, for one

  let agg_fields: Vec<Field> = (0..out_count)                                   // the results by number: c0, c1 and so on
    .map(|k| {                                                                  // key or aggregate number k
      let fld = agg.schema.field(k);                                            // what the engine expects there
      let mut f = Field::new(                                                   // the same type under a plain name
        format!("c{k}"), fld.data_type().clone(), fld.is_nullable()             // L's result is cast to it if need be
      );                                                                        // nullable as the engine planned it: SUM over no rows is null
      if !fld.metadata().is_empty() {                                           // notes such as the L type
        f = f.with_metadata(fld.metadata().clone());                            // go with it
      }                                                                         // a plain number or text has none
      f                                                                         // the field of this result
    })                                                                          // the bridge turns L's answer into this type
    .collect();                                                                 // all the fields
  let agg_provider: Arc<dyn TableProvider> = Arc::new(LTableProvider {          // a table that holds the groups
    table_id: lp.table_id,                                                      // the L table that it is computed from
    name: lp.name.clone(),                                                      // under that table's name
    schema: Arc::new(Schema::new(agg_fields)),                                  // c0, c1 and so on
    col_map: HashMap::new(),                                                    // no filter is ever compiled against it
    target_partitions,                                                          // cut like any scan
    rows: if compiled.group_aliases.is_empty() { 1 } else { lp.rows },          // one row without keys, else at most a group for each row
    agg: Some(compiled),                                                        // what L runs for it
  });                                                                           // the engine cannot tell it from a stored table
  let scan_name = TableReference::bare(format!("__l_agg_{}", lp.table_id));     // a name that marks it in the plan
  let scan_plan = LogicalPlanBuilder::scan(                                     // the node that reads the groups
    scan_name.clone(), provider_as_source(agg_provider), None                   // every result
  )                                                                             // filters and limits stay above it
    .ok()?                                                                      // a failure leaves the plan as it was
    .build()                                                                    // the finished node
    .ok()?;                                                                     // here too the engine then does the work
  let proj_exprs: Vec<Expr> = (0..out_count)                                    // give the results the names that the rest of the plan uses
    .map(|k| {                                                                  // result number k
      let (qual, fld) = agg.schema.qualified_field(k);                          // its table and name in the old plan
      let c_expr = Expr::Column(Column::new(                                    // the column of the new scan
        Some(scan_name.clone()), format!("c{k}")                                // by its number
      ));                                                                       // a different name from the one the query uses
      if fld.metadata().is_empty() {                                            // a column without notes
        c_expr.alias_qualified(qual.cloned(), fld.name())                       // only renamed
      } else {                                                                  // one with notes
        c_expr.alias_qualified_with_metadata(                                   // keep the field annotations
          qual.cloned(), fld.name(),                                            // renamed in the same way
          Some(FieldMetadata::from(fld.as_ref()))                               // they say which L type it was
        )                                                                       // without them the answer would lose a month or a symbol
      }                                                                         // both forms give the name of the old plan
    })                                                                          // names may repeat in SQL, their qualifiers differ
    .collect();                                                                 // the list for the projection
  Some(LogicalPlan::Projection(                                                 // the scan under the old names takes the aggregate's place
    Projection::try_new(proj_exprs, Arc::new(scan_plan)).ok()?                  // checked against the scan's columns
  ))                                                                            // ORDER BY and HAVING above find their columns by the old names
}                                                                               // on any doubt it returned none, and the engine groups

fn extract_scan_and_proj(                                                       // the one table that an aggregate reads
  plan: &LogicalPlan                                                            // the input of the aggregate
) -> Option<(&TableScan, Option<HashMap<String, Expr>>)> {                      // with what each column in between stands for
  match plan {                                                                  // the shapes that can be seen through
    LogicalPlan::TableScan(scan) => Some((scan, None)),                         // the table directly
    LogicalPlan::SubqueryAlias(sa) => extract_scan_and_proj(sa.input.as_ref()), // FROM t AS x: a new name for the same rows
    LogicalPlan::Projection(proj) => {                                          // a list of columns or expressions over it
      let inner = match proj.input.as_ref() {                                   // there may be one more name below
        LogicalPlan::SubqueryAlias(sa) => sa.input.as_ref(),                    // look under it
        other => other,                                                         // no name there
      };                                                                        // one level is looked through, no more
      let LogicalPlan::TableScan(scan) = inner else { return None };            // a join or anything else is not one table
      if proj.expr.len() != proj.schema.fields().len() {                        // each expression must have its name
        return None;                                                            // without that nothing is certain
      }                                                                         // `zip` below would drop the surplus without a word
      let map = proj                                                            // from the names above to the expressions below
        .expr                                                                   // the list
        .iter()                                                                 // in its order
        .zip(proj.schema.fields())                                              // with the names it gives
        .map(|(mut e, fld)| {                                                   // one expression and its name
          while let Expr::Alias(a) = e {                                        // a new name does not change the value
            e = &a.expr;                                                        // so go down to the value
          }                                                                     // a chain of new names can be of any length
          (fld.name().clone(), e.clone())                                       // looked up when the aggregate is compiled
        })                                                                      // a repeated name keeps the last expression
        .collect();                                                             // the whole map
      Some((scan, Some(map)))                                                   // the table and the map
    }                                                                           // whether an expression can go to L is asked later
    _ => None,                                                                  // joins, unions and the like
  }                                                                             // a UNION of two tables would need two texts
}                                                                               // the filters are read from the scan by the caller

fn substitute_proj_cols(                                                        // SUM(y) over y = a * b becomes SUM(a * b)
  expr: &Expr, pm: &HashMap<String, Expr>                                       // the expression, and what each name stands for
) -> Option<Expr> {                                                             // the same in the table's own columns
  expr.clone()                                                                  // the plan keeps the old one
    .transform_up(|e| match e {                                                 // every column in it
      Expr::Column(ref c) if pm.contains_key(&c.name) =>                        // a name from the list in between
        Ok(Transformed::yes(pm[&c.name].clone())),                              // becomes what it stands for
      _ => Ok(Transformed::no(e)),                                              // every other part stays
    })                                                                          // literals, operators and calls are kept
    .ok()                                                                       // nothing here fails, but the walk may report an error
    .map(|t| t.data)                                                            // the expression alone
}                                                                               // a name that the map lacks is a column of the table

pub fn populate_plan_scans<'ctx>(                                               // before the query runs, L computes what each scan delivers
  plan: &Arc<dyn ExecutionPlan>,                                                // an operator and all below it
  ctx: &'ctx Ctx,                                                               // the context of the call
  conn: &mut Conn<'ctx>,                                                        // only this thread may talk to L
  tables: &[ResolvedTable<'ctx>],                                               // the tables by number
  arena: &mut QueryArena<'ctx>,                                                 // holds every lent column until the query ends
  qid: u64,                                                                     // the query's number, for the probes
  telemetry: &mut Vec<ScanTelemetry>,                                           // a report from each scan
) -> Result<(), String> {                                                       // the first error ends the query
  if let Some(scan) = (plan.as_ref() as &dyn Any).downcast_ref::<LScanPlan>() { // an L scan is a leaf
    telemetry.push(populate_one_scan(                                           // fill it and note what it did
      scan, ctx, conn, &tables[scan.table_id], arena, qid                       // with the table that it reads
    )?);                                                                        // L's error, if there is one
    return Ok(());                                                              // there is nothing below a scan
  }                                                                             // its batches are in place
  for child in plan.children() {                                                // any other operator
    populate_plan_scans(                                                        // look for scans below it
      child, ctx, conn, tables, arena, qid, telemetry                           // all share one report
    )?;                                                                         // stop at the first error
  }                                                                             // a UNION or a join can hold many scans
  Ok(())                                                                        // every scan has its rows
}                                                                               // `execute` finds the batches from here on

pub fn describe_plan_scans(                                                     // for `.sql.explain`: the same walk, but nothing runs
  plan: &Arc<dyn ExecutionPlan>,                                                // the top of the plan or a part of it
  tables: &[ResolvedTable<'_>],                                                 // the statement's tables by number
  out: &mut Vec<(String, String, usize, usize, usize)>,                         // name, L text, columns there, columns read, filters
) {                                                                             // it cannot fail
  if let Some(scan) = (plan.as_ref() as &dyn Any).downcast_ref::<LScanPlan>() { // an L scan is a leaf
    let tbl = &tables[scan.table_id];                                           // the table that it reads
    match &scan.kind {                                                          // as when it runs
      ScanKind::Table { proj_indices, pushed_where, pushed_literals } => {      // the arguments number the column names
        let names: Vec<String> =                                                // the columns read
          proj_indices.iter().map(|&i| tbl.cols[i].name.clone()).collect();     // by their names in L
        let expr = if needs_select(pushed_where, tbl, scan.limit) {             // the text that L runs (a bare row count may need none)
          scan_lambda(&names, pushed_where, pushed_literals, tbl, scan.limit).0 // the arguments are not shown
        } else {                                                                // the columns are lent as they are
          format!("zero_copy_fields({})", names.join(","))                      // written so in `.sql.last[]` too
        };                                                                      // what runs for the plan is written by the same function
        out.push((                                                              // one line of the explanation
          tbl.name.clone(), expr, tbl.cols.len(),                               // the table, the text and all its columns
          proj_indices.len(), pushed_where.len()                                // the columns read and the filters applied
        ));                                                                     // constants are shown as lArg numbers
      }                                                                         // a filter left to the engine is not in this line
      ScanKind::Agg { compiled, .. } => {                                       // GROUP BY in L
        out.push((                                                              // its line in the explanation
          tbl.name.clone(),                                                     // which table
          compiled.lambda_src.clone(),                                          // the text that L would run
          tbl.cols.len(),                                                       // how many columns there are
          compiled.used_cols,                                                   // columns of its keys and aggregates
          compiled.where_clauses.len(),                                         // how many conditions L applies
        ));                                                                     // five fields, as `out` describes them
      }                                                                         // constants in the text are shown as argument numbers
    }                                                                           // the line is the same before and after a run
    return;                                                                     // no operator below
  }                                                                             // one leaf gives exactly one line
  for child in plan.children() {                                                // other operators have their scans further down
    describe_plan_scans(child, tables, out);                                    // in the order of the plan
  }                                                                             // the caller prints the lines in this order
}                                                                               // nothing was sent to L

/// Whether L selects from the table first; otherwise its columns are lent as they are.
fn needs_select(                                                                // asked for a run that reads columns, and for an explanation
  pushed_where: &[String], tbl: &ResolvedTable<'_>, limit: Option<usize>        // filters, table, row limit
) -> bool {                                                                     // false: the columns can be lent
  !pushed_where.is_empty() || tbl.kind == StorageKind::Partitioned              // rows to drop, or parts to join
    || limit.is_some()                                                          // or only the first rows are wanted
}                                                                               // a keyed table without filters is lent too, from its two sides

/// The select that reads `names` of `tbl`, and its arguments.
fn scan_lambda(                                                                 // shared by the run and the explanation
  names: &[String], pushed_where: &[String], lits: &[PushLiteral],              // columns, conditions and their constants
  tbl: &ResolvedTable<'_>, limit: Option<usize>                                 // the table, and how many rows are enough
) -> (String, Vec<PushLiteral>) {                                               // the text and what lArg holds
  pushdown::build_pushdown_lambda(                                              // written by the filter compiler
    names, pushed_where, lits,                                                  // what to read and under which conditions
    tbl.kind == StorageKind::Keyed,                                             // its keys must become plain columns first
    tbl.kind == StorageKind::Partitioned, limit                                 // a limit goes from part to part there
  )                                                                             // by the kind of table
}                                                                               // so an explanation can never show another text than the one that runs

fn populate_one_scan<'ctx>(                                                     // fill one scan with its rows
  scan: &LScanPlan,                                                             // the operator to fill
  ctx: &'ctx Ctx,                                                               // owner of all L values of the query
  conn: &mut Conn<'ctx>,                                                        // runs the L text
  tbl: &ResolvedTable<'ctx>,                                                    // the table with its columns
  arena: &mut QueryArena<'ctx>,                                                 // keeps the results alive
  qid: u64,                                                                     // marks the probes of this query
) -> Result<ScanTelemetry, String> {                                            // what was done and how long it took
  match &scan.kind {                                                            // the one or the other
    ScanKind::Table { proj_indices, pushed_where, pushed_literals } => {        // rows of the table itself
      populate_table_scan(                                                      // filtered by L or lent whole
        scan, proj_indices, pushed_where, pushed_literals,                      // what to read
        ctx, conn, tbl, arena, qid                                              // and with what
      )                                                                         // its report
    }                                                                           // columns without a filter cross without a copy where they can
    ScanKind::Agg { proj_indices, compiled } => {                               // groups instead of rows
      populate_agg_scan(                                                        // L groups them
        scan, proj_indices, compiled, ctx, conn, tbl, arena, qid                // the text is compiled already
      )                                                                         // its report as well
    }                                                                           // the table's rows never cross
  }                                                                             // the match is complete: a new kind must be added here
}                                                                               // both report in the same form

#[allow(clippy::too_many_arguments)]                                            // nine arguments, more than the linter allows
fn populate_table_scan<'ctx>(                                                   // columns of a table as Arrow arrays
  scan: &LScanPlan,                                                             // receives the batches
  proj_indices: &[usize],                                                       // which columns are wanted
  pushed_where: &[String],                                                      // which rows, as L conditions
  pushed_literals: &[PushLiteral],                                              // the constants of those conditions
  ctx: &'ctx Ctx,                                                               // makes and splits L values
  conn: &mut Conn<'ctx>,                                                        // the way into the interpreter
  tbl: &ResolvedTable<'ctx>,                                                    // where the rows are
  arena: &mut QueryArena<'ctx>,                                                 // pins what Arrow borrows
  qid: u64,                                                                     // for the probes
) -> Result<ScanTelemetry, String> {                                            // the figures for the report
  let (total_cols, proj_cols, filter_cnt) =                                     // the figures that the probes show
    (tbl.cols.len(), proj_indices.len(), pushed_where.len());                   // all columns, those read, the conditions
  let proj_names: Vec<String> =                                                 // the names that L is asked for
    proj_indices.iter().map(|&i| tbl.cols[i].name.clone()).collect();           // with the case that L has
  probes::fire_pushdown_start(                                                  // tell a tracer, if one listens
    qid, &tbl.name, total_cols, proj_cols, filter_cnt                           // before L does any work
  );                                                                            // a tracer pairs it with pushdown-done by qid
  let t_pd = Instant::now();                                                    // the clock for this scan

  let pushed_expr: String;                                                      // the L text, or a word for what was done without one
  let mut rows_out = tbl.rows_est;                                              // right when nothing is filtered

  let (batch, bridge_ns, bcols) = if proj_cols == 0 {                           // COUNT(*) reads no column at all
    let cnt = if !pushed_where.is_empty() {                                     // so only the number of rows counts
      let (src, lits) =                                                         // no column: the row count
        scan_lambda(&[], pushed_where, pushed_literals, tbl, None);             // the limit is applied below
      let args = build_args_list(ctx, &lits)?;                                  // the constants
      pushed_expr = src;                                                        // `.sql.last[]` shows this text
      run(conn, &pushed_expr, &[tbl.val.as_ref(), args.as_ref()])               // the function counts, so no column crosses
        .map_err(|e| format!("pushdown count '{}': {e}", tbl.name))?            // an error of L with the table's name
        .unbox::<i64>()                                                         // the count is a long
        .map_err(|e| format!("pushdown count '{}': {e}", tbl.name))?            // the text always counts
        .max(0) as usize                                                        // never below zero rows
    } else {                                                                    // without a condition
      pushed_expr = "count_only".to_string();                                   // no text runs in L
      tbl.rows_est                                                              // the count is known already
    };                                                                          // a splayed table had its rows counted when it was resolved
    rows_out = scan.limit.map_or(cnt, |l| cnt.min(l));                          // LIMIT may ask for fewer
    let b = RecordBatch::try_new_with_options(                                  // rows without columns
      Arc::clone(&scan.proj_schema),                                            // a schema without fields
      vec![],                                                                   // no arrays
      &RecordBatchOptions::new().with_row_count(Some(rows_out)),                // so the number of rows has to be given
    )                                                                           // Arrow takes the length from no array here
    .map_err(|e| format!("empty-proj batch '{}': {e}", tbl.name))?;             // an error names the table
    (b, 0u64, Vec::new())                                                       // nothing crossed, so no time and no columns
  } else {                                                                      // the query reads some columns
    let src_ref = if needs_select(pushed_where, tbl, scan.limit) {              // L drops the rows
      let (lambda, lits) = scan_lambda(                                         // the select and its arguments
        &proj_names, pushed_where, pushed_literals, tbl, scan.limit             // only the wanted columns and rows
      );                                                                        // lits numbers the constants in the order of the text
      pushed_expr = lambda;                                                     // kept, for the report wants it after the run
      let args = build_args_list(ctx, &lits)?;                                  // the constants
      let filtered = run(                                                       // on the table itself
        conn, &pushed_expr, &[tbl.val.as_ref(), args.as_ref()]                  // lTbl and lArg of the text
      )                                                                         // a new table of the rows that pass
        .map_err(|e| format!("pushdown exec '{}': {e}", tbl.name))?;            // L's own error text
      arena.pin(filtered)                                                       // the arrays borrow from it
    } else {                                                                    // nothing to drop
      pushed_expr = format!("zero_copy_fields({})", proj_names.join(","));      // only a note, never run in L
      arena.pin(ctx.keep(tbl.val.as_ref())                                      // the table's own columns
        .map_err(|e| format!("keep '{}': {e}", tbl.name))?)                     // held until no batch refers to them
    };                                                                          // whichever it is, src_ref is a table of the same column names

    let t_br = Instant::now();                                                  // from here on the time counts as crossing
    let (mut arrays, mut bcols) =                                               // the columns, and how each crossed
      (Vec::with_capacity(proj_cols), Vec::with_capacity(proj_cols));           // one of each for every column
    for (out_i, &src_i) in proj_indices.iter().enumerate() {                    // in the order that the plan wants
      let ci = &tbl.cols[src_i];                                                // what the catalog knows of it
      let col_ref = arena.pin(ctx.field(src_ref, ci.name.as_bytes())            // the column from the source
        .map_err(|e| format!("field '{}.{}': {e}", tbl.name, ci.name))?);       // pinned, for its memory may be lent
      let label = format!("{}.{}", tbl.name, ci.name);                          // table and column, for messages and the report
      let (arr, how) = l_col_to_arrow(                                          // lent, copied or coded
        ctx, conn, col_ref, arena.token(), qid, &label, ci.elem_l_type          // the token shows when nobody borrows any more
      )?;                                                                       // or why SQL cannot hold it
      if out_i == 0 {                                                           // any column would do
        rows_out = arr.len();                                                   // all have as many rows as this one
      }                                                                         // an L table has columns of one length
      arrays.push(align_array(                                                  // of the type that the plan expects
        arr, scan.proj_schema.field(out_i).data_type(), &label                  // mostly it is that already
      )?);                                                                      // a symbol column arrives as a dictionary and stays one if planned so
      bcols.push((label, how));                                                 // for `.sql.last[]`
    }                                                                           // `arrays` is in the order of the schema
    let br_ns = t_br.elapsed().as_nanos() as u64;                               // how long the crossing took
    let batch = RecordBatch::try_new(Arc::clone(&scan.proj_schema), arrays)     // all columns as one batch
      .map_err(|e| format!("RecordBatch '{}': {e}", tbl.name))?;                // they differ in length or type
    (batch, br_ns, bcols)                                                       // the rows and the figures
  };                                                                            // all three belong to the same rows

  finalize_scan(                                                                // hand over the rows and report
    scan, tbl, pushed_expr, proj_cols, filter_cnt, rows_out,                    // what was read
    t_pd, bridge_ns, bcols, batch, false, qid                                   // false: not an aggregate
  )                                                                             // the report of this scan
}                                                                               // the arrays may outlive it: the arena holds the lanes

#[allow(clippy::too_many_arguments)]                                            // the same list as for a plain scan
fn populate_agg_scan<'ctx>(                                                     // the groups as Arrow arrays
  scan: &LScanPlan,                                                             // gets the finished batches
  proj_indices: &[usize],                                                       // the keys and aggregates that the query uses
  compiled: &CompiledAggPushdown,                                               // the text and the names of its results
  ctx: &'ctx Ctx,                                                               // splits and pins the answer
  conn: &mut Conn<'ctx>,                                                        // where the text runs
  tbl: &ResolvedTable<'ctx>,                                                    // the table to group
  arena: &mut QueryArena<'ctx>,                                                 // keeps L's answer until the query ends
  qid: u64,                                                                     // the number that the probes show
) -> Result<ScanTelemetry, String> {                                            // the figures of this GROUP BY
  let (total_cols, used_cols, filter_cnt, num_groups) = (                       // what the probes, the report and the results need
    tbl.cols.len(),                                                             // columns of the table
    compiled.used_cols,                                                         // those of the keys and aggregates, not of the filters
    compiled.where_clauses.len(),                                               // conditions of the WHERE
    compiled.group_aliases.len(),                                               // the keys lead the results
  );                                                                            // num_groups divides keys from aggregates below
  probes::fire_pushdown_start(                                                  // the same probe as for a read
    qid, &tbl.name, total_cols, used_cols, filter_cnt                           // with the columns that the aggregate uses
  );                                                                            // sent
  let t_pd = Instant::now();                                                    // L's work starts

  let args = build_args_list(ctx, &compiled.literals)?;                         // the constants of all conditions
  let res_ref = arena.pin(                                                      // the answer stays pinned, for its columns may be lent
    run(conn, &compiled.lambda_src, &[tbl.val.as_ref(), args.as_ref()])         // table and constants are its two arguments
      .map_err(|e| format!("agg exec '{}': {e}", tbl.name))?,                   // L's error; a sum past 64 bits is one of them
  );                                                                            // the time from t_pd to here is L's

  let t_br = Instant::now();                                                    // from L's table to Arrow
  let (res_names_v, _) = ctx.parts(res_ref)                                     // the names of the answer's columns
    .map_err(|e| format!("agg parts '{}': {e}", tbl.name))?;                    // it is always a table
  let res_names_vec = read_sym_names(res_names_v.as_ref(), &tbl.name)?;         // the order is L's, with helper counts among them
  let res_names: HashSet<String> = res_names_vec.iter().cloned().collect();     // to ask whether a helper column is there
  let first_col = res_names_vec.first()                                         // any column tells the number of groups
    .ok_or_else(|| format!("agg result '{}' has 0 cols", tbl.name))?;           // the text always names at least one
  let raw_rows = ctx.field(res_ref, first_col.as_bytes())                       // that column
    .map_err(|e| e.to_string())?.info().map_err(|e| e.to_string())?             // its description
    .len as usize;                                                              // one row for each group

  let mut count_cache: HashMap<String, Vec<i64>> = HashMap::new();              // counts that several aggregates share are read once
  let mut bcols = Vec::with_capacity(proj_indices.len());                       // how each result crossed
  let batch = if proj_indices.is_empty() {                                      // only the number of groups is asked for
    RecordBatch::try_new_with_options(                                          // a batch with a length and no columns
      Arc::clone(&scan.proj_schema),                                            // no fields
      vec![],                                                                   // and no arrays
      &RecordBatchOptions::new().with_row_count(Some(raw_rows)),                // the groups are the rows
    )                                                                           // SELECT count(*) FROM (.. GROUP BY ..) comes here
    .map_err(|e| format!("agg empty-proj '{}': {e}", tbl.name))?                // name the table that was grouped
  } else {                                                                      // the usual case, with results
    let mut arrays = Vec::with_capacity(proj_indices.len());                    // one array for each wanted result
    for (out_i, &col_idx) in proj_indices.iter().enumerate() {                  // the wanted results may be fewer than the computed
      let (l_alias, count_alias) = if col_idx < num_groups {                    // its name in L's answer, and that of its count
        (compiled.group_aliases[col_idx].as_str(), None)                        // a key has no count
      } else {                                                                  // an aggregate
        let spec = &compiled.agg_specs[col_idx - num_groups];                   // the aggregates follow the keys
        let ca = spec                                                           // how many values each group had
          .safe_count_alias                                                     // counted without the nulls
          .as_deref()                                                           // borrowed
          .filter(|n| res_names.contains(*n))                                   // L ran the text that looks for nulls
          .or_else(|| spec.fast_count_alias.as_deref()                          // the text for columns without a null
            .filter(|n| res_names.contains(*n)));                               // none: every group has a value
        (spec.l_alias.as_str(), ca)                                             // the result and its count
      };                                                                        // the count is none when L was sure that there is no null
      let col_ref = arena.pin(ctx.field(res_ref, l_alias.as_bytes())            // the result's column
        .map_err(|e| format!("agg field '{}.{l_alias}': {e}", tbl.name))?);     // pinned like a table's
      let label = format!("{}.{l_alias}", tbl.name);                            // the table and the short name, such as trades.a0
      let (mut arr, how) = l_col_to_arrow(                                      // the same way
        ctx, conn, col_ref, arena.token(), qid, &label, None                    // no result is a list, so no hint
      )?;                                                                       // or the reason it cannot cross
      if let Some(ca) = count_alias {                                           // a group may have had no value at all
        if !arr.is_empty() {                                                    // without groups there is nothing to mark
          if !count_cache.contains_key(ca) {                                    // the first aggregate that uses this count
            let cv = ctx.field(res_ref, ca.as_bytes())                          // the count's column
              .map_err(|e| format!("agg count '{}.{ca}': {e}", tbl.name))?;     // it was seen among the names
            count_cache.insert(ca.to_string(), read_i64_col(cv.as_ref(), ca)?); // as longs, for the next one too
          }                                                                     // several aggregates may share one count
          arr = apply_count_null_mask(arr, &count_cache[ca])?;                  // SQL's SUM, MIN and MAX of no value are null
        }                                                                       // COUNT itself has no count beside it and stays 0
      }                                                                         // keys keep their own nulls
      arrays.push(align_array(                                                  // the type that the engine has planned
        arr, scan.proj_schema.field(out_i).data_type(), &label                  // converted only where L's type differs
      )?);                                                                      // in its place
      bcols.push((label, how));                                                 // `trades.a0` beside its way of crossing
    }                                                                           // helper counts are read but do not leave the scan
    RecordBatch::try_new(Arc::clone(&scan.proj_schema), arrays)                 // one row for each group
      .map_err(|e| format!("agg RecordBatch '{}': {e}", tbl.name))?             // the arrays do not fit together
  };                                                                            // its columns are c0, c1 and so on, in the order asked for

  let batch = match scan.limit {                                                // LIMIT over the groups
    Some(lim) if lim < batch.num_rows() => batch.slice(0, lim),                 // L made them all, so cut here
    _ => batch,                                                                 // no limit, or fewer groups
  };                                                                            // the pushed text has no limit of its own
  let rows_out = batch.num_rows();                                              // after the cut
  let br_ns = t_br.elapsed().as_nanos() as u64;                                 // the time after L's own work
  finalize_scan(                                                                // hand over the groups and report
    scan, tbl, compiled.lambda_src.clone(), used_cols, filter_cnt, rows_out,    // the text that ran and its figures
    t_pd, br_ns, bcols, batch, true, qid                                        // true: counted as a pushed aggregate
  )                                                                             // the report of this GROUP BY
}                                                                               // the rows behind the groups never left L

#[allow(clippy::too_many_arguments)]                                            // the figures of both kinds of scan
fn finalize_scan(                                                               // the end that both kinds share
  scan: &LScanPlan,                                                             // where the batches go
  tbl: &ResolvedTable<'_>,                                                      // for its name and size
  pushed_expr: String,                                                          // what L was asked
  projected_cols: usize,                                                        // how many columns were used
  filter_count: usize,                                                          // how many conditions L applied
  rows_out: usize,                                                              // how many rows go on to the engine
  t_pd: Instant,                                                                // when the scan began
  bridge_ns: u64,                                                               // the part of the time spent on crossing
  bridge_cols: Vec<(String, BridgeHow)>,                                        // each column with its way
  batch: RecordBatch,                                                           // the rows
  is_agg: bool,                                                                 // GROUP BY or plain read
  qid: u64,                                                                     // whose probes these are
) -> Result<ScanTelemetry, String> {                                            // one entry of the query's report
  let pd_ns = (t_pd.elapsed().as_nanos() as u64).saturating_sub(bridge_ns);     // all the rest counts as L's time
  probes::fire_pushdown_done(qid, &tbl.name, pd_ns, tbl.rows_est, rows_out);    // table, time, rows before and after
  STATS.pushdown_ns.fetch_add(pd_ns, Relaxed);                                  // the totals of `.sql.stat[]`
  STATS.bridge_ns.fetch_add(bridge_ns, Relaxed);                                // crossing is counted apart
  STATS.pushed_filters.fetch_add(filter_count as u64, Relaxed);                 // conditions that the engine did not have to test
  if is_agg {                                                                   // for a GROUP BY
    STATS.pushed_aggs.fetch_add(1, Relaxed);                                    // one more that L did alone
  }                                                                             // a plain read has no total of its own
  STATS.rows_in.fetch_add(rows_out as u64, Relaxed);                            // what the engine has to read
  let _ = scan.batches.set(split_batch_zero_copy(batch, scan.partitions));      // ready to run; a scan is filled only once
  Ok(ScanTelemetry {                                                            // the same figures for `.sql.last[]`
    table: tbl.name.clone(),                                                    // which table it was
    pushed_expr,                                                                // the text, or the word for a lent table
    projected_cols,                                                             // columns used
    total_cols: tbl.cols.len(),                                                 // columns in all
    filter_count,                                                               // conditions applied
    rows_in: tbl.rows_est,                                                      // rows that the table has
    rows_out,                                                                   // rows that came out
    pushdown_ns: pd_ns,                                                         // time in L
    bridge_ns,                                                                  // time to cross
    bridge_cols,                                                                // the ways of the columns
  })                                                                            // the caller collects one for each scan
}                                                                               // the plan can run now

fn align_array(                                                                 // Arrow refuses a batch whose types differ from its schema
  arr: ArrayRef, target_dt: &DataType, label: &str                              // the column, the type wanted, the name for an error
) -> Result<ArrayRef, String> {                                                 // the column in that type
  if arr.data_type() == target_dt {                                             // nothing to change
    Ok(arr)                                                                     // as it came, still lent
  } else if arr.is_empty() {                                                    // an empty L list may have any type
    Ok(new_empty_array(target_dt))                                              // so take an empty one of the right type
  } else {                                                                      // the values must be converted
    arrow::compute::cast(arr.as_ref(), target_dt)                               // a new array
      .map_err(|e| format!("align schema '{label}': {e}"))                      // no conversion between the two types
  }                                                                             // a cast that loses a value gives null, not an error
}                                                                               // the label names the column that did not fit

fn read_i64_col(col: ValRef<'_>, label: &str) -> Result<Vec<i64>, String> {     // the counts beside an aggregate, whatever their width
  let m = col.info().map_err(|e| format!("read i64 {label}: {e}"))?;            // type and length
  let len = m.len as usize;                                                     // one count for each group
  if len == 0 {                                                                 // no groups
    return Ok(Vec::new());                                                      // so no counts
  }                                                                             // its type may be unknown, so do not ask
  if m.r#type == L_I64 {                                                        // the width that counts normally have
    if let Ok(sp) = col.span::<i64>() {                                         // can they be read in place
      return Ok(sp.to_vec());                                                   // one copy, and done
    }                                                                           // a stored column cannot lend its lanes
    let mut out = vec![0i64; len];                                              // compressed: L has to decode them
    col.read(0, &mut out).map_err(|e| format!("read i64 {label}: {e}"))?;       // into this buffer
    Ok(out)                                                                     // the decoded counts
  } else if m.r#type == L_I32 {                                                 // half as wide
    let mut raw = vec![0i32; len];                                              // a buffer of that width
    col.read(0, &mut raw).map_err(|e| format!("read i32 {label}: {e}"))?;       // L does not convert, so read them as they are
    Ok(raw.into_iter().map(|v| v as i64).collect())                             // then widen each
  } else {                                                                      // not a whole number
    Err(format!("read i64 {label}: unexpected L type {}", m.r#type))            // a fault of the pushed text, not of the data
  }                                                                             // L counts in longs or ints only
}                                                                               // a null count cannot occur: every group was counted

fn build_args_list<'ctx>(                                                       // lArg of a pushed text
  ctx: &'ctx Ctx, lits: &[PushLiteral]                                          // the constants by their numbers
) -> Result<Val<'ctx>, String> {                                                // one L list
  let mut vals = Vec::with_capacity(lits.len());                                // each as a value of L
  for lit in lits {                                                             // in order, for the text counts them
    vals.push(lit.to_l_val(ctx)?);                                              // a typed value, such as a date or a symbol
  }                                                                             // a constant that L cannot hold has stopped the scan
  let refs: Vec<ValRef<'_>> = vals.iter().map(Val::as_ref).collect();           // borrowed for the call below
  ctx.list(&refs).map_err(|e| format!("pushdown args list: {e}"))               // a general list, so the types may differ
}                                                                               // the text finds them by position, so their order is fixed

fn split_batch_zero_copy(                                                       // shares the rows out among the workers
  batch: RecordBatch, partitions: usize                                         // all rows, and how many parts the plan has
) -> Vec<Vec<RecordBatch>> {                                                    // for each part its batches
  let n = batch.num_rows();                                                     // all rows
  let p = partitions.max(1);                                                    // there is always one part
  let mut out = vec![Vec::new(); p];                                            // as many parts as the plan was told, some may stay empty
  if n == 0 {                                                                   // nothing to share out
    return out;                                                                 // empty parts are fine
  }                                                                             // the number of parts is still p, as the plan promised
  const BATCH_ROWS: usize = 65_536;                                             // a query can be stopped between two batches
  const MIN_ROWS_PER_PART: usize = 8_192;                                       // fewer are not worth another worker
  let eff_p = if n < MIN_ROWS_PER_PART * 2 { 1 }                                // too few for two parts
    else { p.min(n / MIN_ROWS_PER_PART).max(1) };                               // else as many as are worth it
  let chunk = n.div_ceil(eff_p);                                                // rounded up, so the last part may be shorter
  let mut off = 0usize;                                                         // the first row not yet given out
  for slot in out.iter_mut().take(eff_p) {                                      // the parts that get rows
    if off >= n {                                                               // rounding up can use the rows before the parts
      break;                                                                    // the rest stay empty
    }                                                                           // an empty part ends its stream at once
    let len = (n - off).min(chunk);                                             // the rows of this part
    slot.extend((off..off + len).step_by(BATCH_ROWS)                            // cut into batches
      .map(|o| batch.slice(o, BATCH_ROWS.min(off + len - o))));                 // still lent
    off += len;                                                                 // the next part starts here
  }                                                                             // a part may hold several batches
  out                                                                           // every row is in exactly one of them
}                                                                               // the parts keep the order of the table's rows
