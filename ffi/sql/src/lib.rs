//! `l-sql` — PostgreSQL (`pg`) & ClickHouse (`ch`) SQL engine plugin for L,
//! powered by Apache DataFusion over the 32-call `l-native` SDK.
//!
//! Exports (7 symbols; `sql_exec` and `sql_explain` bind with `-1`):
//!   l_abi, l_plugin_sql_{exec, explain, parse, stat, last, reset}

mod bridge;                                                                     // values and columns between L and Arrow
mod catalog;                                                                    // L's tables, views and scans as the engine sees them
mod dialect;                                                                    // reads the text of a statement in either dialect
mod probes;                                                                     // USDT probes and the counters of `.sql.stat`
mod pushdown;                                                                   // which filters and aggregates L can compute itself
mod rewrite;                                                                    // the meaning of expressions in each dialect
mod run;                                                                        // threads, memory and stopping
mod udfs;                                                                       // the SQL functions that the engine lacks
mod write;                                                                      // INSERT, CREATE and DROP

use arrow::datatypes::{Fields, Schema};                                         // the columns of an answer
use bridge::{                                                                   // the two sides of the bridge
  batches_to_l_table_ext, coerce, empty_schema_to_l_table, one_zero, Finite,    // the passes over types, and the way back
  QueryArena                                                                    // keeps lent columns alive
};                                                                              // `coerce` and `Finite` settle types, the rest moves data
use catalog::{                                                                  // the catalog of L tables
  build_table_meta_val, build_tables_list_val, build_view_meta_val,             // the answers of `.sql.meta` and `.sql.tables`
  describe_plan_scans,                                                          // what a plan reads, for `.sql.explain`
  list_workspace_tables, populate_plan_scans, resolve_table,                    // names, lookup, and reading for a query
  resolve_table_val, try_pushdown_aggregates, LTableProvider, ResolvedTable,    // one table, and the aggregates L computes
  ScanTelemetry, StorageKind,                                                   // what a scan did, and how a table is kept
};                                                                              // the last two describe a scan to the reports
use datafusion::common::config::Dialect;                                        // the parser dialect is an enum
use datafusion::common::TableReference;                                         // exact table names
use datafusion::datasource::ViewTable;                                          // a view's plan, registered under its name
use datafusion::execution::session_state::{SessionState, SessionStateBuilder};  // a session made of named parts
use datafusion::execution::runtime_env::RuntimeEnv;                             // memory limit and disk rules
use datafusion::execution::SessionStateDefaults as Defaults;                    // the engine's own lists of parts
use datafusion::logical_expr::{DdlStatement, LogicalPlan};                      // what a plan can be
use datafusion::physical_plan::{                                                // the operators
  displayable, execute_stream, ExecutionPlan};                                  // their text, and their rows batch by batch
use datafusion::prelude::{SessionConfig, SessionContext};                       // one planner session and its settings
use futures::StreamExt;                                                         // the next batch of a stream
use dialect::{                                                                  // the parser's side
  extract_line_col, parse_and_normalize, rewrite_names, tokens, DialectMode,    // text to statement, and places in the text
  ParsedSql, SqlParseError, StmtKind,                                           // what the parser answers
};                                                                              // the statement kinds decide which path runs
use l::sys::*;                                                                  // L's kind and type numbers
use l::{Attr, Bool, Char, Conn, Ctx, Error, Open, Status, Sym, Val, ValRef};    // the SDK types
use probes::{ErrorPhase, LastQueryReport, STATS};                               // the report of `.sql.last` and the counters
use run::{cancellable, levels, on_worker, room, runtime, Far, MAX_LEVELS};      // where the work runs
use std::collections::{HashMap, HashSet};                                       // names
use std::sync::atomic::Ordering::Relaxed;                                       // the counters need no order among threads
use std::sync::{Arc, OnceLock, RwLock};                                         // shared values and the store of views
use std::time::Instant;                                                         // the clock of each phase
use tokio::runtime::Runtime;                                                    // the worker threads

l::abi!();                                                                      // lets L check that the library fits its version
l::plugin!(sql_exec, handle_sql_exec);                                          // runs a statement; also `.sql.tables` and `.sql.meta`
l::plugin!(sql_explain, handle_sql_explain);                                    // plans a statement without running it
l::plugin!(sql_parse, handle_sql_parse);                                        // checks and normalizes the text only
l::plugin!(sql_stat, handle_sql_stat);                                          // the counters since the start or the last reset
l::plugin!(sql_last, handle_sql_last);                                          // the report of the latest statement
l::plugin!(sql_reset, handle_sql_reset);                                        // clears counters, report and views

/// Process-wide SQL view definitions (`CREATE VIEW` SQL strings only; zero data/plan cache).
static VIEWS: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();      // name to SQL text

fn views_store() -> &'static RwLock<HashMap<String, String>> {                  // where the views are kept
  VIEWS.get_or_init(|| RwLock::new(HashMap::new()))                             // made at its first use
}                                                                               // lives as long as the process

fn views() -> HashMap<String, String> {                                         // a copy of the view definitions, by exact name
  views_store().read().map(|g| g.clone()).unwrap_or_default()                   // empty when there are none
}                                                                               // a copy, so no lock is held while a view is planned

/// Parse on a worker, whose stack holds the deepest tree that `MAX_LEVELS` allows.
fn parse(                                                                       // text to statement
  rt: &Runtime, conn: &mut Conn<'_>, sql: &str, dialect: DialectMode            // the workers, L, the text and how to read it
) -> Result<ParsedSql, SqlParseError> {                                         // an error has its line and column
  let sql = sql.to_string();                                                    // the worker's own copy
  on_worker(rt, conn, async move {                                              // no L in here
    Ok(parse_and_normalize(&sql, dialect))                                      // its own error or the parsed statement
  })                                                                            // the text and its tree stay on that deep stack
  .unwrap_or_else(|message| Err(SqlParseError { message, line: 0, col: 0 }))    // stopped, out of memory, or a panic
}                                                                               // `line: 0` tells the reporter that no place is known

/// The engine's parts a query can reach. Left out: file formats and external tables (data comes from L
/// alone), and functions of lambdas (neither dialect has syntax for one). What is not named here is not linked.
fn session_parts(config: SessionConfig, env: Arc<RuntimeEnv>) -> SessionState { // one session's planner state
  SessionStateBuilder::new()                                                    // starts with no functions and no formats
    .with_config(config)                                                        // batch size, partitions and dialect
    .with_runtime_env(env)                                                      // L's memory limit, no spill files
    .with_expr_planners(Defaults::default_expr_planners())                      // [], EXTRACT, POSITION, SUBSTRING, OVERLAY
    .with_scalar_functions(Defaults::default_scalar_functions())                // maths, text, time, regex, arrays, encode
    .with_aggregate_functions(Defaults::default_aggregate_functions())          // sum .. percentile_cont
    .with_window_functions(Defaults::default_window_functions())                // row_number .. nth_value
    .with_table_function_list(Defaults::default_table_functions())              // generate_series and range
    .with_analyzer_rule(Arc::new(Finite))                                       // infinite dates and times, after the types are settled
    .build()                                                                    // the default catalog is made here
}                                                                               // every session gets the same parts

fn new_session(target_partitions: usize) -> Result<SessionContext, String> {    // fails only if its resources do
  let mut config = SessionConfig::new()                                         // the settings of one statement
    .with_target_partitions(target_partitions.max(1))                           // how many streams run beside each other
    .with_batch_size(65_536)                                                    // rows in one batch
    .with_information_schema(true);                                             // information_schema can be queried
  // DataFusion compares the plan's columns before and after planning, their notes too. Ours (catalog.rs, `l.type` and the like) say how a column
  // is kept in L; coalesce drops them on one side only, so UNION and DISTINCT over it failed. A wrong type is still an error when batches are built.
  config.options_mut().execution.skip_physical_aggregate_schema_check = true;   // names and types were equal
  let sp = &mut config.options_mut().sql_parser;                                // how SQL text is read
  sp.dialect = Dialect::PostgreSQL;                                             // both modes hand over normalized PostgreSQL text
  sp.support_varchar_with_length = true;                                        // varchar(20) is accepted; its length is not enforced
  sp.map_string_types_to_utf8view = false;                                      // text columns stay plain Utf8
  let ctx = SessionContext::new_with_state(session_parts(config, run::env()?)); // only the parts SQL text can reach, under L's memory limit
  udfs::register_all(&ctx);                                                     // the functions of both dialects that it lacks
  Ok(ctx)                                                                       // ready for tables
}                                                                               // each statement has its own, so nothing leaks into the next

fn plugin_wrap<'ctx>(                                                           // what every entry point does around its own work
  args: &[ValRef<'ctx>],                                                        // what L passed
  who: &str,                                                                    // the entry's name, for its messages
  f: impl FnOnce(ValRef<'ctx>) -> Result<Val<'ctx>, String>,                    // the work itself
) -> l::Result<Val<'ctx>> {                                                     // an answer, or an error raised in L
  let [input] = args else {                                                     // every entry takes one value, a list if there is more to say
    return Err(Error::new(                                                      // called with none or with several
      Status::ARG, format!("{who}: expected one argument")));                   // L shows the text
  };                                                                            // there is one
  f(*input).map_err(|msg| Error::new(Status::ENGINE, msg))                      // the message is raised in L as it is
}                                                                               // a panic is caught by the SDK, not here

struct QueryInput<'ctx> {                                                       // what a call asks for
  sql: String,                                                                  // the text, still in the caller's dialect
  dialect: DialectMode,                                                         // how to read it
  bound: HashMap<String, ValRef<'ctx>>,                                         // the tables given with the call, by name
  _keep: Vec<Val<'ctx>>,                                                        // their owners: `bound` only refers to them
}                                                                               // dropped at the end of the call, with its tables

fn read_l_string(val: ValRef<'_>, who: &str) -> Result<String, String> {        // text from a string, a char or a symbol
  let m = val.info().map_err(|e| format!("{who}: {e}"))?;                       // its shape and type
  match (m.kind, m.r#type) {                                                    // three forms are text
    (L_VECTOR, L_CHAR) => {                                                     // a string, the usual form
      let mut buf = vec![Char(0); m.len as usize];                              // room for its bytes
      if !buf.is_empty() {                                                      // an empty string has nothing to read
        val.read(0, &mut buf).map_err(|e| format!("{who}: {e}"))?;              // copy them out of L
      }                                                                         // all bytes are here
      let bytes: Vec<u8> = buf.into_iter().map(|c| c.0).collect();              // as plain bytes
      String::from_utf8(bytes)                                                  // the parser takes only UTF-8
        .map_err(|_| format!("{who}: SQL text is not valid UTF-8"))             // refused, not repaired
    }                                                                           // a string of L is UTF-8 from here on
    (L_ATOM, L_CHAR) => {                                                       // L makes a text of one letter an atom
      let c = val.unbox::<Char>().map_err(|e| format!("{who}: {e}"))?;          // the letter
      String::from_utf8(vec![c.0])                                              // half of a longer letter is no text
        .map_err(|_| format!("{who}: SQL text is not valid UTF-8"))             // the same refusal
    }                                                                           // `.sql.exec "x"` then fails in the parser, not here
    (L_ATOM, L_SYM) => {                                                        // a name, such as `pg or `trades
      let s = val.unbox::<Sym>().map_err(|e| format!("{who}: {e}"))?;           // the symbol
      String::from_utf8(s.as_bytes().map_err(|e| format!("{who}: {e}"))?        // its letters
        .to_vec())                                                              // a copy, since the symbol is only borrowed
        .map_err(|_| format!("{who}: invalid UTF-8 symbol"))                    // a symbol may hold any bytes
    }                                                                           // names go the same way as text
    _ => Err(format!("{who}: expected SQL string (char vector)")),              // a number, a table or a list
  }                                                                             // no other type is turned into text
}                                                                               // every branch has copied: L may free the value

fn parse_query_input<'ctx>(                                                     // takes the argument of an entry point apart
  ctx: &'ctx Ctx, arg: ValRef<'ctx>, who: &str                                  // `who` is named in the errors
) -> Result<QueryInput<'ctx>, String> {                                         // or what is wrong with the call
  let m = arg.info().map_err(|e| format!("{who}: {e}"))?;                       // a text or a list
  if m.kind != L_LIST {                                                         // only text was given
    return Ok(QueryInput {                                                      // the defaults complete it
      sql: read_l_string(arg, who)?,                                            // the whole argument is the statement
      dialect: DialectMode::Postgres,                                           // the dialect when none is named
      bound: HashMap::new(),                                                    // no tables came along
      _keep: Vec::new(),                                                        // so there is none to hold
    });                                                                         // `Val`s of the caller need no owner here
  }                                                                             // a list, then
  if m.len == 0 || m.len > 3 {                                                  // statement, dialect, tables: at most three
    return Err(format!("{who}: expected (sql; dialect) \
      or (sql; dialect; envDict)"));                                            // both forms that are accepted
  }                                                                             // the length is right
  let sql = read_l_string(                                                      // the statement comes first
    ctx.item(arg, 0).map_err(|e| format!("{who}: {e}"))?.as_ref(), who)?;       // it must be text
  let dialect = if m.len >= 2 {                                                 // the second item, if there is one
    let dv = ctx.item(arg, 1).map_err(|e| format!("{who}: {e}"))?;              // the dialect's name
    let dm = dv.info().map_err(|e| format!("{who}: {e}"))?;                     // it may be left out by (::)
    if dm.kind == L_ATOM && dm.r#type == L_ANY {                                // (::) is L's empty argument
      DialectMode::Postgres                                                     // the default again
    } else {                                                                    // a name was given
      DialectMode::from_name(&read_l_string(dv.as_ref(), who)?)?                // pg or ch, or one of their longer names
    }                                                                           // an unknown word has already raised its error
  } else {                                                                      // only the statement is in the list
    DialectMode::Postgres                                                       // also the default
  };                                                                            // the dialect is known

  let (mut bound, mut keep) = (HashMap::new(), Vec::new());                     // the tables, and what keeps them alive
  if m.len >= 3 {                                                               // tables came with the call
    let env_v = ctx.item(arg, 2).map_err(|e| format!("{who}: {e}"))?;           // a dictionary of names and tables
    let em = env_v.info().map_err(|e| format!("{who}: {e}"))?;                  // or (::) for none
    if em.kind == L_DICT {                                                      // names to tables
      let (kv, vv) = ctx.parts(env_v.as_ref())                                  // the names and the tables
        .map_err(|e| format!("{who}: {e}"))?;                                   // L could not split it
      let km = kv.info().map_err(|e| format!("{who}: {e}"))?;                   // what the names are
      if km.kind != L_VECTOR || km.r#type != L_SYM {                            // only a symbol vector can name tables
        return Err(format!("{who}: bound table env keys must be symbols"));     // such as a dictionary keyed by numbers
      }                                                                         // the keys are names
      let mut ksyms = vec![Sym::new(b""); km.len as usize];                     // room for the names
      if !ksyms.is_empty() {                                                    // an empty dictionary binds nothing
        kv.read(0, &mut ksyms).map_err(|e| format!("{who}: {e}"))?;             // copy the names
      }                                                                         // the names are here
      let vm = vv.info().map_err(|e| format!("{who}: {e}"))?;                   // how the tables are held
      for (i, sym) in ksyms.into_iter().enumerate() {                           // one table for each name
        let tname = String::from_utf8_lossy(                                    // bad UTF-8 becomes a mark, which no query finds
          sym.as_bytes().map_err(|e| format!("{who}: {e}"))?).into_owned();     // the name in SQL
        let tv = if vm.kind == L_LIST {                                         // the usual list of tables
          ctx.item(vv.as_ref(), i).map_err(|e| format!("{who}: {e}"))?          // the one in the same place as its name
        } else if vm.kind == L_TABLE || vm.kind == L_KEYED {                    // one table stands where the list should be
          ctx.keep(vv.as_ref()).map_err(|e| format!("{who}: {e}"))?             // every name then means that table
        } else {                                                                // anything else is no table
          return Err(format!("{who}: bound env values must be tables"));        // such as names to numbers
        };                                                                      // an owned handle to the table
        let vref = unsafe {                                                     // SAFETY: `_keep` holds the table as long as `bound`
          std::mem::transmute::<ValRef<'_>, ValRef<'ctx>>(tv.as_ref())          // the same handle, with the life of the call
        };                                                                      // no `ValRef` outlives `_keep`, whose struct holds both
        bound.insert(tname, vref);                                              // by its exact name
        keep.push(tv);                                                          // so that the handle stays valid
      }                                                                         // a name given twice keeps its last table
    } else if !(em.kind == L_ATOM && em.r#type == L_ANY) {                      // neither tables nor (::)
      return Err(format!("{who}: third argument \
      must be a sym!tables dict or (::)"));                                     // say what is accepted
    }                                                                           // the third item is read
  }                                                                             // the tables are bound

  Ok(QueryInput { sql, dialect, bound, _keep: keep })                           // all that the call asks for
}                                                                               // the vectors of names and lists are freed, the tables held

/// Dispatch `sql_exec`: handles `(`tables; ::)` and `(`meta; sym_or_tbl)` as
/// well as standard SQL queries/DDL/DML without adding extra plugin exports.
fn handle_sql_exec<'ctx>(                                                       // three requests come through one door
  ctx: &'ctx Ctx, args: &[ValRef<'ctx>]                                         // L's context and the argument
) -> l::Result<Val<'ctx>> {                                                     // a table, a name or an error
  plugin_wrap(args, "sql_exec", |arg| {                                         // one argument, errors as text
    if let Ok(m) = arg.info() {                                                 // its shape tells the requests apart
      if m.kind == L_VECTOR && m.r#type == L_SYM && m.len == 2 {                // (`meta;`trades): L makes two symbols one vector
        let mut syms = [Sym::new(b""), Sym::new(b"")];                          // room for both
        if arg.read(0, &mut syms).is_ok() && syms[0].as_bytes() == Ok(b"meta") {// the first says what is wanted
          let tname = String::from_utf8_lossy(                                  // the second is the table's name
            syms[1].as_bytes().map_err(|e| e.to_string())?,                     // a symbol without its bytes is an error
          )                                                                     // bad UTF-8 becomes a mark, so no table is found
          .into_owned();                                                        // the name as text
          let mut conn = ctx.open(Open::Host).map_err(|e| e.to_string())?;      // the interpreter, for the lookup
          return run_describe_name(ctx, &mut conn, &tname, &HashMap::new());    // the columns of that table or view
        }                                                                       // two other symbols are no statement: refused below
      }                                                                         // a vector of two symbols can mean nothing else
      if m.kind == L_LIST && m.len == 2 {                                       // (`tables;::), (`meta;table) or (sql;dialect)
        if let Ok(cmd_v) = ctx.item(arg, 0) {                                   // the first item decides
          if let Ok(cm) = cmd_v.info() {                                        // what the item is
            if cm.kind == L_ATOM && cm.r#type == L_SYM {                        // SQL text is a string, so a symbol is a request
              if let Ok(sym) = cmd_v.unbox::<Sym>() {                           // read it
                if let Ok(bytes) = sym.as_bytes() {                             // as bytes
                  if bytes == b"tables" {                                       // `.sql.tables[]`
                    let mut conn = ctx.open(Open::Host)                         // the interpreter, for the list
                      .map_err(|e| e.to_string())?;                             // no connection, no list
                    let vnames: Vec<String> = views_store()                     // the plugin alone knows the views
                      .read()                                                   // shared with other readers
                      .map(|g| g.keys().cloned().collect())                     // their names
                      .unwrap_or_default();                                     // none, if the lock was lost to a panic
                    return build_tables_list_val(ctx, &mut conn, &vnames);      // tables first, then views
                  }                                                             // with an argument, "tables" is a name like any other
                  if bytes == b"meta" {                                         // `.sql.meta` of a table, or of a name given as a string
                    let target = ctx.item(arg, 1).map_err(|e| e.to_string())?;  // the table, or its name as a string
                    return run_meta_target(ctx, target.as_ref());               // its columns and their types
                  }                                                             // any other symbol goes on as a statement
                }                                                               // only these two words are taken
              }                                                                 // a symbol that L cannot unbox falls through as well
            }                                                                   // a string stays on the way to the parser
          }                                                                     // no shape means L will report it below
        }                                                                       // `run_query` meets the same failure and names it
      }                                                                         // lists of three always carry a statement
    }                                                                           // none of the requests, so it is SQL
    let r = run_query(ctx, arg);                                                // its plan and session are gone on return
    if r.as_ref().is_err_and(|e| e != "stop") { run::settle(); }                // after Ctrl-C a worker may still be planning
    r                                                                           // the answer or the error
  })                                                                            // `plugin_wrap` turns the text into L's error
}                                                                               // the same door for all, so the exports stay seven

fn run_meta_target<'ctx>(                                                       // `.sql.meta` of a table or of a name
  ctx: &'ctx Ctx, target: ValRef<'_>                                            // what to describe
) -> Result<Val<'ctx>, String> {                                                // column names, L types, SQL types and storage
  let mut conn = ctx.open(Open::Host)                                           // L tells how the table is stored
    .map_err(|e| format!("sql meta host open: {e}"))?;                          // without it there is no answer
  let m = target.info().map_err(|e| format!("sql meta info: {e}"))?;            // a table or its name
  if m.kind == L_TABLE || m.kind == L_KEYED {                                   // a table itself
    let owned = ctx.keep(target).map_err(|e| format!("sql meta keep: {e}"))?;   // hold it while it is looked at
    let rt = resolve_table_val(ctx, &mut conn, "<table_val>", owned)?;          // it has no name, so errors call it this
    return build_table_meta_val(ctx, &rt);                                      // its columns
  }                                                                             // then it must be a name
  let name = read_l_string(target, "sql_meta")?;                                // a string or a symbol
  run_describe_name(ctx, &mut conn, &name, &HashMap::new())                     // as DESCRIBE answers
}                                                                               // the lookup connection closes on return

fn run_describe_name<'ctx>(                                                     // DESCRIBE, and `.sql.meta` of a name
  ctx: &'ctx Ctx,                                                               // makes the answer
  conn: &mut Conn<'ctx>,                                                        // looks names up
  name: &str,                                                                   // a table or a view
  bound: &HashMap<String, ValRef<'ctx>>,                                        // the call's own tables, which hide the workspace
) -> Result<Val<'ctx>, String> {                                                // the same columns as for a table value
  let views = views();                                                          // as they are now
  if !bound.contains_key(name) && views.contains_key(name) {                    // a view that no table of the call hides
    let rt = runtime(conn)?;                                                    // planning a view may take a deep stack
    let df_ctx = Far::new(new_session(1)?, &rt);                                // dropped on a worker, as its plans are deep too
    register_catalog(                                                           // with all it reads
      ctx, conn, &df_ctx, &rt, &[name.to_string()], false, bound, &views, 1     // this view alone, on one partition
    )?;                                                                         // it must still plan
    let (session, view) = (df_ctx.clone(), name.to_string());                   // the worker's copies
    let schema = on_worker(&rt, conn, async move {                              // look there
      let plan = session.table(TableReference::bare(view))                      // found as registered, without case folding
        .await.map_err(|e| e.to_string())?;                                     // the plan ends there too
      Ok(Arc::new(plan.schema().as_arrow().clone()))                            // only its columns come back
    })                                                                          // the worker is done
    .map_err(|e| format!("describe view '{name}': {e}"))?;                      // name the view
    return build_view_meta_val(ctx, &schema);                                   // as a table
  }                                                                             // a table, then
  let resolved = resolve_table(ctx, conn, name, bound)?;                        // the call's table, or the workspace's
  build_table_meta_val(ctx, &resolved)                                          // L types beside SQL types
}                                                                               // a view shows no storage: it has no rows of its own

/// Sort the tables and views a statement reads: `views` ends with each view after everything it is made of.
fn order_names<'a>(                                                             // depth first
  rt: &Runtime, conn: &mut Conn<'_>, name: &str,                                // the workers, L, and the name to place
  defs: &'a HashMap<String, String>, bound: &write::Bound<'_>,                  // the views' texts, and the call's own tables
  seen: &mut HashSet<String>, base: &mut Vec<String>,                           // every name met so far, and the tables found
  views: &mut Vec<(String, &'a str)>                                            // the views found, each with its text
) {                                                                             // the lists are the answer
  if !seen.insert(name.to_string()) {                                           // met before, so it is in place already
    return;                                                                     // and a view that reads itself ends here
  }                                                                             // a new name
  let Some(sql) = defs.get(name).filter(|_| !bound.contains_key(name)) else {   // a table of the call hides a view
    return base.push(name.to_string())                                          // no view has the name, so it is a table
  };                                                                            // a view: go on with its text
  for dep in parse(rt, conn, sql, DialectMode::Postgres)                        // the kept text is PostgreSQL's already
    .map(|p| p.tables).unwrap_or_default() {                                    // what the view reads
    order_names(rt, conn, &dep, defs, bound, seen, base, views);                // comes first
  }                                                                             // all that this view needs is listed by now
  views.push((name.to_string(), sql));                                          // then the view
}                                                                               // so registering in order never meets an unknown name

/// Resolve base L tables and SQL views (including transitive view dependencies)
/// and register them on `df_ctx`.
#[allow(clippy::too_many_arguments)]                                            // each argument is a part of the query's state
fn register_catalog<'ctx>(                                                      // the engine's names for L's tables
  ctx: &'ctx Ctx,                                                               // keeps L's values
  conn: &mut Conn<'ctx>,                                                        // looks the tables up
  df_ctx: &SessionContext,                                                      // the session that learns the names
  rt: &Arc<Runtime>,                                                            // plans of views are made there
  requested: &[String],                                                         // the names in the statement
  full_catalog: bool,                                                           // whether the statement reads the catalog
  bound: &HashMap<String, ValRef<'ctx>>,                                        // the call's own tables
  views_map: &HashMap<String, String>,                                          // the view definitions to use
  target_partitions: usize,                                                     // how many streams a scan offers
) -> Result<Vec<ResolvedTable<'ctx>>, String> {                                 // the tables, in the order of their numbers
  let mut names = requested.to_vec();                                           // what the statement reads
  if full_catalog {                                                             // and for a catalog query everything there is
    names.extend(list_workspace_tables(conn)?);                                 // the tables
    names.extend(bound.keys().chain(views_map.keys()).cloned());                // the call's tables and the views
  }                                                                             // every name once is enough
  let (mut seen, mut base_names, mut view_order) =                              // tables and ordered views
    (HashSet::new(), Vec::new(), Vec::new());                                   // none so far
  for name in &names {                                                          // follow each name
    order_names(                                                                // down to its tables
      rt, conn, name, views_map, bound,                                         // where names are looked up
      &mut seen, &mut base_names, &mut view_order                               // what has been found
    );                                                                          // each table and view is listed once
  }                                                                             // a name shared by two views was taken only once

  let mut resolved = Vec::with_capacity(base_names.len());                      // the tables that are found
  for tname in &base_names {                                                    // the tables come before the views over them
    match resolve_table(ctx, conn, tname, bound) {                              // find it and read its columns
      Ok(tbl) => {                                                              // it is there
        let id = resolved.len();                                                // a scan finds its table by this number
        let provider = Arc::new(LTableProvider {                                // the engine's view of the table: no data yet
          table_id: id,                                                         // its place in `resolved`
          name: tbl.name.clone(),                                               // for plans and messages
          schema: Arc::clone(&tbl.schema),                                      // columns with their Arrow types
          col_map: tbl.col_map.clone(),                                         // the same columns by exact name
          target_partitions,                                                    // its batches are split into so many streams
          rows: tbl.rows_est,                                                   // the planner weighs tables by it
          agg: None,                                                            // a plain scan; an aggregate may take its place later
        });                                                                     // it reads nothing until the plan is known
        df_ctx                                                                  // make it known to the planner
          .register_table(TableReference::bare(tbl.name.as_str()), provider)    // bare: L has no schemas or catalogs
          .map_err(|e| format!("register table '{}': {e}", tbl.name))?;         // the engine refused the name
        resolved.push(tbl);                                                     // at the place its number says
      }                                                                         // every reference to the table in the plan leads to this one entry
      Err(_) if full_catalog => continue,                                       // a list leaves out what cannot be read
      Err(e) => return Err(e),                                                  // a query needs all of its tables
    }                                                                           // the numbers have no gaps, although names may be skipped
  }                                                                             // next table

  if view_order.iter()                                                          // views nest in one another
    .map(|(_, v)| tokens(v, &sqlparser::dialect::PostgreSqlDialect {})          // each text as tokens
      .map_or(usize::MAX, |t| levels(&t)))                                      // its depth; one that cannot be read is too deep
    .fold(0, usize::saturating_add) > MAX_LEVELS {                              // the depths add up at worst
    return Err("the views of this query are too deep together".to_string());    // their plans become one tree
  }                                                                             // not too deep
  for (vname, vsql) in view_order {                                             // each after what it reads
    if (!full_catalog || requested.contains(&vname))                            // a list of names may show both
      && resolve_table(ctx, conn, &vname, &HashMap::new()).is_ok() {            // L made a table of that name later
      return Err(format!("'{vname}' is both a view and a table: \
      drop the view or rename the table"));                                     // the view would hide it
    }                                                                           // only the view
    let (session, text, view) =                                                 // the worker's copies
      (df_ctx.clone(), vsql.to_string(), vname.clone());                        // the session is shared, the texts are copied
    let plan = match on_worker(rt, conn, async move {                           // deep views need the worker's stack
      let plan = session.sql(&text).await.map_err(|e| e.to_string())?           // the view's own query
        .into_unoptimized_plan();                                               // moved, not copied
      rewrite::view(plan, &text, &view).map_err(|e| e.to_string())              // by the rules of its own dialect
    }) {                                                                        // the worker's answer
      Ok(plan) => plan,                                                         // it still works
      Err(e) if full_catalog && e != "stop" && e != "wsfull" => continue,       // a list leaves out a view whose table is gone
      Err(e) => return Err(format!("view '{vname}': {e}")),                     // a query cannot
    };                                                                          // a stopped or full workspace is never passed over
    df_ctx.register_table(                                                      // later views and the statement can read it now
      TableReference::bare(vname.as_str()),                                     // quoted or not, the name is not folded
      Arc::new(ViewTable::new(plan, Some(vsql.to_string()))))                   // the plan, and its text for information_schema
      .map_err(|e| format!("register view '{vname}': {e}"))?;                   // the name is taken
  }                                                                             // next view

  Ok(resolved)                                                                  // the tables; the session knows the views
}                                                                               // the providers know a table only by its number here

#[allow(clippy::too_many_arguments)]                                            // every part of the report is an argument
fn record_error(                                                                // notes a failed statement and makes the error L raises
  qid: u64,                                                                     // the statement's number
  phase: ErrorPhase,                                                            // how far it came
  dialect: DialectMode,                                                         // how it was read
  sql: &str,                                                                    // as the caller wrote it
  normalized: &str,                                                             // as the planner got it, empty if it never did
  msg: &str,                                                                    // what went wrong
  line: u64,                                                                    // the line in the text, 0 when unknown
  col: u64,                                                                     // the column in that line
  t_total: Instant,                                                             // when the statement began
) -> String {                                                                   // the text of the error in L
  let inner = msg                                                               // the engine's words for it
    .contains("does not support logical expression ScalarSubquery");            // a correlated subquery that it could not plan
  let msg = if inner {                                                          // say what to write instead
    "a subquery that compares with the outer row by <, <=, > or >= \
      is not supported: for the last earlier row use L's aj, \
      aj[`sym`ts; t; q], otherwise a join with GROUP BY"                        // the two forms that work
  } else {                                                                      // any other error
    msg                                                                         // is clear as it is
  };                                                                            // the text to report
  STATS.errors.fetch_add(1, Relaxed);                                           // one more in `.sql.stat`
  probes::fire_error(qid, phase, msg, line, col);                               // to a tracer, if one listens
  probes::fire_query_done(                                                      // the statement is over
    qid, t_total.elapsed().as_nanos() as u64, 0, 0, phase as i64);              // no rows, and the phase that failed
  probes::set_last_report(LastQueryReport {                                     // `.sql.last` shows the failure
    qid,                                                                        // its number, as the probes give it
    dialect: dialect.as_str().to_string(),                                      // pg or ch
    sql: sql.to_string(),                                                       // the caller's text
    normalized: normalized.to_string(),                                         // the text that was planned
    status: phase.as_str().to_string(),                                         // the phase that failed
    error: msg.to_string(),                                                     // the full message
    line,                                                                       // where in the text
    col,                                                                        // and in which column
    total_us: t_total.elapsed().as_secs_f64() * 1e6,                            // microseconds until it failed
    ..Default::default()                                                        // no rows and no plan
  });                                                                           // probes and report tell the same story
  let own = if msg.contains("Resources exhausted: ") {                          // DataFusion's name for a full pool
    "wsfull"                                                                    // L's name for it
  } else {                                                                      // else the text behind the last colon
    msg.rsplit(": ").next().unwrap_or(msg)                                      // the cause
  };                                                                            // may be one of L's own errors
  if matches!(own, "wsfull" | "stop") {                                         // L's own two errors
    return own.to_string();                                                     // a caller traps them by name; `.sql.last` keeps the full text
  }                                                                             // every other error is SQL's
  if line > 0 {                                                                 // the place is known
    format!("sql[{} {line}:{col}]: {msg}", phase.as_str())                      // such as sql[parse 1:15]
  } else {                                                                      // no place in the text
    format!("sql[{}]: {msg}", phase.as_str())                                   // the phase alone
  }                                                                             // the text is ready
}                                                                               // one form for every phase, so callers can parse it

fn run_query<'ctx>(                                                             // one statement from text to answer
  ctx: &'ctx Ctx, arg: ValRef<'ctx>                                             // the statement, its dialect and tables
) -> Result<Val<'ctx>, String> {                                                // a table, a name or an error
  let qid = probes::next_qid();                                                 // joins its probes and its report
  let t_total = Instant::now();                                                 // the whole time counts from here
  STATS.queries.fetch_add(1, Relaxed);                                          // failed ones are counted too

  let input = parse_query_input(ctx, arg, "sql_exec").inspect_err(|m| {         // no statement yet, or a dialect that does not exist
    STATS.errors.fetch_add(1, Relaxed);                                         // one more
    probes::set_last_report(LastQueryReport {                                   // `.sql.last` must not show the one before
      qid, status: ErrorPhase::Parse.as_str().to_string(),                      // it counts as a failed parse
      error: m.clone(), ..Default::default()                                    // the message is all there is
    });                                                                         // the other fields are empty: the statement never ran
  })?;                                                                          // the error as it is
  probes::fire_query_start(                                                     // to a tracer: it begins
    qid, &input.sql, input.dialect as i64, 0, input.bound.len());               // 0: it runs, 1 would be explain

  let mut conn = ctx.open(Open::Host)                                           // needed even for text that will not parse: it knows -s
    .map_err(|e| format!("sql_exec host open: {e}"))?;                          // without it nothing can be read
  let rt = &runtime(&mut conn)?;                                                // as many workers as -s says, under L's memory limit
  // 1. Parse + normalize
  probes::fire_parse_start(qid, input.dialect as i64, input.sql.len());         // how long the text is
  let t_parse = Instant::now();                                                 // the parser's clock
  let parsed = match parse(rt, &mut conn, &input.sql, input.dialect) {          // the checks for depth and dialect are in there
    Ok(p) => {                                                                  // the text is SQL
      let p_ns = t_parse.elapsed().as_nanos() as u64;                           // for the counter and the probe
      STATS.parse_ns.fetch_add(p_ns, Relaxed);                                  // the total of all statements
      probes::fire_parse_done(qid, p_ns, p.rewrites, p.tables.len(), 0);        // 0: no error
      p                                                                         // what to plan, with the names it reads
    }                                                                           // the clock stops only once for a good text
    Err(e) => {                                                                 // the text is not SQL, or was stopped
      let p_ns = t_parse.elapsed().as_nanos() as u64;                           // failed parses take time too
      STATS.parse_ns.fetch_add(p_ns, Relaxed);                                  // counted like any other
      probes::fire_parse_done(                                                  // nothing was rewritten or read
        qid, p_ns, 0, 0, ErrorPhase::Parse as i64);                             // the last number says that it failed
      return Err(record_error(                                                  // noted, then raised in L
        qid, ErrorPhase::Parse, input.dialect, &input.sql, "", &e.message,      // no normalized text exists
        e.line, e.col, t_total,                                                 // the place that the parser names
      ));                                                                       // `.sql.last` holds the same place in two numbers
    }                                                                           // no table was looked up so far
  };                                                                            // the statement is known
  let parse_ns = t_parse.elapsed().as_nanos() as u64;                           // for the report of this statement

  let fail_at = |phase, m: &str, (line, col)| record_error(                     // note an error and where it is, and pass it on
    qid, phase, input.dialect, &input.sql, &parsed.normalized,                  // what is the same for all of them
    m, line, col, t_total);                                                     // what went wrong, and where
  let fail = |phase, m: String| fail_at(phase, &m, (0, 0));                     // one without a place

  // 2. Direct non-DataFusion DDL / Metadata statements
  match &parsed.kind {                                                          // what kind of statement it is
    StmtKind::Describe(tname) => {                                              // DESCRIBE t
      let val = run_describe_name(ctx, &mut conn, tname, &input.bound)          // a table's columns, or a view's
        .map_err(|m| fail(ErrorPhase::Catalog, m))?;                            // such as a name that is unknown
      record_simple_ok(qid, &input, &parsed, parse_ns, t_total, &val);          // `.sql.last` shows the DESCRIBE
      return Ok(val);                                                           // the table of columns is the whole answer
    }                                                                           // no plan was needed
    StmtKind::DropTable { names, if_exists } => {                               // DROP TABLE a, b
      let val = write::drop_names(                                              // all of them or none
        ctx, &mut conn, names, *if_exists, &input.bound, "table"                // a view of that name is refused
      ).map_err(|m| fail(ErrorPhase::Catalog, m))?;                             // nothing was dropped
      record_simple_ok(qid, &input, &parsed, parse_ns, t_total, &val);          // the answer has a row for each table
      return Ok(val);                                                           // the names that went
    }                                                                           // views over it stay, and fail when they are read
    StmtKind::DropView { names, if_exists } => {                                // DROP VIEW a, b
      let val = write::drop_names(                                              // all of the views or none
        ctx, &mut conn, names, *if_exists, &input.bound, "view"                 // a table of that name is refused
      ).map_err(|m| fail(ErrorPhase::Catalog, m))?;                             // every view is still there
      record_simple_ok(qid, &input, &parsed, parse_ns, t_total, &val);          // the answer has a row for each view
      return Ok(val);                                                           // the views that went
    }                                                                           // the tables they read are untouched
    StmtKind::CreateView { name, or_replace, if_not_exists, query_sql } => {    // CREATE VIEW v AS SELECT ..
      let val = exec_create_view(                                               // planned once as a check, then stored
        ctx, &mut conn, name, *or_replace, *if_not_exists, query_sql,           // its name, its options and its text
        &parsed.tables, &input.bound)                                           // what it reads, and what it must not read
        .map_err(|m| fail(ErrorPhase::Plan, m))?;                               // no view was made
      record_simple_ok(qid, &input, &parsed, parse_ns, t_total, &val);          // `.sql.last` shows the CREATE
      return Ok(val);                                                           // the view's name and its status
    }                                                                           // the text is kept, not the plan
    StmtKind::Query | StmtKind::Insert { .. } => {}                             // these are planned below
  }                                                                             // only statements with rows go on

  // 3. Plan, pushdown, execute, and materialize via DataFusion
  let target_partitions = rt.metrics().num_workers();                           // one partition for each worker
  let mut arena = QueryArena::new();                                            // holds the L columns lent to the engine

  let (out_val, rows_out, cols_out, plan_ns, exec_ns, mat_ns, scan_tel,         // the answer, its size and the times
    phys_txt) = {                                                               // plans and session end with this block
    let df_ctx = Far::new(new_session(target_partitions)?, rt);                 // its drop must not run on L's small stack
    let resolved = register_catalog(                                            // the engine learns the names in the statement
      ctx, &mut conn, &df_ctx, rt, &parsed.tables,                              // the tables it reads
      parsed.needs_full_catalog, &input.bound, &views(), target_partitions,     // with today's views
    ).map_err(|m| fail(ErrorPhase::Catalog, m))?;                               // a table that is not there

    probes::fire_plan_start(qid, resolved.len());                               // to a tracer: so many tables
    let t_plan = Instant::now();                                                // the planner's clock
    let (session, text) = (df_ctx.clone(), parsed.plan_text().to_string());     // an INSERT is planned as its query
    let dialect = input.dialect;                                                // whose rules apply
    let (exact, logical) = match on_worker(rt, &mut conn, async move {          // rewriting recurses as deep as the statement nests
      session.state().create_logical_plan(&text).await                          // names and types are settled
        .and_then(|p| rewrite::apply(p, dialect))                               // with the meaning of the dialect
        .map(|p| (rewrite::numerics(&p), Arc::new(p)))                          // shared from here on
        .map_err(|e| e.to_string())                                             // the engine's own text
    }) {                                                                        // the worker has answered
      Ok((exact, lp)) => (exact, Far::new(lp, rt)),                             // the plan is freed by a worker, however deep it is
      Err(msg) => {                                                             // DataFusion's text
        return Err(fail_at(ErrorPhase::Plan, &msg, extract_line_col(&msg)));    // it may name the place
      }                                                                         // no scan was made, so nothing has to be undone
    };                                                                          // the plan, and which columns are numeric

    match logical.as_ref() {                                                    // a look only
      LogicalPlan::Ddl(DdlStatement::CreateMemoryTable(cmt)) => {               // CREATE TABLE, with or without a query
        let plan_ns = t_plan.elapsed().as_nanos() as u64;                       // the time to plan the statement itself
        STATS.plan_ns.fetch_add(plan_ns, Relaxed);                              // added for `.sql.stat`
        let ct = parsed.ct_meta.clone().unwrap_or_default();                    // name, keys and options from the parser
        let exists = write::creatable(                                          // may the name be used
          ctx, &mut conn, &input.bound, &ct.name, "table"                       // a view or a variable is never replaced
        ).map_err(|m| fail(ErrorPhase::Exec, m))?;                              // it may not
        if exists && !ct.or_replace {                                           // it is a table already
          if !ct.if_not_exists {                                                // nobody allowed for that
            return Err(fail(ErrorPhase::Exec,                                   // refused
              format!("table '{}' already exists", ct.name)));                  // the old table is untouched
          }                                                                     // IF NOT EXISTS was written
          let name = l_sym(ctx, &ct.name)?;                                     // IF NOT EXISTS answers as a new one does
          record_simple_ok(qid, &input, &parsed, parse_ns, t_total, &name);     // nothing was done
          return Ok(name);                                                      // the table stays as it is
        }                                                                       // the name may be written
        if let Some(c) = ct.primary_keys.iter().chain(&ct.order_by)             // PRIMARY KEY and ORDER BY
          .find(|c| !cmt.input.schema().has_column_with_unqualified_name(c)) {  // a key must be a column
          return Err(fail(ErrorPhase::Plan, format!(                            // name the one that is not
            "key column \"{c}\" is not in table '{}'", ct.name)));              // nothing was made
        }                                                                       // the keys are there
        if !ct.primary_keys.is_empty()                                          // a table without keys may have any columns
          && ct.primary_keys.len() == cmt.input.schema().fields().len() {       // nothing beside the keys
          return Err(fail(ErrorPhase::Plan, format!(                            // a keyed table of L has values
            "table '{}' needs a column that is not in PRIMARY KEY", ct.name))); // say what is missing
        }                                                                       // it has one
        if ct.primary_keys.iter().zip(cmt.input.schema().fields())              // key and column in the same place
          .any(|(k, f)| k != f.name()) {                                        // L keeps the key columns first
          return Err(fail(ErrorPhase::Plan, format!(                            // moved silently, a plain INSERT would fill the wrong ones
            "PRIMARY KEY of table '{}' must name its first columns, \
            in their order: put the key columns first in the column list",      // reordering is left to the caller
            ct.name)));                                                         // and nothing was made
        }                                                                       // the columns stay where they were declared
        let is_empty_ddl = matches!(                                            // columns were declared, and no query gives rows
          cmt.input.as_ref(),                                                   // what the table is made from
          LogicalPlan::EmptyRelation(er) if !er.produce_one_row                 // such a plan has columns and no row
        );                                                                      // `SELECT 1` has one row, so it is not taken for a DDL
        let (tbl_val, rows_out, cols_out, exec_ns, mat_ns, scan_tel,            // the new table and what it took
          phys_txt) = if is_empty_ddl {                                         // only columns were declared
          let schema = write::times(cmt.input.schema().as_arrow());             // TIME is L's time
          let cols = schema.fields().len();                                     // for the report
          let t_mat = Instant::now();                                           // the clock of the building
          let v = empty_schema_to_l_table(                                      // keyed and typed
            ctx, &schema, &ct.primary_keys, &ct.guid_cols,                      // the uuid columns become L's guid
            &ct.order_by.iter().take(1).cloned().collect())                     // the first sort column is marked as sorted
            .map_err(|m| fail(ErrorPhase::Materialize, m))?;                    // a type that L has no column for
          (v, 0usize, cols, 0u64, t_mat.elapsed().as_nanos() as u64,            // no rows, and nothing was run
            Vec::new(), "CreateTable".to_string())                              // no scan; this stands for the plan
        } else {                                                                // CREATE TABLE .. AS SELECT
          let (v, r, c, e_ns, m_ns, tel, ptxt) =                                // table, rows, columns, times, scans, plan
            execute_and_materialize(                                            // run its query
              ctx, &mut conn, &df_ctx, rt, Arc::clone(&cmt.input),              // the query inside the CREATE
              &resolved, &mut arena,                                            // the tables it reads
              target_partitions, qid, &ct.guid_cols,                            // the uuid columns become guids
              &mut |rows| write::keyed(&ct.primary_keys, rows), &fail_at,       // no null in a key; keys and order come with the store
          )?;                                                                   // an error is noted already
          (v, r, c, e_ns, m_ns, tel, ptxt)                                      // the same parts for both ways
        };                                                                      // the table is built, not stored
        let none: &[String] = &[];                                              // an empty table has its keys and its order already
        let how = write::Put { old: false, append: false,                       // a new table
          keys: if is_empty_ddl { none } else { &ct.primary_keys },             // the keys, for the rows of a query
          sort: if is_empty_ddl { none } else { &ct.order_by } };               // and their order
        let stored = write::put(ctx, &mut conn,                                 // the last step
          l_sym(ctx, &ct.name)?.as_ref(), &how, tbl_val.as_ref())               // under its name, in L's workspace
          .map_err(|m| fail(ErrorPhase::Exec, m))?;                             // L refused it: nothing was stored
        (stored, rows_out, cols_out, plan_ns, exec_ns, mat_ns, scan_tel,        // the answer is the table's name
          phys_txt)                                                             // for `.sql.last`
      }                                                                         // the old table, if any, is replaced in one step
      _ => {                                                                    // rows: a query or an INSERT
        let plan_ns = t_plan.elapsed().as_nanos() as u64;                       // the time to plan the text of the statement
        STATS.plan_ns.fetch_add(plan_ns, Relaxed);                              // the engine's rules add theirs later
        let mut into = None;                                                    // an INSERT's target
        if let StmtKind::Insert { table, .. } = &parsed.kind {                  // rows for a table
          into = Some(write::target(ctx, &mut conn, &input.bound, table)        // found before anything runs
            .map_err(|m| fail(ErrorPhase::Catalog, m))?);                       // a view or a table on disk is refused
        }                                                                       // a query has none
        let mut fit = |rows| match (&into, &parsed.kind) {                      // between the engine and L
          (Some(t), StmtKind::Insert { columns, .. }) =>                        // the target's types
            write::fit(&df_ctx, input.dialect, t, columns, &exact, rows),       // cast as the dialect does, or an error
          _ => Ok(rows),                                                        // a query's own
        };                                                                      // the closure borrows the target until the rows are in
        let (mut v, r, c, e_ns, m_ns, tel, ptxt) = execute_and_materialize(     // an INSERT replaces v below
          ctx, &mut conn, &df_ctx, rt, Arc::clone(&logical),                    // the statement, or the rows of the INSERT
          &resolved, &mut arena,                                                // the tables they come from
          target_partitions, qid, &HashSet::new(), &mut fit, &fail_at,          // no uuid columns to mark
        )?;                                                                     // the rows are an L table now
        if let (Some(ResolvedTable { val, pk_cols, .. }),                       // the last step of an INSERT
          StmtKind::Insert { table, overwrite, .. }) = (into, &parsed.kind) {   // the target and how to write
          drop((val, resolved));                                                // L copies a table that anybody holds, so let go of it
          arena = QueryArena::new();                                            // and of its columns, once no worker reads them
          let (name, how) = (l_sym(ctx, table)?, write::Put {                   // where, and in what way
            old: true, keys: &pk_cols, sort: &[], append: !*overwrite });       // onto the old rows, unless OVERWRITE was written
          let to = input.bound.get(table).copied().unwrap_or(name.as_ref());    // a table of the call is returned, not stored
          v = write::put(ctx, &mut conn, to, &how, v.as_ref())                  // the name, or the new table of the call
            .map_err(|m| fail(ErrorPhase::Exec, m))?;                           // the old rows are as they were
        }                                                                       // stored
        (v, r, c, plan_ns, e_ns, m_ns, tel, ptxt)                               // the answer and what it took
      }                                                                         // both leave a table, or a name, in v
    }                                                                           // v holds the L value to return, whatever the statement was
  };                                                                            // session and plans were dropped before the arena is

  drop(arena);                                                                  // wait for the last reader and unpin before the clock stops
  let total_ns = t_total.elapsed().as_nanos() as u64;                           // from the call to here
  probes::fire_query_done(qid, total_ns, rows_out, cols_out, 0);                // 0: it worked

  let pushdown_ns: u64 = scan_tel.iter().map(|s| s.pushdown_ns).sum();          // what L spent on filters and aggregates
  let bridge_ns: u64 = scan_tel.iter().map(|s| s.bridge_ns).sum();              // what it took to hand columns over
  let rows_in: u64 = scan_tel.iter().map(|s| s.rows_out as u64).sum();          // rows that the scans gave to the engine
  let (mut pushed_tables, mut pushed_exprs, mut bridge_cols,                    // one entry for each scan, or for each column
    mut bridge_modes) =                                                         // how each column came over
    (Vec::new(), Vec::new(), Vec::new(), Vec::new());                           // the lists of the report
  for s in scan_tel {                                                           // every table read
    pushed_tables.push(s.table);                                                // its name
    pushed_exprs.push(s.pushed_expr);                                           // the q code that L ran, or the columns lent as they are
    for (c, m) in s.bridge_cols {                                               // every column it gave
      bridge_cols.push(c);                                                      // table and column
      bridge_modes.push(m.as_str().to_string());                                // lent, copied, decoded or as a dictionary
    }                                                                           // next column
  }                                                                             // next scan

  probes::set_last_report(LastQueryReport {                                     // what `.sql.last` will show
    qid,                                                                        // its number
    dialect: input.dialect.as_str().to_string(),                                // the dialect it was read in
    sql: input.sql,                                                             // the text as written
    normalized: parsed.normalized,                                              // the text as planned
    status: "ok".to_string(),                                                   // no phase failed
    parse_us: parse_ns as f64 / 1e3,                                            // microseconds to parse
    pushdown_us: pushdown_ns as f64 / 1e3,                                      // filters and aggregates in L
    bridge_us: bridge_ns as f64 / 1e3,                                          // columns to Arrow
    plan_us: plan_ns as f64 / 1e3,                                              // the statement's plan, without the engine's rules
    exec_us: exec_ns as f64 / 1e3,                                              // the engine's own work
    materialize_us: mat_ns as f64 / 1e3,                                        // the answer into L
    total_us: total_ns as f64 / 1e3,                                            // all of it, from the call on
    rows_in,                                                                    // as counted above
    rows_out: rows_out as u64,                                                  // rows of the answer, or rows written
    cols_out: cols_out as u64,                                                  // columns of the same
    pushed_tables,                                                              // the tables that were scanned
    pushed_exprs,                                                               // and the code for each
    bridge_cols,                                                                // the columns that were read
    bridge_modes,                                                               // and the way each took
    physical_plan: phys_txt,                                                    // the operators as text
    ..Default::default()                                                        // no error and no place
  });                                                                           // stored last, so a failed statement never looks good
  Ok(out_val)                                                                   // to the caller
}                                                                               // the lent columns are free for L to change again

/// The plan that runs, its operators and their text, for a query and for `.sql.explain`.
/// L's types first, then the engine's rules, `Finite` among them, and last what L can compute itself. With it the columns as the statement defines
/// them: their notes say which L type each was read from, and the engine's rules do not keep those notes apart.
async fn tuned(                                                                 // async, as making the operators awaits the scans
  state: &SessionState, plan: LogicalPlan, kinds: &[StorageKind],               // the session, the statement, the tables' storage
  target_partitions: usize                                                      // the streams of an aggregate that L computes
) -> Result<(LogicalPlan, Arc<dyn ExecutionPlan>, String, Fields), String> {    // plan, operators, their text, columns
  let plan = coerce(plan).and_then(|p| one_zero(p, true))                       // types, and what the rules may compute
    .map_err(|e| e.to_string())?;                                               // such as text that is no uuid
  let cols = plan.schema().as_arrow().fields().clone();                         // before the rules
  let plan = state.optimize(&plan).map_err(|e| e.to_string())?;                 // rules
  let plan = one_zero(                                                          // what the engine keeps
    try_pushdown_aggregates(plan, kinds, target_partitions)?, false)            // aggregates that L computes become scans
    .and_then(run::wanted).map_err(|e| e.to_string())?;                         // long joins look whether the query still goes on
  let phys = state.query_planner().create_physical_plan(&plan, state)           // the operators; the rules have run
    .await.map_err(|e| e.to_string())?;                                         // a form the engine cannot run
  let text = displayable(phys.as_ref()).indent(false).to_string();              // as deep as the plan, so written here
  Ok((plan, phys, text, cols))                                                  // the caller runs it or prints it
}                                                                               // the text shows what runs, not what was written

#[allow(clippy::too_many_arguments)]                                            // the parts of one run, passed one by one
fn execute_and_materialize<'ctx>(                                               // runs a plan and makes an L table of its rows
  ctx: &'ctx Ctx,                                                               // makes L's values
  conn: &mut Conn<'ctx>,                                                        // L, for the scans and for Ctrl-C
  df_ctx: &SessionContext,                                                      // the planner's session
  rt: &Arc<Runtime>,                                                            // they plan, then run the operators
  logical: Arc<LogicalPlan>,                                                    // shared with the caller
  resolved: &[ResolvedTable<'ctx>],                                             // the tables, by number
  arena: &mut QueryArena<'ctx>,                                                 // takes hold of what is lent
  target_partitions: usize,                                                     // streams beside each other
  qid: u64,                                                                     // for the probes
  guid_cols: &HashSet<String>,                                                  // columns declared UUID, which become guids
  fit: &mut dyn FnMut(write::Rows) -> Result<write::Rows, String>,              // the last change before L sees the rows
  fail: &dyn Fn(ErrorPhase, &str, (u64, u64)) -> String,                        // notes an error
) -> Result<                                                                    // table, rows, columns, times, scans, plan
  (Val<'ctx>, usize, usize, u64, u64, Vec<ScanTelemetry>, String), String> {    // the times: running, then into L
  let t_plan = Instant::now();                                                  // the clock of the rules and the operators
  let kinds: Vec<StorageKind> = resolved.iter().map(|t| t.kind).collect();      // all the pushdown needs to know
  let again = Arc::clone(&logical);                                             // for a second run, which hardly any query needs
  let state = df_ctx.state();                                                   // the worker's copy
  let (phys, phys_txt, cols) = on_worker(rt, conn, async move {                 // the rules recurse, so not on L's stack
    let (_, phys, text, cols) =                                                 // as it will run
      tuned(&state, Arc::unwrap_or_clone(logical), &kinds, target_partitions)   // a copy of the top node: the rest is shared
        .await?;                                                                // or why it cannot run
    Ok((cancellable(phys).map_err(|e| e.to_string())?, text, cols))             // the plan, its text for the report and the answer's columns
  }).map_err(|m| fail(ErrorPhase::Plan, &m, extract_line_col(&m)))?;            // the engine's text may name the place
  let phys = Far::new(phys, rt);                                                // joins nest as deep as the plan, and so does their drop
  let opt_ns = t_plan.elapsed().as_nanos() as u64;                              // rules and operators, without the statement's own plan
  STATS.plan_ns.fetch_add(opt_ns, Relaxed);                                     // the second part of planning

  let mut scan_tel = Vec::new();                                                // one report for each scan
  populate_plan_scans(                                                          // L's part: filter, aggregate, lend the columns
    &phys, ctx, conn, resolved, arena, qid, &mut scan_tel)                      // before any worker needs them
    .map_err(|m| fail(ErrorPhase::Pushdown, &m, (0, 0)))?;                      // L's errors name no place in the text

  probes::fire_plan_done(                                                       // to a tracer: what will run
    qid,                                                                        // which statement
    opt_ns,                                                                     // the time of the rules
    || phys_txt.clone(),                                                        // copied only when a tracer listens
    scan_tel.iter().map(|s| s.filter_count).sum(),                              // filters that L has applied
    scan_tel.iter().map(|s| s.projected_cols).sum(),                            // columns that were read
  );                                                                            // the text is large, so it is a closure

  probes::fire_exec_start(qid, target_partitions);                              // so many streams start
  let t_exec = Instant::now();                                                  // the engine's clock
  let out_schema = Arc::new(Schema::new(                                        // the types that run
    phys.schema().fields().iter().zip(&cols)                                    // beside the columns of the statement
    .map(|(f, c)| f.as_ref().clone().with_metadata(c.metadata().clone()))       // with the notes of the statement
    .collect::<Vec<_>>()));                                                     // in their order
  let (plan, task) = (Arc::clone(&phys), df_ctx.task_ctx());                    // the worker's own references
  let mine = run::number();                                                     // this query, for the look below
  let ran = on_worker(rt, conn, async move {                                    // run it there
    let mut rows = execute_stream(plan, task).map_err(|e| e.to_string())?;      // the answer, as it is made
    let mut all = Vec::new();                                                   // its batches
    while let Some(b) = rows.next().await {                                     // one at a time
      all.push(b.map_err(|e| e.to_string())?);                                  // or the error that ends the query
      if run::over(mine) {                                                      // Ctrl-C or the memory limit: L waits no more
        return Err("the query is over".to_string());                            // nobody reads it
      }                                                                         // a wait here cost a merge of parts a third of its time: its parts then worked in turn
    }                                                                           // a sort that hands on its rows never waits, so it would not stop by itself
    Ok(all)                                                                     // all rows, in batches
  });                                                                           // looked at only after the clean-up
  run::end();                                                                   // with every task of it: a LIMIT or an error can leave some behind
  let rows = df_ctx.state().config().batch_size();                              // in one batch
  if rows > 1 && matches!(&ran, Err(e) if run::long(mine, e)) {                 // a batch had more than 2 GB of symbols: once more
    drop(phys);                                                                 // all that the first run made
    *arena = QueryArena::new();                                                 // and the columns it read
    let state = df_ctx.state();                                                 // the same session
    let conf = state.config().clone().with_batch_size(rows.div_ceil(16));       // 65,536 rows, then 4,096, 256, 16 and 1
    let df_ctx = SessionContext::new_with_state(                                // for this query alone
      SessionStateBuilder::new_from_existing(state).with_config(conf).build()); // with the same tables and functions
    return execute_and_materialize(ctx, conn, &df_ctx, rt, again, resolved,     // a plan, times and a report of its own
      arena, target_partitions, qid, guid_cols, fit, fail);                     // one row with more than 2 GB is an error
  }                                                                             // nearly every query runs once
  let out_batches = ran.map_err(|m| fail(ErrorPhase::Exec, &m, (0, 0)))?;       // tasks are gone, so the arena may be emptied after an error
  let exec_ns = t_exec.elapsed().as_nanos() as u64;                             // until the last batch
  let exec_rows: usize = out_batches.iter().map(|b| b.num_rows()).sum();        // rows of the answer
  let exec_bytes: usize = out_batches.iter().flat_map(|b| b.columns())          // about what L's copy needs
    .map(run::size).sum();                                                      // the rows' own bytes, not whole lent columns
  STATS.exec_ns.fetch_add(exec_ns, Relaxed);                                    // for `.sql.stat`
  probes::fire_exec_done(                                                       // to a tracer: the engine is done
    qid, exec_ns, out_batches.len(), exec_rows, exec_bytes);                    // batches, rows and bytes

  let (out_schema, out_batches) = fit((out_schema, out_batches))                // an INSERT casts to its target here
    .map_err(|m| fail(ErrorPhase::Exec, &m, (0, 0)))?;                          // a value it cannot hold: nothing is stored yet
  let cols_out = out_schema.fields().len();                                     // an INSERT has those of its target
  probes::fire_materialize_start(qid, exec_rows, cols_out);                     // the way back to L begins
  let t_mat = Instant::now();                                                   // the clock of that way
  let (val, rows_out, bytes_written, par_cols) =                                // the table, its size, columns made in parallel
    room(exec_bytes).and_then(|_|                                               // the copy must fit beside the original
      batches_to_l_table_ext(                                                   // the batches become L columns
        ctx, &out_schema, &out_batches, &[], guid_cols, &HashSet::new()))       // keys and order belong to the store
      .map_err(|m| fail(ErrorPhase::Materialize, &m, (0, 0)))?;                 // or why it did not fit
  let mat_ns = t_mat.elapsed().as_nanos() as u64;                               // until the table is whole
  STATS.materialize_ns.fetch_add(mat_ns, Relaxed);                              // all statements together
  STATS.rows_out.fetch_add(rows_out as u64, Relaxed);                           // rows that went into L
  probes::fire_materialize_done(qid, mat_ns, rows_out, bytes_written, par_cols);// its size in bytes, and the parallel columns

  Ok((val, rows_out, cols_out, exec_ns, mat_ns, scan_tel, phys_txt))            // the table and all that is reported
}                                                                               // an empty answer still has all its columns

fn record_simple_ok(                                                            // the report of a statement that ran no plan
  qid: u64,                                                                     // its number
  input: &QueryInput<'_>,                                                       // the call
  parsed: &ParsedSql,                                                           // the statement as it was read
  parse_ns: u64,                                                                // how long that took
  t_total: Instant,                                                             // when it began
  val: &Val<'_>,                                                                // only its length is looked at
) {                                                                             // nothing here can fail
  let total_ns = t_total.elapsed().as_nanos() as u64;                           // all of its time
  let rows = val.info()                                                         // how long the answer is
    .map_or(0, |m| if m.kind == L_ATOM { 0 } else { m.len as usize });          // a name has no rows
  probes::fire_query_done(qid, total_ns, rows, 0, 0);                           // no columns are counted, and no error
  probes::set_last_report(LastQueryReport {                                     // the short form of the report
    qid,                                                                        // as in the probes
    dialect: input.dialect.as_str().to_string(),                                // how it was read
    sql: input.sql.clone(),                                                     // what the caller wrote
    normalized: parsed.normalized.clone(),                                      // what it was understood as
    status: "ok".to_string(),                                                   // it worked
    parse_us: parse_ns as f64 / 1e3,                                            // to read the text
    total_us: total_ns as f64 / 1e3,                                            // from the call to the answer
    rows_out: rows as u64,                                                      // rows of the answer; none for a name
    ..Default::default()                                                        // no plan and no scans
  });                                                                           // the phases that did not run stay 0
}                                                                               // failures of these statements go through record_error

fn exec_create_view<'ctx>(                                                      // CREATE VIEW: checks, then the store
  ctx: &'ctx Ctx,                                                               // for the answer
  conn: &mut Conn<'ctx>,                                                        // to look at the names in use
  name: &str,                                                                   // the view's exact name
  or_replace: bool,                                                             // OR REPLACE was written
  if_not_exists: bool,                                                          // IF NOT EXISTS was written
  query_sql: &str,                                                              // the query as text, which is all that is kept
  reads: &[String],                                                             // the tables in it
  bound: &HashMap<String, ValRef<'ctx>>,                                        // the tables of this call
) -> Result<Val<'ctx>, String> {                                                // a table of one row
  let exists = write::creatable(ctx, conn, bound, name, "view")?;               // may the name be used
  if exists && !or_replace && !if_not_exists {                                  // it is a view already
    return Err(format!("view '{name}' already exists"));                        // and nobody said to replace it
  }                                                                             // go on
  if let Some(t) = reads.iter().find(|t| bound.contains_key(*t)) {              // it is gone when the view is read
    return Err(format!("a view cannot read '{t}', \
      which is a table of this call only"));                                    // so it could never work
  }                                                                             // it reads the workspace
  let keep = exists && !or_replace;                                             // IF NOT EXISTS leaves the old one
  if !keep {                                                                    // a new definition
    let rt = runtime(conn)?;                                                    // for the trial plan below
    let mut defs = views();                                                     // the views as they would be
    defs.insert(name.to_string(), query_sql.to_string());                       // with this one
    register_catalog(                                                           // it must plan, and not read itself
      ctx, conn, &Far::new(new_session(1)?, &rt), &rt,                          // a session for the check alone
      &[name.to_string()], false, &HashMap::new(), &defs, 1)?;                  // no table of the call may take part
  }                                                                             // it can be stored
  let c1 = ctx.array(&[Sym::new(name.as_bytes())], Attr::None)                  // the view's name
    .map_err(|e| e.to_string())?;                                               // L could not make it
  let c2 = ctx.array(                                                           // the word in the answer
    &[Sym::new(if keep { b"exists" as &[u8] } else { b"created" })],            // kept as it was, or stored
    Attr::None).map_err(|e| e.to_string())?;                                    // a column of one row
  let answer = ctx.table(                                                       // before anything changes
    &[(b"view", c1.as_ref()), (b"status", c2.as_ref())], 0)                     // one row, no key
    .map_err(|e| e.to_string())?;                                               // the view is not stored then
  if !keep {                                                                    // the last step
    views_store().write().map_err(|_| "views lock poisoned".to_string())?       // a panic while it was held
      .insert(name.to_string(), query_sql.to_string());                         // replaces an older one of that name
  }                                                                             // the old one stayed
  Ok(answer)                                                                    // stored
}                                                                               // a view that failed the trial leaves no trace

fn handle_sql_explain<'ctx>(                                                    // `.sql.explain` and `.sql.explainTables`
  ctx: &'ctx Ctx, args: &[ValRef<'ctx>]                                         // the same argument as for a query
) -> l::Result<Val<'ctx>> {                                                     // plans, not rows
  plugin_wrap(args, "sql_explain", |arg| {                                      // one argument is expected
    let qid = probes::next_qid();                                               // it has a number like a query
    let input = parse_query_input(ctx, arg, "sql_explain")?;                    // statement, dialect, tables
    probes::fire_query_start(                                                   // a tracer sees it as a query
      qid, &input.sql, input.dialect as i64, 1, input.bound.len());             // 1: it is only explained
    let t = Instant::now();                                                     // until it is explained
    let r = explain(ctx, &input);                                               // the plans, or an error
    probes::fire_query_done(qid, t.elapsed().as_nanos() as u64, 0, 0,           // both ways, without rows
      if r.is_ok() { 0 } else { ErrorPhase::Plan as i64 });                     // every failure counts as one of the plan
    r                                                                           // as it came
  })                                                                            // a bad argument returns before the probes fire
}                                                                               // `.sql.last` still shows the statement before

fn explain<'ctx>(                                                               // plans as a query does, and stops there
  ctx: &'ctx Ctx, input: &QueryInput<'ctx>                                      // the statement and its tables
) -> Result<Val<'ctx>, String> {                                                // a dictionary of plans
  let mut conn = ctx.open(Open::Host)                                           // for table shapes only; no row is read
    .map_err(|e| format!("sql_explain host open: {e}"))?;                       // no plan without the tables' columns
  let rt = &runtime(&mut conn)?;                                                // planning takes the same threads as running
  let parsed = parse(rt, &mut conn, &input.sql, input.dialect)                  // the same limits on depth and length apply
    .map_err(|e| format!(                                                       // with its place in the text
      "sql[parse {}:{}]: {}", e.line, e.col, e.message))?;                      // as a query reports it
  let target_partitions = rt.metrics().num_workers();                           // as a query would have
  let df_ctx = Far::new(new_session(target_partitions)?, rt);                   // thrown away with the scans inside it
  let resolved = register_catalog(                                              // names to tables, as for a query
    ctx, &mut conn, &df_ctx, rt, &parsed.tables,                                // what the statement reads
    parsed.needs_full_catalog, &input.bound, &views(), target_partitions,       // with today's views
  )?;                                                                           // a missing table is an error here too
  let kinds: Vec<StorageKind> = resolved.iter().map(|t| t.kind).collect();      // all the pushdown needs to know
  let (state, text) = (df_ctx.state(), parsed.plan_text().to_string());         // an INSERT is planned as its query
  let dialect = input.dialect;                                                  // whose rules apply
  let (logical_txt, phys_txt, phys) = on_worker(rt, &mut conn, async move {     // plan and print it there
    let logical = state.create_logical_plan(&text).await                        // names resolve against the tables registered above
      .and_then(|p| rewrite::apply(p, dialect))                                 // by the rules of its dialect
      .map_err(|e| e.to_string())?;                                             // such as a column that is unknown
    let (logical, phys, text, _) =                                              // as a query runs it
      tuned(&state, logical, &kinds, target_partitions).await?;                 // rules, pushdown and operators
    let shown = logical.display_indent().to_string();                           // the logical plan as text
    Ok((shown, text, phys))                                                     // the scans are described below, with the tables
  })                                                                            // both plans are printed
  .map_err(|e| format!("sql[plan]: {e}"))?;                                     // name the phase
  let phys = Far::new(phys, rt);                                                // only described, never executed
  let mut scan_descs = Vec::new();                                              // one line for each table read
  describe_plan_scans(&phys, &resolved, &mut scan_descs);                       // what is pushed into L

  let pushed: Vec<String> = scan_descs                                          // a line of text for each table
    .into_iter()                                                                // the descriptions are used up
    .map(|(t, expr, tot, proj, flt)|                                            // name, code, all columns, read ones, filters
      format!("{t} [{proj}/{tot} cols, {flt} filters]: {expr}"))                // such as t [2/9 cols, 1 filters]: ..
    .collect();                                                                 // in the order of the plan
  let rw: Vec<Sym<'_>> = rewrite_names(parsed.rewrites)                         // the ClickHouse forms that were rewritten
    .into_iter().map(|s| Sym::new(s.as_bytes())).collect();                     // their names as symbols
  make_dict(                                                                    // L code can take one entry without reading the rest
    ctx,                                                                        // made in L's memory
    &[                                                                          // name and value
      ("dialect", l_sym(ctx, input.dialect.as_str())?),                         // how the text was read
      ("normalized", l_chars(ctx, &parsed.normalized)?),                        // the PostgreSQL text that was planned
      ("rewrites",                                                              // what was changed on the way
        ctx.array(&rw, Attr::None).map_err(|e| e.to_string())?),                // a symbol vector
      ("pushed", l_char_list(ctx, &pushed)?),                                   // what L does itself
      ("logical_plan", l_chars(ctx, &logical_txt)?),                            // after all rules
      ("physical_plan", l_chars(ctx, &phys_txt)?),                              // the operators that would run
    ],                                                                          // the keys and their order are part of the interface
  )                                                                             // nothing was run
}                                                                               // `.sql.last` still shows the statement before

fn handle_sql_parse<'ctx>(                                                      // `.sql.parse`
  ctx: &'ctx Ctx, args: &[ValRef<'ctx>]                                         // text and dialect
) -> l::Result<Val<'ctx>> {                                                     // bad SQL is an answer here, not an error
  plugin_wrap(args, "sql_parse", |arg| {                                        // takes one argument
    let input = parse_query_input(ctx, arg, "sql_parse")?;                      // the text and its dialect
    let mut conn = ctx.open(Open::Host)                                         // no table is looked at through it
      .map_err(|e| format!("sql_parse host open: {e}"))?;                       // the limits and the workers come from L
    let rt = runtime(&mut conn)?;                                               // deep text needs their stack here as well
    let (ok, norm, tbls, rws, err, line, col) =                                 // the seven entries that differ
      match parse(&rt, &mut conn, &input.sql, input.dialect) {                  // a stop counts as text that failed, without a place
        Ok(p) => (true, p.normalized, p.tables, rewrite_names(p.rewrites),      // it is SQL
          String::new(), 0u64, 0u64),                                           // no error and no place
        Err(e) => (false, String::new(), Vec::new(), Vec::new(),                // it is not
          e.message, e.line, e.col),                                            // what is wrong, and where
      };                                                                        // both give the same entries
    let tsyms: Vec<Sym<'_>> =                                                   // the tables it names
      tbls.iter().map(|s| Sym::new(s.as_bytes())).collect();                    // whether they exist is not asked
    let rsyms: Vec<Sym<'_>> =                                                   // the rewrites
      rws.iter().map(|s| Sym::new(s.as_bytes())).collect();                     // such as `prewhere
    make_dict(                                                                  // the dictionary of the answer
      ctx,                                                                      // it is made in L
      &[                                                                        // in the order they are shown
        ("ok", ctx.atom(Bool::from(ok)).map_err(|e| e.to_string())?),           // whether it is SQL
        ("dialect", l_sym(ctx, input.dialect.as_str())?),                       // the dialect that was asked for
        ("normalized", l_chars(ctx, &norm)?),                                   // as the planner would get it
        ("tables", ctx.array(&tsyms, Attr::None).map_err(|e| e.to_string())?),  // every table and view in the text
        ("rewrites", ctx.array(&rsyms, Attr::None).map_err(|e| e.to_string())?),// ClickHouse forms that were turned into PostgreSQL's
        ("error", l_chars(ctx, &err)?),                                         // empty when it is SQL
        ("line", ctx.atom(line as i64).map_err(|e| e.to_string())?),            // 1 is the first line, 0 means unknown
        ("col", ctx.atom(col as i64).map_err(|e| e.to_string())?),              // the character in that line
      ],                                                                        // always all eight, so callers need no check
    )                                                                           // also when the text is wrong
  })                                                                            // bad text gives 0b, not a signal
}                                                                               // no counter moves: the statement did not run

fn handle_sql_stat<'ctx>(                                                       // `.sql.stat[]`
  ctx: &'ctx Ctx, args: &[ValRef<'ctx>]                                         // the argument is not looked at
) -> l::Result<Val<'ctx>> {                                                     // counter names to numbers
  plugin_wrap(args, "sql_stat", |_| {                                           // L always passes one argument
    let snap = STATS.snapshot();                                                // the counters as they are now
    let keys: Vec<Sym<'_>> =                                                    // their names
      snap.iter().map(|(k, _)| Sym::new(k.as_bytes())).collect();               // such as `queries
    let vals: Vec<i64> = snap.iter().map(|(_, v)| *v).collect();                // their values
    let kv = ctx.array(&keys, Attr::None).map_err(|e| e.to_string())?;          // the names as an L vector
    let vv = ctx.array(&vals, Attr::None).map_err(|e| e.to_string())?;          // the values as longs
    ctx.dict(kv.as_ref(), vv.as_ref()).map_err(|e| e.to_string())               // one dictionary of both
  })                                                                            // the numbers grow until `.sql.reset`
}                                                                               // reading them stops no worker

fn handle_sql_last<'ctx>(                                                       // `.sql.last[]`
  ctx: &'ctx Ctx, args: &[ValRef<'ctx>]                                         // also without a use
) -> l::Result<Val<'ctx>> {                                                     // the report as a dictionary
  plugin_wrap(args, "sql_last", |_| {                                           // L passes (::)
    let r = probes::get_last_report();                                          // a copy of the latest report
    let syms = |xs: &[String]| -> Result<Val<'ctx>, String> {                   // a list of names as symbols
      let v: Vec<Sym<'_>> = xs.iter().map(|s| Sym::new(s.as_bytes())).collect();// borrowed, not copied yet
      ctx.array(&v, Attr::None).map_err(|e| e.to_string())                      // L makes symbols of them
    };                                                                          // an empty list becomes an empty symbol vector
    make_dict(                                                                  // one entry for each part of the report
      ctx,                                                                      // whose memory it is made in
      &[                                                                        // the parts, in the order of the work
        ("qid", ctx.atom(r.qid as i64).map_err(|e| e.to_string())?),            // the number that the probes carry
        ("dialect", l_sym(ctx, &r.dialect)?),                                   // empty before the first statement
        ("sql", l_chars(ctx, &r.sql)?),                                         // the statement as it was written
        ("normalized", l_chars(ctx, &r.normalized)?),                           // the statement as it was planned
        ("status", l_sym(ctx, &r.status)?),                                     // ok, or the phase that failed
        ("error", l_chars(ctx, &r.error)?),                                     // the full message, empty when it worked
        ("line", ctx.atom(r.line as i64).map_err(|e| e.to_string())?),          // the line of the error, 0 when unknown
        ("col", ctx.atom(r.col as i64).map_err(|e| e.to_string())?),            // its place in that line
        ("parse_us", ctx.atom(r.parse_us).map_err(|e| e.to_string())?),         // reading the text
        ("pushdown_us",                                                         // filters and aggregates that L computed
          ctx.atom(r.pushdown_us).map_err(|e| e.to_string())?),                 // the scans of all tables together
        ("bridge_us", ctx.atom(r.bridge_us).map_err(|e| e.to_string())?),       // columns on their way to Arrow
        ("plan_us", ctx.atom(r.plan_us).map_err(|e| e.to_string())?),           // the plan of the text, without the engine's rules
        ("exec_us", ctx.atom(r.exec_us).map_err(|e| e.to_string())?),           // running the operators
        ("materialize_us",                                                      // the rows on their way into L
          ctx.atom(r.materialize_us).map_err(|e| e.to_string())?),              // the last phase
        ("total_us", ctx.atom(r.total_us).map_err(|e| e.to_string())?),         // the whole call, with what no phase counts
        ("rows_in", ctx.atom(r.rows_in as i64).map_err(|e| e.to_string())?),    // rows that left the scans
        ("rows_out", ctx.atom(r.rows_out as i64).map_err(|e| e.to_string())?),  // rows of the answer, or rows that were written
        ("cols_out", ctx.atom(r.cols_out as i64).map_err(|e| e.to_string())?),  // columns of a query's answer
        ("pushed_tables", syms(&r.pushed_tables)?),                             // the tables that were read
        ("pushed_exprs", l_char_list(ctx, &r.pushed_exprs)?),                   // what L ran or lent for each of them
        ("bridge_cols", syms(&r.bridge_cols)?),                                 // every column read, as table.column
        ("bridge_modes", syms(&r.bridge_modes)?),                               // how it came: zero_copy, stored_decode and so on
        ("physical_plan", l_chars(ctx, &r.physical_plan)?),                     // the engine's operators, one on a line
      ],                                                                        // the four lists have one entry per scan or column
    )                                                                           // the dictionary
  })                                                                            // before any statement: blanks and zeros
}                                                                               // an explain or a parse does not appear in it

fn handle_sql_reset<'ctx>(                                                      // `.sql.reset[]`
  ctx: &'ctx Ctx, args: &[ValRef<'ctx>]                                         // nothing to choose
) -> l::Result<Val<'ctx>> {                                                     // always 1b
  plugin_wrap(args, "sql_reset", |_| {                                          // the one argument is ignored
    STATS.reset();                                                              // every counter is 0 again
    probes::clear_last_report();                                                // `.sql.last` is empty
    if let Ok(mut g) = views_store().write() {                                  // the views go too; L's tables stay
      g.clear();                                                                // forget all definitions
    }                                                                           // a lock lost to a panic is passed over
    ctx.atom(Bool::from(true)).map_err(|e| e.to_string())                       // done, as L's 1b
  })                                                                            // the counters are cleared one by one, so this is not one step
}                                                                               // the numbers of statements go on, so probes stay distinct

fn l_sym<'ctx>(ctx: &'ctx Ctx, s: &str) -> Result<Val<'ctx>, String> {          // a text as an L symbol
  ctx.atom(Sym::new(s.as_bytes())).map_err(|e| e.to_string())                   // L keeps it in its symbol table
}                                                                               // for names only: L never frees a symbol

fn l_chars<'ctx>(ctx: &'ctx Ctx, s: &str) -> Result<Val<'ctx>, String> {        // a text as an L string
  let cs: Vec<Char> = s.bytes().map(Char).collect();                            // byte for byte
  ctx.array(&cs, Attr::None).map_err(|e| e.to_string())                         // a char vector, also for one letter
}                                                                               // no check for zero bytes: L strings may hold them

fn l_char_list<'ctx>(                                                           // a list of strings
  ctx: &'ctx Ctx, items: &[String]                                              // each may have its own length
) -> Result<Val<'ctx>, String> {                                                // an L list
  let mut vals = Vec::with_capacity(items.len());                               // one L value for each text
  for s in items {                                                              // in their order
    vals.push(l_chars(ctx, s)?);                                                // as a char vector
  }                                                                             // next text
  let refs: Vec<ValRef<'_>> = vals.iter().map(Val::as_ref).collect();           // the list takes borrowed handles
  ctx.list(&refs).map_err(|e| e.to_string())                                    // L holds the strings from here on
}                                                                               // `vals` may go: L counts its own references

fn make_dict<'ctx>(                                                             // names and values as an L dictionary
  ctx: &'ctx Ctx, entries: &[(&str, Val<'ctx>)]                                 // the values may be of any type
) -> Result<Val<'ctx>, String> {                                                // or L's reason
  let keys: Vec<Sym<'_>> =                                                      // L keys a dictionary by symbols
    entries.iter().map(|(k, _)| Sym::new(k.as_bytes())).collect();              // as symbols
  let vrefs: Vec<ValRef<'_>> =                                                  // the values
    entries.iter().map(|(_, v)| v.as_ref()).collect();                          // borrowed for the list
  let kv = ctx.array(&keys, Attr::None).map_err(|e| e.to_string())?;            // a symbol vector for the keys
  let vv = ctx.list(&vrefs).map_err(|e| e.to_string())?;                        // a general list, for the types differ
  ctx.dict(kv.as_ref(), vv.as_ref()).map_err(|e| e.to_string())                 // the two side by side
}                                                                               // keys are ours, so they are never doubled
