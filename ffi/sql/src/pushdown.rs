//! Native L predicate, projection, and single-table aggregate pushdown compiler.
//!
//! Translates DataFusion filters and `GROUP BY` + `FILTER` aggregates into
//! 2-argument L lambdas `{[lTbl;lArg] ?[lTbl; where; by; columns]}`: parse trees
//! name a column by its symbol, so any column name works, and preserve compute-
//! on-compressed filtering, L's `tiba` SIMD group-by fusion, and strict ANSI
//! SQL 3-valued `NULL` semantics.

use crate::bridge::{day, narrow, stamp, DAY2000, DAY_NS};                       // the bridge's own conversions
use arrow::datatypes::{DataType, TimeUnit};                                     // the types of columns and casts
use datafusion::common::ScalarValue;                                            // the constants of a filter
use datafusion::logical_expr::expr::AggregateFunction;                          // a call such as sum(x)
use datafusion::logical_expr::{                                                 // the parts of a filter
  expr::InList, Between, BinaryExpr, Expr, Operator,                            // IN, BETWEEN and the operators
  TableProviderFilterPushDown};                                                 // the answer whether a table applies a filter itself
use l::sys::*;                                                                  // L's type numbers
use l::{Attr, Bool, Ctx, Date, Second, Sym, Time, Timespan, Timestamp, Val};    // L's value types
use std::collections::{HashMap, HashSet};                                       // columns by name, and names seen

#[derive(Clone, Debug)]                                                         // copied into each plan that reads the table
pub struct ColInfo {                                                            // what is known of one column of an L table
  pub name: String,                                                             // its exact name in L
  pub l_kind: u32,                                                              // how L holds it: a list has L_LIST
  pub l_type: u32,                                                              // the type of its values
  pub elem_l_type: Option<u32>,                                                 // the type inside, when each row holds a list
  pub l_char: u8,                                                               // the letter that L's own meta shows for it
  pub no_nulls: bool,                                                           // L has marked it as free of nulls
  pub is_key: bool,                                                             // one of the table's key columns
  pub attr: u8,                                                                 // L's attribute, such as sorted or grouped
  pub stored: bool,                                                             // L holds it compressed
}                                                                               // names and types only: no value is read to fill this in

#[derive(Clone, Debug)]                                                         // a plan that is copied takes its constants along
pub enum PushLiteral {                                                          // a constant of the SQL text, in the L type it is compared as
  Bool(bool),                                                                   // true or false
  Byte(u8),                                                                     // one byte, without a sign
  I16(i16),                                                                     // a smallint
  I32(i32),                                                                     // an integer
  I64(i64),                                                                     // a bigint
  F64(f64),                                                                     // a double; also what a real is compared with
  Sym(String),                                                                  // the text of a symbol, or the name of a column
  Date(i32),                                                                    // days since 2000-01-01
  Timestamp(i64),                                                               // nanoseconds since 2000-01-01
  Second(i32),                                                                  // seconds since midnight
  Time(i32),                                                                    // milliseconds since midnight
  Timespan(i64),                                                                // a length in nanoseconds
  SymList(Vec<String>),                                                         // the texts of an IN list
  I64List(Vec<i64>),                                                            // the bigints of an IN list
  I32List(Vec<i32>),                                                            // the integers of an IN list
  DateList(Vec<i32>),                                                           // the days of an IN list
}                                                                               // a type that is not here is never pushed

impl PushLiteral {                                                              // from a constant to a value of L
  pub fn to_l_val<'ctx>(&self, ctx: &'ctx Ctx) -> Result<Val<'ctx>, String> {   // made for each run of the query
    let res = match self {                                                      // one L value for each constant
      Self::Bool(b) => ctx.atom(Bool::from(*b)),                                // L's boolean
      Self::Byte(b) => ctx.atom(*b),                                            // L's byte
      Self::I16(v) => ctx.atom(*v),                                             // L's short
      Self::I32(v) => ctx.atom(*v),                                             // L's int
      Self::I64(v) => ctx.atom(*v),                                             // L's long
      Self::F64(v) => ctx.atom(*v),                                             // L's float
      Self::Sym(s) => ctx.atom(Sym::new(s.as_bytes())),                         // a symbol, from the bytes of its text
      Self::Date(d) => ctx.atom(Date(*d)),                                      // L's date
      Self::Timestamp(t) => ctx.atom(Timestamp(*t)),                            // L's timestamp
      Self::Second(s) => ctx.atom(Second(*s)),                                  // L's second
      Self::Time(t) => ctx.atom(Time(*t)),                                      // L's time
      Self::Timespan(n) => ctx.atom(Timespan(*n)),                              // L's timespan
      Self::SymList(xs) => {                                                    // several texts make a symbol vector
        let syms: Vec<Sym<'_>> = xs                                             // borrowed from the texts
          .iter()                                                               // in the order of the IN list
          .map(|s| Sym::new(s.as_bytes()))                                      // the bytes as they are
          .collect();                                                           // ready to be handed over at once
        ctx.array(&syms, Attr::None)                                            // it promises no order, for the user wrote it
      }                                                                         // an IN list of names filters by enumeration
      Self::I64List(xs) => ctx.array(xs, Attr::None),                           // a long vector
      Self::I32List(xs) => ctx.array(xs, Attr::None),                           // an int vector
      Self::DateList(xs) => {                                                   // several days make a date vector
        let ds: Vec<Date> = xs.iter().map(|&d| Date(d)).collect();              // marked as dates, not as plain integers
        ctx.array(&ds, Attr::None)                                              // a vector that promises no order either
      }                                                                         // days need no epoch shift here, it was made before
    };                                                                          // each arm makes one L value, an atom or a vector
    res.map_err(|e| format!("pushdown literal: {e}"))                           // why L could not make the value
  }                                                                             // the caller passes it as one item of `lArg`
}                                                                               // a value is made afresh for each run and lives as long as its Ctx

#[derive(Clone, Debug)]                                                         // can be copied and printed
pub struct CompiledPushdown {                                                   // the filters of a scan, ready for L
  pub where_clauses: Vec<String>,                                               // one parse tree for each filter, as L text
  pub literals: Vec<PushLiteral>,                                               // what the trees name as `lArg 0`, `lArg 1` ...
}                                                                               // a tree and its literals travel together: the numbers must match

#[derive(Clone, Debug)]                                                         // one for each aggregate of the query
pub struct AggColSpec {                                                         // where the answer of an aggregate stands in L's result
  pub l_alias: String,                                                          // the column that holds it
  pub safe_count_alias: Option<String>,                                         // the column with its count of values: 0 makes it NULL
  pub fast_count_alias: Option<String>,                                         // the same in the query for columns without a null
}                                                                               // the engine reads the answer from these columns, not from L's order

#[derive(Clone, Debug)]                                                         // kept in the plan node that stands for the GROUP BY
pub struct CompiledAggPushdown {                                                // a whole aggregate query, ready for L
  pub where_clauses: Vec<String>,                                               // the WHERE, one tree for each term
  pub literals: Vec<PushLiteral>,                                               // the constants of all its trees
  pub group_aliases: Vec<String>,                                               // the result columns that hold the group keys
  pub agg_specs: Vec<AggColSpec>,                                               // where each aggregate is found
  pub lambda_src: String,                                                       // the lambda that L runs
  pub used_cols: usize,                                                         // columns in its keys and aggregates, not those of the WHERE
}                                                                               // it owns its text, so the plan node can be copied freely

pub fn classify_filters(                                                        // the planner asks this before it plans a scan
  cols: &HashMap<String, ColInfo>,                                              // the columns of the table
  filters: &[&Expr],                                                            // the terms of the WHERE
) -> Vec<TableProviderFilterPushDown> {                                         // one answer for each term
  filters                                                                       // every filter
    .iter()                                                                     // in the planner's order
    .map(|expr| {                                                               // is judged by itself
      let mut tmp = Vec::new();                                                 // the constants are not needed yet
      if compile_expr(expr, cols, &mut tmp).is_some() {                         // L gives the answer SQL wants
        TableProviderFilterPushDown::Exact                                      // so L alone applies it
      } else {                                                                  // L cannot, or not with SQL's meaning
        TableProviderFilterPushDown::Unsupported                                // the engine applies it to the rows of the scan
      }                                                                         // the planner keeps a filter node above the scan
    })                                                                          // a term that fails does not spoil the others
    .collect()                                                                  // as many answers as filters
}                                                                               // `tmp` is thrown away: the scan compiles again

pub fn compile_filters(                                                         // when the scan is planned
  cols: &HashMap<String, ColInfo>,                                              // the columns of the table to scan
  filters: &[Expr]                                                              // the terms that were accepted above
) -> CompiledPushdown {                                                         // their trees and constants
  let (mut where_clauses, mut literals) = (Vec::new(), Vec::new());             // the trees and the constants they name
  for expr in filters {                                                         // the terms are joined by AND
    let snap = literals.len();                                                  // how many constants there were before this term
    if let Some(c) = compile_expr(expr, cols, &mut literals) {                  // it still compiles
      where_clauses.push(c);                                                    // L applies the terms in this order
    } else {                                                                    // the optimizer rewrote it into something else
      literals.truncate(snap);                                                  // its constants go; the caller sees that a term is missing
    }                                                                           // one tree and its constants, or neither
  }                                                                             // AND lets the rest apply without this one
  CompiledPushdown { where_clauses, literals }                                  // fewer trees than filters tell the caller of a failure
}                                                                               // the scan hands both to `build_pushdown_lambda`

/// The scan `{[lTbl;lArg] ...}` of `names` (none: the row count) under `clauses`, and its arguments.
pub fn build_pushdown_lambda(                                                   // for a scan that needs a select
  names: &[String],                                                             // the projected columns, spelled as in L
  clauses: &[String],                                                           // the compiled filters
  lits: &[PushLiteral],                                                         // the filters' arguments
  is_keyed: bool,                                                               // a keyed table is unkeyed first
  is_partitioned: bool,                                                         // L takes no row limit on a partitioned table
  limit: Option<usize>,                                                         // rows the query needs at most
) -> (String, Vec<PushLiteral>) {                                               // the text, and the arguments with any column names added
  let mut lits = lits.to_vec();                                                 // names that are no plain word join the arguments
  let src = if is_keyed { "0!lTbl" } else { "lTbl" };                           // the table to select from
  let wh = list_q(clauses);                                                     // the where list
  if names.is_empty() {                                                         // no column is read
    return (format!("{{[lTbl;lArg] ?[{src};{wh};();(count;`i)]}}"), lits);      // so the count is the answer
  }                                                                             // with a column, rows are counted by the engine
  let cols: Vec<String> = names.iter().map(|c| name_q(c, &mut lits)).collect(); // each column's symbol
  let sel = if names.iter().any(|c| c == "i") {                                 // `i in a select is the row number
    "()".to_string()                                                            // so a column of that name comes only with all the others
  } else {                                                                      // no name stands in the way
    dict_q(&cols, &cols)                                                        // just the columns the query reads
  };                                                                            // names and trees are the same here
  let body = match limit.filter(|&n| n > 0 && n <= i32::MAX as usize) {         // a count L can take
    Some(n) if is_partitioned => format!(                                       // go through the parts until there are n rows
      "{n} sublist {{[t;c;a;n;r;d] $[n<=count r;r;\
        r,?[t;(enlist(=;.Q.pf;d)),c;0b;a]]}}\
        [{src};{wh};{sel};{n}]/[();.Q.pv]"                                      // each part adds its rows
    ),                                                                          // `sublist` cuts what the last part gave too much
    Some(n) => format!("?[{src};{wh};0b;{sel};{n}]"),                           // L stops after n rows
    None => format!("?[{src};{wh};0b;{sel}]"),                                  // every row that passes
  };                                                                            // no order is promised, so any n rows will do
  (format!("{{[lTbl;lArg] {body}}}"), lits)                                     // the lambda and its arguments
}                                                                               // the text depends on names only, never on values

/// The text naming a column in a parse tree: `` `px ``, or an argument when the name is no plain word.
fn name_q(name: &str, lits: &mut Vec<PushLiteral>) -> String {                  // a name may hold any character
  let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())               // a letter first
    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');             // then letters, digits, underscores
  if plain {                                                                    // the usual name
    format!("`{name}")                                                          // is written as a symbol
  } else {                                                                      // such as a name with a space or a dot
    format!("(lArg {})", push_lit(lits, PushLiteral::Sym(name.to_string())))    // no text needs escaping
  }                                                                             // either text can stand where a tree names a column
}                                                                               // dictionary keys may be spelled this way too

/// The text of a literal in a parse tree: symbols are enlisted, for a bare symbol is a column.
fn lit_q(lits: &mut Vec<PushLiteral>, lit: PushLiteral) -> String {             // lits: the arguments so far
  let sym = matches!(lit, PushLiteral::Sym(_) | PushLiteral::SymList(_));       // one symbol or a list of them
  format!("({}lArg {})", if sym { "enlist " } else { "" }, push_lit(lits, lit)) // the argument by its number
}                                                                               // constants never appear in the text itself

/// The text of a list: an L list of one item needs `enlist`.
fn list_q(items: &[String]) -> String {                                         // a parse tree in L is made of such lists
  match items {                                                                 // by length
    [x] => format!("enlist {x}"),                                               // one item
    xs if xs.len() <= 32 => format!("({})", xs.join(";")),                      // none or several
    xs => {                                                                     // a function of L holds about a hundred values at once
      let parts: Vec<String> = xs.chunks(32).map(|c| own(&list_q(c))).collect();// so each part has its function
      format!("(raze {})", list_q(&parts))                                      // and the parts are joined
    }                                                                           // parts of parts, if there are over a thousand
  }                                                                             // none gives (), which L takes as no condition
}                                                                               // q may be a condition, a name or a tree

/// The same value from a function of its own: L bounds the size of one function, not how many there are.
fn own(q: &str) -> String {                                                     // q: the text of a tree or a list
  format!("({{[lArg] {q}}} lArg)")                                              // all a tree refers to is the arguments
}                                                                               // the braces also hide its depth from `bounded`

/// A tree as it is, or in a function of its own once it is long or deep: each level holds values until it is built.
fn bounded(q: String) -> String {                                               // q: the text of a tree
  let (mut braces, mut depth, mut deepest, mut size) = (0, 0, 0, 0);            // text inside a function counts there, not here
  for b in q.bytes() {                                                          // one pass
    braces += i32::from(b == b'{') - i32::from(b == b'}');                      // which function the byte belongs to
    if braces == 0 {                                                            // this one
      depth += i32::from(b == b'(') - i32::from(b == b')');                     // lists not yet closed
      deepest = deepest.max(depth);                                             // the most at once
      size += 1;                                                                // and the length
    }                                                                           // bytes inside inner functions cost nothing here
  }                                                                             // text constants are in `lArg`, so no bracket is inside a string
  if size > 2048 || deepest > 16 { own(&q) } else { q }                         // half of what L allows, for the list around it
}                                                                               // AND and OR chains are the ones that grow

/// The text of the dictionary from `names` to `trees` that a select takes for its columns.
fn dict_q(names: &[String], trees: &[String]) -> String {                       // one tree for each name
  format!("({})!{}", list_q(names), list_q(trees))                              // both sides are lists
}                                                                               // L evaluates the trees in the order of the names

/// The tree counting the rows that pass `filter_q` and where `expr_q` is not null.
fn nn_count_q(filter_q: Option<&str>, no_nulls: bool, expr_q: &str) -> String { // L text; its sum of booleans is cast to a long
  match (filter_q, no_nulls) {                                                  // a filter or none, and whether the null test is needed
    (None, true) => "(count;`i)".to_string(),                                   // every row
    (None, false) => format!("($;\"j\";(sum;(not;(null;{expr_q}))))"),          // the rows with a value
    (Some(m), true) => format!("($;\"j\";(sum;{m}))"),                          // the rows that pass
    (Some(m), false) =>                                                         // both are asked
      format!("($;\"j\";(sum;(&;{m};(not;(null;{expr_q})))))"),                 // the rows that pass and have a value
  }                                                                             // a sum of booleans is an int in L, hence the cast
}                                                                               // equal inputs give equal text, which `dedup_count_col` needs

/// Whether SQL sees no null in the column: L marks it so, or its type has none.
fn never_null(ci: &ColInfo) -> bool {                                           // true: no null test is needed
  ci.no_nulls || matches!(ci.l_type, L_BOOL | L_BYTE | L_CHAR)                  // a blank char is text, not null
}                                                                               // only then may the fast form be the only one

/// Compile a single-table `GROUP BY` + aggregate + `WHERE` plan into `{[lTbl;lArg] ...}`.
pub fn compile_agg_pushdown(                                                    // for a table that L scans and groups in one query
  cols: &HashMap<String, ColInfo>,                                              // the columns to look names up in
  filters: &[Expr],                                                             // the terms of the WHERE
  group_expr: &[Expr],                                                          // the keys of the GROUP BY
  aggr_expr: &[Expr],                                                           // the aggregates of the select list and HAVING
  is_keyed: bool,                                                               // the table has key columns, so it is read through 0!
  is_in_memory: bool,                                                           // an unkeyed table in memory, whose nulls can be looked for first
) -> Option<CompiledAggPushdown> {                                              // none: the engine does the grouping
  if group_expr.is_empty() && aggr_expr.is_empty() {                            // nothing to group by and nothing to compute
    return None;                                                                // so there is no query for L
  }                                                                             // at least one of the two
  let mut literals = Vec::new();                                                // the constants of every tree below
  let mut where_clauses = Vec::with_capacity(filters.len());                    // one tree for each term
  for f in filters {                                                            // all of them must compile
    where_clauses.push(compile_expr(f, cols, &mut literals)?);                  // or the engine would have to filter before it groups
  }                                                                             // a single failure has left the function by now

  let ungrouped = group_expr.is_empty();                                        // one answer row, also over an empty table
  let mut used_cols: HashSet<String> = HashSet::new();                          // the columns of its keys and aggregates, for the report
  let mut null_checks: Vec<String> = Vec::new();                                // the columns that may hold a null
  let mut null_seen: HashSet<String> = HashSet::new();                          // those already in that list
  let mut track_null = |ci: &ColInfo| {                                         // called for each column whose nulls would matter
    if !never_null(ci) && null_seen.insert(ci.name.clone()) {                   // each nullable column once
      null_checks.push(ci.name.clone());                                        // to be looked at just before the query runs
    }                                                                           // it has none, or is in the list
  };                                                                            // lists of nulls are never looked at: such columns fail below

  let (mut group_aliases, mut group_items) = (                                  // the keys: their result names and their trees
    Vec::with_capacity(group_expr.len()),                                       // g0, g1 ...
    Vec::with_capacity(group_expr.len()));                                      // the columns
  for (gi, gexpr) in group_expr.iter().enumerate() {                            // each key
    let ci = extract_bare_col(gexpr, cols)?;                                    // only a plain column; an expression stays with the engine
    if !supports_group_key(ci) {                                                // a type L cannot group as SQL does
      return None;                                                              // the engine groups by it
    }                                                                           // a key that both see alike
    used_cols.insert(ci.name.clone());                                          // the key is read
    let alias = format!("g{gi}");                                               // its place in the answer: g0, g1 ...
    group_items.push(name_q(&ci.name, &mut literals));                          // the key's tree is the column
    group_aliases.push(alias);                                                  // where the caller finds it
  }                                                                             // `by` is made of both lists

  let n = aggr_expr.len();                                                      // how many aggregates
  let mut checks: Vec<(String, String, [String; 2], String)> = Vec::new();      // sums that must not wrap: result, mean, the count with and without nulls, and the column for an error
  let (mut safe_aggs, mut fast_aggs) = (                                        // name and tree of each: safe allows for nulls, fast has none
    Vec::with_capacity(n),                                                      // for columns that may hold a null
    Vec::with_capacity(n));                                                     // for columns that were looked at and have none
  let (mut safe_reqs, mut fast_reqs) = (                                        // the tree of the count that decides whether the answer is NULL
    Vec::with_capacity(n),                                                      // none: the answer is right as it is
    Vec::with_capacity(n));                                                     // the same for the fast form

  for (ai, aexpr) in aggr_expr.iter().enumerate() {                             // each aggregate
    let Expr::AggregateFunction(AggregateFunction { func, params }) =           // the function and its arguments
      strip_alias(aexpr) else {                                                 // its name in the answer does not matter
      return None;                                                              // something else, such as an expression over aggregates
    };                                                                          // a plain call
    if !params.order_by.is_empty() || params.null_treatment.is_some() {         // an ordered or null-treated call stays upstream
      return None;                                                              // the engine computes it
    }                                                                           // neither is asked for
    let fname = func.name().to_ascii_lowercase();                               // the names below are in lower case
    let filter_q = match &params.filter {                                       // FILTER (WHERE ...), or the -If of ClickHouse
      Some(fe) => Some(compile_expr(fe, cols, &mut literals)?),                 // it has to compile like a WHERE
      None => None,                                                             // every row counts
    };                                                                          // without a filter every row counts
    let f_opt = filter_q.as_deref();                                            // lent to the trees below
    let alias = format!("a{ai}");                                               // its column in the answer

    let (sq, fq, s_req, f_req):                                                 // the safe tree, the fast tree, and the counts that make them NULL
      (String, String, Option<String>, Option<String>) =                        // no count: never NULL, or L gives the null itself
      match fname.as_str() {                                                    // by the name of the function
      "count" | "uniq" | "uniqexact"                                            // the distinct counts of both dialects
        if params.args.len() == 1                                               // of one column
          && (params.distinct || fname != "count") => {                         // count(x) without DISTINCT is below
        let ci = extract_col(&params.args[0], cols)?;                           // also under a cast that keeps distinct values distinct
        if !supports_group_key(ci) { return None; }                             // distinct has the same types as a group key
        used_cols.insert(ci.name.clone());                                      // its values are read
        track_null(ci);                                                         // a null is not counted
        let (s, f) = compile_count_distinct(                                    // with and without a null test
          &name_q(&ci.name, &mut literals),                                     // the column
          never_null(ci),                                                       // the two are the same when it has none
          f_opt);                                                               // only the rows that pass count
        (s, f, None, None)                                                      // a count is never NULL
      }                                                                         // distinct text and numbers go the same way
      "count" if params.distinct => return None,                                // several columns at once stay outside L
      "count" if is_count_star_args(&params.args) => {                          // count(*) and count(1)
        let q = nn_count_q(f_opt, true, "");                                    // the rows, or those that pass the filter
        (q.clone(), q, None, None)                                              // nulls play no part, so both forms are the same
      }                                                                         // no column has to be read for it
      "count" if params.args.len() == 1 => {                                    // count(x)
        let (eq, nn) = if let Some(ci) = extract_col(&params.args[0], cols) {   // a column first
          if ci.l_kind == L_LIST { return None; }                               // null tests the items inside a list, not the list itself
          used_cols.insert(ci.name.clone());                                    // its nulls are read, if it can have any
          track_null(ci);                                                       // a null row is not counted
          (name_q(&ci.name, &mut literals), never_null(ci))                     // the column and whether a null test is needed
        } else {                                                                // or an expression over columns
          let ne = compile_num_arg(&params.args[0], cols, &mut literals)?;      // count(x+1) is null where x is
          for c in &ne.cols {                                                   // each column in it
            used_cols.insert(c.clone());                                        // is read
            if let Some(ci) = cols.get(c) { track_null(ci); }                   // a null in any of them makes the result null
          }                                                                     // the two forms then differ, so L may choose
          (ne.q, ne.no_nulls)                                                   // its tree, and whether it can be null
        };                                                                      // either way it has a value for every row
        (nn_count_q(f_opt, nn, &eq), nn_count_q(f_opt, true, &eq), None, None)  // safe leaves the nulls out, fast counts every row
      }                                                                         // both are longs, as SQL wants
      "sum" if !params.distinct && params.args.len() == 1 => {                  // the plain sum
        let ne = compile_num_arg(&params.args[0], cols, &mut literals)?;        // an integer column, a float one, or arithmetic of floats
        for c in &ne.cols {                                                     // each column of the argument
          used_cols.insert(c.clone());                                          // the query reads it
          if let Some(ci) = cols.get(c) { track_null(ci); }                     // a null adds nothing, but a sum of nulls only is NULL
        }                                                                       // whether a null occurs decides between the forms
        let q = match f_opt {                                                   // the tree of the sum
          None => format!("(sum;{})",                                           // over every row
            if ne.l_type == L_F32 { cast_q("f", &ne.q) }                        // reals add up as floats
            else { ne.q.clone() }),                                             // the others as they are
          Some(m) => {                                                          // over the rows that pass
            let (vc, z) = if ne.is_float {                                      // both branches of the choice need one type
              (if ne.l_type == L_F64 { ne.q.clone() }                           // a float already
                else { cast_q("f", &ne.q) }, "0f")                              // the value as a float
            } else {                                                            // a byte, short, int or long
              (if ne.l_type == L_I64 { ne.q.clone() }                           // a long already
                else { cast_q("j", &ne.q) }, "0j")                              // the value as a long
            };                                                                  // vc and z are of one type now, so the choice gives a plain vector
            format!("(sum;(?;{m};{vc};{z}))")                                   // zero where the filter fails
          }                                                                     // `0f` and `0j` match the type of the branch
        };                                                                      // the overflow check below reads the same argument
        if ne.l_type == L_I64 && crate::udfs::is_checked(func) {                // PostgreSQL's sum of bigints: past 64 bits it is an error
          let mean = f_opt.map_or_else(                                         // L's mean of longs does not wrap
            || format!("(avg;{})", ne.q),                                       // of every row
            |m| format!("(avg;(?;{m};{};0n))", cast_q("f", &ne.q)));            // of the rows that pass: avg skips the nulls
          checks.push((alias.clone(), mean,                                     // mean times count is the sum, nearly
            [nn_count_q(f_opt, ne.no_nulls, &ne.q),                             // the values that were added
              nn_count_q(f_opt, true, &ne.q)],                                  // the same when there is no null
            ne.cols.first().map_or(String::new(),                               // which column to name in the error
              |c| format!(": column {c}")                                       // the end of its text
                .replace('\\', "\\\\").replace('"', "\\\""))));                 // it will stand in a string of L
        }                                                                       // ClickHouse's sum may wrap; narrower columns stay below 64 bits
        let sc = (ungrouped || !ne.no_nulls || f_opt.is_some())                 // a sum of no values is NULL in SQL, 0 in L
          .then(|| nn_count_q(f_opt, ne.no_nulls, &ne.q));                      // so count the values
        let fc = (ungrouped || f_opt.is_some())                                 // without nulls only a missing row can cause that
          .then(|| nn_count_q(f_opt, true, &ne.q));                             // so count the rows
        (q.clone(), q, sc, fc)                                                  // the same sum in both forms, but another count
      }                                                                         // four counts are compared as text, so most fall together
      "avg" if !params.distinct && params.args.len() == 1 => {                  // the mean
        let ne = compile_num_arg(&params.args[0], cols, &mut literals)?;        // a decimal or a text argument stays outside
        for c in &ne.cols { used_cols.insert(c.clone()); }                      // what it reads; its nulls need no look
        let q = match f_opt {                                                   // the tree of the mean
          None => format!("(avg;{})", ne.q),                                    // avg skips nulls
          Some(m) => {                                                          // of the rows that pass
            let v = if ne.l_type == L_F64 { ne.q } else { cast_q("f", &ne.q) }; // both branches are floats
            format!("(avg;(?;{m};{v};0n))")                                     // null where the filter fails
          }                                                                     // avg passes over 0n, so only chosen rows count
        };                                                                      // a mean needs no overflow check: L adds floats
        (q.clone(), q, None, None)                                              // L's mean of no values is null already
      }                                                                         // one form does for both
      "min" | "max" if !params.distinct && params.args.len() == 1 => {          // the smallest and the largest value
        let ci = extract_bare_col(&params.args[0], cols)?;                      // a plain column only
        if !supports_order_cmp(ci) || (f_opt.is_some() && ci.l_type == L_BYTE) {// a byte has no null to stand for a filtered row
          return None;                                                          // the engine finds it
        }                                                                       // a type that L orders as SQL does
        used_cols.insert(ci.name.clone());                                      // the values compared
        track_null(ci);                                                         // the extremes of nulls only are NULL
        let (nn, c) = (never_null(ci), name_q(&ci.name, &mut literals));        // whether a null test is needed, and the column
        let q = match f_opt {                                                   // the tree of the extreme
          None => format!("({fname};{c})"),                                     // over every row
          Some(m) => format!("({fname};(?;{m};{c};{}))",                        // over the rows that pass
            l_null_atom_q(ci.l_type)?),                                         // null where the filter fails
        };                                                                      // its type is that of the column
        let sc = (ungrouped || !nn || f_opt.is_some())                          // when there may be no value at all
          .then(|| nn_count_q(f_opt, nn, &c));                                  // no counted row means null
        let fc = (ungrouped || f_opt.is_some())                                 // when there may be no row at all
          .then(|| nn_count_q(f_opt, true, &c));                                // the same without a null test
        (q.clone(), q, sc, fc)                                                  // one tree, two counts
      }                                                                         // text and booleans never get here
      "argmin" | "argmax"                                                       // the value beside the smallest or largest key
        if !params.distinct && f_opt.is_none()                                  // a filtered one stays with the engine
          && params.args.len() == 2 => {                                        // the value, then the key
        let (vci, kci) = (extract_bare_col(&params.args[0], cols)?,             // the column of the value
          extract_bare_col(&params.args[1], cols)?);                            // and that of the key
        if !supports_group_key(vci) || !supports_order_cmp(kci) {               // a value L can carry, a key it can order
          return None;                                                          // the engine looks for it
        }                                                                       // both types will do
        used_cols.insert(vci.name.clone());                                     // the value is read
        used_cols.insert(kci.name.clone());                                     // so is the key
        track_null(vci);                                                        // a row without a value is left out
        track_null(kci);                                                        // and so is one without a key
        let ext = if fname == "argmin" { "min" } else { "max" };                // which end of the keys
        let (v, k) = (name_q(&vci.name, &mut literals),                         // the value
          name_q(&kci.name, &mut literals));                                    // and the key
        let at = |k: &str| format!("(@;{v};(?;{k};({ext};{k})))");              // the value at the first extreme key
        let (vnn, knn) = (never_null(vci), never_null(kci));                    // whether a null test is needed
        let keys = if vnn { k.clone() } else {                                  // every row has a value, or some may not
          format!("(?;(null;{v});{};{k})", l_null_atom_q(kci.l_type)?) };       // a row without a value does not take part, whatever its key
        let sc = (ungrouped || !vnn || !knn)                                    // when no row may be left
          .then(|| nn_count_q(None, vnn && knn, &keys));                        // no key means null
        let fc = ungrouped.then(|| nn_count_q(None, true, ""));                 // the row count
        (at(&keys), at(&k), sc, fc)                                             // with and without the null test
      }                                                                         // a tie gives the first row; SQL leaves it open
      _ => return None,                                                         // any other aggregate is the engine's
    };                                                                          // the four parts always belong to one aggregate
    safe_aggs.push((alias.clone(), sq));                                        // the form for columns with nulls
    fast_aggs.push((alias, fq));                                                // and the one without
    safe_reqs.push(s_req);                                                      // the count that belongs to the first
    fast_reqs.push(f_req);                                                      // and to the second
  }                                                                             // four lists of equal length

  let (mut safe_comps, mut fast_comps) = (Vec::new(), Vec::new());              // helper columns: the counts, and what the overflow check needs
  let can_fast = is_in_memory && !null_checks.is_empty();                       // a second form only in memory, where a column may hold nulls
  let agg_specs: Vec<AggColSpec> = (0..n)                                       // where the caller finds each answer
    .map(|i| AggColSpec {                                                       // the i-th aggregate
      l_alias: safe_aggs[i].0.clone(),                                          // the same name in both forms
      safe_count_alias: safe_reqs[i].as_deref()                                 // the count, if it needs one
        .map(|r| dedup_count_col(r, &safe_aggs, &mut safe_comps, "n")),         // n0, n1 ... or a column that is there
      fast_count_alias: can_fast                                                // only where there is a fast form
        .then(|| fast_reqs[i].as_deref()                                        // its own count, if it needs one
          .map(|r| dedup_count_col(r, &fast_aggs, &mut fast_comps, "fn")))      // named apart from those of the safe form
        .flatten(),                                                             // no fast form and no count are both none
    })                                                                          // names only: the select is built further down
    .collect();                                                                 // in the order of the select list

  let checked = |aggs: &[(String, String)],                                     // a function put before the query, which refuses a wrapped sum
    comps: &mut Vec<(String, String)>, fast: usize| -> String {                 // helper columns to add to, and 1 for the fast form
    if checks.is_empty() { return String::new(); }                              // nothing to call
    let mut parts: [Vec<String>; 4] = Default::default();                       // the sums, their means, their counts, and what the error adds
    for (a, mean, count, col) in &checks {                                      // one for each checked sum
      parts[0].push(format!("`{a}"));                                           // the sum
      parts[1].push(format!("`{}", dedup_count_col(mean, aggs, comps, "v")));   // a helper column
      parts[2].push(format!("`{}",                                              // the column that counts its values
        dedup_count_col(&count[fast], aggs, comps, "w")));                      // often there already
      parts[3].push(format!("\"{col}\""));                                      // the column's name
    }                                                                           // four lists beside each other, as `'` in L wants them
    let wrapped = "{[r;a;v;n] any 4e18<abs(0w^\"f\"$r a)-(r v)*r n}";           // it is off by 2 to the 64; a sum of longs is null only when it wrapped to L's null
    format!("{{[r;a;v;n;c] if[any k:{wrapped}[r]'[a;v;n];\
      '\"bigint out of range\",c first where k];r}}[;{}] ",                     // the first one is named
      parts.map(|p| list_q(&p)).join(";"))                                      // all but r, which the query gives
  };                                                                            // empty text when no bigint is summed
  let safe_check = checked(&safe_aggs, &mut safe_comps, 0);                     // for columns with nulls
  let fast_check = if can_fast { checked(&fast_aggs, &mut fast_comps, 1) }      // for columns without
    else { String::new() };                                                     // there is no such form
  let src = if is_keyed { "0!lTbl" } else { "lTbl" };                           // a keyed table is unkeyed first
  let wh = list_q(&where_clauses);                                              // the where list
  let syms = |xs: &[String]| xs.iter()                                          // names of the result
    .map(|x| format!("`{x}")).collect::<Vec<_>>();                              // as symbols; all are plain words
  let by = if ungrouped { "0b".to_string() }                                    // no groups
    else { dict_q(&syms(&group_aliases), &group_items) };                       // the group columns
  let whole = (ungrouped && is_in_memory && where_clauses.is_empty())           // every row of a table in memory
    .then(|| used_cols.iter().min()                                             // a column that is read anyway
      .or_else(|| cols.keys().min())).flatten();                                // or any; the first by name, so the text is always the same
  let rows = whole.map(|c| format!("(count;{})", name_q(c, &mut literals)));    // has a length: L would build the row numbers to count them
  let build_body = |aggs: &[(String, String)],                                  // the select of one form: its aggregates
    comps: &[(String, String)]| -> String {                                     // and its helper columns
    let (mut names, mut trees): (Vec<String>, Vec<String>) =                    // result names and their trees
      aggs.iter().chain(comps).cloned().unzip();                                // the helpers come last
    if names.is_empty() {                                                       // only group keys are asked for
      names.push("d0".to_string());                                             // L still wants a column
      trees.push(nn_count_q(None, true, ""));                                   // the row count will do
    }                                                                           // `d0` is not in `agg_specs`, so nobody reads it
    if let Some(rows) = &rows {                                                 // the length of a column
      trees.iter_mut().filter(|t| *t == "(count;`i)")                           // the trees that count every row
        .for_each(|t| t.clone_from(rows));                                      // take it instead of the row numbers
    }                                                                           // the same number, without a vector of row numbers
    let unkey = if ungrouped { "" } else { "0!" };                              // a grouped answer is keyed
    format!("{unkey}?[{src};{wh};{by};{}]", dict_q(&syms(&names), &trees))      // the select
  };                                                                            // called twice at most, with the two sets of trees

  let safe_body = safe_check + &build_body(&safe_aggs, &safe_comps);            // the query behind its check
  let lambda_src = if can_fast {                                                // the lambda, with one form or two
    let fast_body = fast_check + &build_body(&fast_aggs, &fast_comps);          // the same without nulls
    if fast_body == safe_body {                                                 // no aggregate cares about nulls
      format!("{{[lTbl;lArg] {safe_body}}}")                                    // so nobody has to look for them
    } else {                                                                    // L bounds the size of one function, so each body has its own
      let names: Vec<String> = null_checks.iter()                               // the columns that may hold nulls
        .map(|c| name_q(c, &mut literals)).collect();                           // as symbols or arguments
      format!("{{[lTbl;lArg] $[any {{[t;c] any null t c}}[lTbl] each {}; \
        {{[lTbl;lArg] {safe_body}}}; \
        {{[lTbl;lArg] {fast_body}}}][lTbl;lArg]}}", list_q(&names))             // look at them, then run one
    }                                                                           // the look costs one pass, and stops nothing else
  } else {                                                                      // not in memory, or no column can hold a null
    format!("{{[lTbl;lArg] {safe_body}}}")                                      // the safe form is always right
  };                                                                            // the text is final, the constants are beside it

  Some(CompiledAggPushdown {                                                    // everything compiled
    where_clauses,                                                              // for the plan's text and the counters
    literals,                                                                   // lArg, in the order of its numbers
    group_aliases,                                                              // where the keys are
    agg_specs,                                                                  // where the aggregates are
    lambda_src,                                                                 // what L runs
    used_cols: used_cols.len(),                                                 // each column counted once
  })                                                                            // the plan node keeps it until the scan runs
}                                                                               // nothing was run yet: this is only text

fn dedup_count_col(                                                             // a helper column, computed once for all that need it
  req: &str,                                                                    // its tree
  aggs: &[(String, String)],                                                    // the aggregates of the query, by name
  comps: &mut Vec<(String, String)>,                                            // the helpers so far
  prefix: &str                                                                  // the start of a new name
) -> String {                                                                   // the name of the column that holds it
  for (a, e) in aggs.iter().chain(comps.iter()) {                               // whatever the select computes already
    if e == req {                                                               // the very same tree
      return a.clone();                                                         // count(*) beside sum(x) serves both
    }                                                                           // another tree
  }                                                                             // nothing equal, so it needs a column of its own
  let alias = format!("{prefix}{}", comps.len());                               // a number that no other helper has
  comps.push((alias.clone(), req.to_string()));                                 // one more column for the select
  alias                                                                         // where it will stand
}                                                                               // the name goes into `agg_specs` or the check

fn compile_count_distinct(                                                      // count(DISTINCT x)
  col: &str, nn: bool, filter_q: Option<&str>                                   // the column's tree, whether it has no null, and a filter
) -> (String, String) {                                                         // the trees with and without a null test
  let src = match filter_q {                                                    // the values to count
    None => col.to_string(),                                                    // the whole column
    Some(m) => format!("(@;{col};(where;{m}))"),                                // the rows that pass
  };                                                                            // filtered before `distinct`, so fewer values are hashed
  let fast = format!("(count;(distinct;{src}))");                               // right when there is no null
  let safe = if nn { fast.clone() } else {                                      // no null can be there, or one may be
    format!("($;\"j\";(sum;(not;(null;(distinct;{src})))))") };                 // a null is no value
  (safe, fast)                                                                  // the caller runs one of them
}                                                                               // both give a long

/// The tree casting `q` to the type of letter `t`.
fn cast_q(t: &str, q: &str) -> String {                                         // t: "f" for a float, "j" for a long
  format!("($;\"{t}\";{q})")                                                    // the letter is a constant
}                                                                               // for numbers only

fn is_count_star_args(args: &[Expr]) -> bool {                                  // count(*), count() and count(1) all count rows
  match args {                                                                  // by what stands in the brackets
    [] => true,                                                                 // count()
    #[allow(deprecated)]                                                        // DataFusion marks this form as deprecated
    [Expr::Wildcard { .. }] => true,                                            // count(*)
    [Expr::Literal(sv, _)] => !sv.is_null(),                                    // count(1) counts every row, count(NULL) none
    _ => false,                                                                 // count(x) looks at x
  }                                                                             // count(NULL) goes on and fails to compile
}                                                                               // a wrong yes would count nulls

fn strip_alias(mut expr: &Expr) -> &Expr {                                      // the expression under any AS
  while let Expr::Alias(a) = expr {                                             // one name after the other
    expr = &a.expr;                                                             // what the name stands for
  }                                                                             // AS inside AS can come from a view
  expr                                                                          // the first that is no name
}                                                                               // no copy is made

fn extract_bare_col<'a>(                                                        // the column that an expression is, with nothing around it
  expr: &Expr, cols: &'a HashMap<String, ColInfo>                               // the expression and the table's columns
) -> Option<&'a ColInfo> {                                                      // none for anything else
  match strip_alias(expr) {                                                     // a name given with AS does not count
    Expr::Column(c) => cols.get(&c.name).filter(|ci| ci.name != "i"),           // the exact name; `i in a tree is the row number
    _ => None,                                                                  // a computed value
  }                                                                             // literals and functions are no column
}                                                                               // the caller compiles expressions in another way

fn supports_group_key(col: &ColInfo) -> bool {                                  // may L group by it and count its distinct values
  col.l_kind != L_LIST                                                          // a list in each row is no key
    && matches!(                                                                // one of the types below
      col.l_type,                                                               // the type of its values
      L_SYM | L_ENUM | L_BOOL | L_BYTE                                          // text, booleans and bytes
        | L_I16 | L_I32 | L_I64 | L_F32 | L_F64 | L_DATE                        // numbers and days
        | L_TIMESTAMP | L_SECOND | L_TIME | L_TIMESPAN                          // instants, times of day and spans
    )                                                                           // not here: chars, uuids, months, minutes and datetimes
}                                                                               // the engine groups by those itself

fn supports_order_cmp(col: &ColInfo) -> bool {                                  // does < in L mean what it means in SQL
  col.l_kind != L_LIST                                                          // lists are compared item by item in L
    && matches!(                                                                // one of these
      col.l_type,                                                               // the type of its lanes in L
      L_BYTE | L_I16 | L_I32 | L_I64 | L_F32 | L_F64                            // the numbers
        | L_DATE | L_TIMESTAMP | L_SECOND                                       // days, instants, times in seconds
        | L_TIME | L_TIMESPAN                                                   // times in milliseconds and spans
    )                                                                           // not here: text, booleans and the types that no group key has
}                                                                               // `min`, `max`, `<` and BETWEEN depend on it

fn l_null_atom_q(l_type: u32) -> Option<&'static str> {                         // how L writes the null of a type
  Some(match l_type {                                                           // a constant in the text of a tree
    L_I16 => "0Nh",                                                             // smallint
    L_I32 => "0Ni",                                                             // integer
    L_I64 => "0Nj",                                                             // bigint
    L_F32 => "0Ne",                                                             // real
    L_F64 => "0n",                                                              // double precision
    L_DATE => "0Nd",                                                            // a date
    L_TIMESTAMP => "0Np",                                                       // a timestamp
    L_SECOND => "0Nv",                                                          // a time in seconds
    L_TIME => "0Nt",                                                            // a time in milliseconds
    L_TIMESPAN => "0Nn",                                                        // an interval
    _ => return None,                                                           // a type without a null, or one that is not used here
  })                                                                            // filtered rows take this value, so aggregates skip them
}                                                                               // with none the whole aggregate stays outside

struct NumExpr {                                                                // a numeric argument of an aggregate
  q: String,                                                                    // its tree, as L text
  is_float: bool,                                                               // a float of either size, not an integer
  no_nulls: bool,                                                               // it has a value in every row
  cols: Vec<String>,                                                            // the columns it reads
  l_type: u32,                                                                  // the L type of the result
}                                                                               // lives only while one aggregate compiles

/// The argument of an aggregate: without a column it would be one value, not one for each row.
fn compile_num_arg(                                                             // used for count, sum and avg
  expr: &Expr, cols: &HashMap<String, ColInfo>,                                 // the argument and the table's columns
  lits: &mut Vec<PushLiteral>                                                   // constants are added here
) -> Option<NumExpr> {                                                          // none: DataFusion computes it
  compile_num_expr(expr, cols, lits).filter(|ne| !ne.cols.is_empty())           // so sum(1) stays outside
}                                                                               // constants added by a failed argument are dropped with the query

fn compile_num_expr(                                                            // a column, a cast, a float constant, or + - * of floats
  expr: &Expr, cols: &HashMap<String, ColInfo>,                                 // the expression and what it may name
  lits: &mut Vec<PushLiteral>                                                   // the constants so far
) -> Option<NumExpr> {                                                          // none when L would answer otherwise
  match strip_alias(expr) {                                                     // a name around it means nothing
    e @ Expr::Column(_) => {                                                    // a column of numbers
      let ci = extract_bare_col(e, cols)?;                                      // by its exact name
      if ci.l_kind == L_LIST                                                    // one number a row, or stay outside
        || !matches!(ci.l_type, L_BYTE | L_I16 | L_I32 | L_I64 | L_F32 | L_F64) // any size of integer or float
      {                                                                         // not such a column
        return None;                                                            // the engine adds it up
      }                                                                         // one number in each row
      Some(NumExpr {                                                            // a column is the simplest expression
        q: name_q(&ci.name, lits),                                              // the column's symbol
        is_float: matches!(ci.l_type, L_F32 | L_F64),                           // for casts and for the zero of a filtered sum
        no_nulls: never_null(ci),                                               // so no null test is needed
        cols: vec![ci.name.clone()],                                            // the only one it reads
        l_type: ci.l_type,                                                      // as L stores it
      })                                                                        // reals keep L_F32, so sums know to widen them
    }                                                                           // no constant was needed
    Expr::Cast(c) => compile_num_cast(&c.expr, c.field.data_type(), cols, lits),// the target type is a field
    Expr::TryCast(c) =>                                                         // TRY_CAST, null where CAST would refuse the value
      compile_num_cast(&c.expr, c.field.data_type(), cols, lits),               // the casts that are pushed never refuse one
    Expr::Literal(ScalarValue::Float64(Some(v)), _)                             // the constant of a float expression
      if !v.is_nan() => Some(NumExpr {                                          // NaN would be a null in L
      q: lit_q(lits, PushLiteral::F64(*v)),                                     // an argument
      is_float: true, no_nulls: true,                                           // the same number for every row
      cols: vec![], l_type: L_F64,                                              // it reads nothing
    }),                                                                         // no other constant takes part
    Expr::BinaryExpr(BinaryExpr { left, op, right })                            // l op r
      if matches!(op, Operator::Plus | Operator::Minus | Operator::Multiply) => // a division stays with the engine
    {                                                                           // for these three
      let (l, r) = (compile_num_expr(left, cols, lits)?,                        // both sides must compile
        compile_num_expr(right, cols, lits)?);                                  // else the whole expression is the engine's
      if l.l_type != L_F64 || r.l_type != L_F64 {                               // only floats: SQL refuses an integer overflow, L wraps
        return None;                                                            // the engine checks for the overflow
      }                                                                         // two floats
      let qop = match op {                                                      // how L writes the operator
        Operator::Plus => "+",                                                  // the sum of two columns
        Operator::Minus => "-",                                                 // their difference
        _ => "*",                                                               // their product, for no other operator comes here
      };                                                                        // the match above lets nothing else in
      let mut merged = l.cols;                                                  // what the left side reads
      merged.extend(r.cols);                                                    // and the right side; a column may be there twice
      Some(NumExpr { q: format!("({qop};{};{})", l.q, r.q),                     // the same operation on whole columns
        is_float: true, no_nulls: l.no_nulls && r.no_nulls,                     // null when either side is
        cols: merged, l_type: L_F64 })                                          // two floats make a float
    }                                                                           // bits are the same as the engine's: both use IEEE doubles
    _ => None,                                                                  // functions, CASE and the rest are the engine's
  }                                                                             // a none anywhere ends the whole expression
}                                                                               // names of columns come back too, for the null checks

fn compile_num_cast(                                                            // CAST(x AS double precision) or AS bigint
  inner: &Expr, target: &DataType,                                              // x and the type wanted
  cols: &HashMap<String, ColInfo>, lits: &mut Vec<PushLiteral>                  // as in compile_num_expr
) -> Option<NumExpr> {                                                          // none for a cast that could refuse a value or cut a fraction
  let ne = compile_num_expr(inner, cols, lits)?;                                // x has to compile first
  match target {                                                                // only the two widest types
    DataType::Float64 => Some(if ne.l_type == L_F64 {                           // to double precision
      ne                                                                        // nothing to cast
    } else {                                                                    // a narrower number, or a bigint
      NumExpr { q: cast_q("f", &ne.q), is_float: true, l_type: L_F64, ..ne }    // as a float; a bigint past 2^53 is rounded
    }),                                                                         // a float of either width is exact as a double
    DataType::Int64 if !ne.is_float => Some(if ne.l_type == L_I64 {             // to bigint, from an integer: a float would have to be rounded
      ne                                                                        // a bigint as it is
    } else {                                                                    // a narrower integer
      NumExpr { q: cast_q("j", &ne.q), is_float: false, l_type: L_I64, ..ne }   // widened to a long
    }),                                                                         // no value was rounded on the way to a long
    _ => None,                                                                  // a narrower target may refuse a value
  }                                                                             // a real or a decimal would round differently
}                                                                               // numbers from bytes to floats only

/// The parse tree of a filter that L can evaluate as SQL does, or none. L reads brackets up to 255 deep, so a longer chain stays in the engine.
pub(crate) fn compile_expr(                                                     // a term of WHERE or the condition of a FILTER
  expr: &Expr, cols: &HashMap<String, ColInfo>,                                 // the condition and the table's columns
  lits: &mut Vec<PushLiteral>                                                   // its constants are added
) -> Option<String> {                                                           // L text
  let q = tree_q(expr, cols, lits)?;                                            // the whole tree
  let mut open = 0;                                                             // brackets not yet closed
  let deep = q.bytes().any(|b| {                                                // is any place too deep
    open += i32::from(b == b'(') - i32::from(b == b')');                        // one level down or up
    open > 200 });                                                              // the rest is for the select around it
  (!deep).then_some(q)                                                          // all of it or nothing
}                                                                               // the filter is then applied by the engine, at any depth

fn tree_q(                                                                      // the tree of a condition, whatever its depth
  expr: &Expr, cols: &HashMap<String, ColInfo>,                                 // as in compile_expr
  lits: &mut Vec<PushLiteral>                                                   // constants of a failed tree stay: the caller drops them
) -> Option<String> {                                                           // true only where SQL says true
  match strip_alias(expr) {                                                     // by the kind of condition
    e @ Expr::Column(_) => {                                                    // a column of booleans
      let col = extract_bare_col(e, cols)?;                                     // by its exact name
      (col.l_kind != L_LIST && col.l_type == L_BOOL)                            // one boolean a row
        .then(|| name_q(&col.name, lits))                                       // is itself the test
    }                                                                           // any other type of column is no condition
    Expr::IsTrue(inner) => tree_q(inner, cols, lits),                           // unknown and false both drop the row here
    Expr::IsNotFalse(inner) => Some(format!("(not;{})",                         // unknown keeps the row: only a certain false drops it
      tree_q(&denied(inner)?, cols, lits)?)),                                   // the rows where it is certainly false
    Expr::BinaryExpr(BinaryExpr { left, op, right }) => match op {              // AND, OR and the comparisons
      Operator::And => Some(bounded(format!("(&;{};{})",                        // both must be true
        tree_q(left, cols, lits)?, tree_q(right, cols, lits)?))),               // null counts as false on either side
      Operator::Or => Some(bounded(format!("(|;{};{})",                         // one is enough
        tree_q(left, cols, lits)?, tree_q(right, cols, lits)?))),               // a null side leaves it to the other
      Operator::Eq | Operator::NotEq                                            // = and <>
        | Operator::Lt | Operator::LtEq                                         // < and <=
        | Operator::Gt | Operator::GtEq => {                                    // > and >=
        compile_cmp(left, *op, right, cols, lits)                               // a column against a constant
      }                                                                         // two columns against each other are not compiled
      _ => None,                                                                // LIKE, arithmetic and the rest are the engine's
    },                                                                          // an operator that L does not have leaves the filter to the engine
    Expr::Not(inner) if matches!(strip_alias(inner), Expr::Column(_)) =>        // `b IN (false)` becomes NOT b after it was accepted
      Some(format!("(not;{})", tree_q(inner, cols, lits)?)),                    // L's booleans have no null
    Expr::IsNull(inner) => null_q(extract_col(inner, cols)?, lits),             // the null test
    Expr::IsNotNull(inner) => Some(format!("(not;{})",                          // IS NOT NULL
      null_q(extract_col(inner, cols)?, lits)?)),                               // the opposite of the null test
    Expr::Between(Between { expr: inner, negated: false, low, high }) => {      // both ends count
      let lo = compile_cmp(inner, Operator::GtEq, low, cols, lits)?;            // not below the low end
      Some(format!("(&;{lo};{})",                                               // and
        compile_cmp(inner, Operator::LtEq, high, cols, lits)?))                 // nor above the high one
    }                                                                           // a null fails the lower test already
    Expr::InList(in_list) => {                                                  // x IN (1, 2) or NOT IN
      let col = extract_col(&in_list.expr, cols)?;                              // a column, perhaps under a lossless cast
      if in_list.list.is_empty() || col.l_kind == L_LIST {                      // nothing to test against, or a list
        return None;                                                            // the engine decides
      }                                                                         // one value a row and at least one to look for
      let list = lit_q(lits, extract_literal_list(&in_list.list, col.l_type)?); // the values as one argument
      let raw = format!("(in;{};{list})", name_q(&col.name, lits));             // the membership test
      Some(if in_list.negated {                                                 // NOT IN
        guard_q(col, format!("(not;{raw})"), lits)                              // a null is not outside the list either
      } else { raw })                                                           // no value of the list is null, so a null is not found
    }                                                                           // a NULL in the list failed above, in `extract_literal`
    _ => None,                                                                  // any other condition is tested by the engine
  }                                                                             // each arm drops a row where SQL says unknown
}                                                                               // used for WHERE and FILTER alike

/// NOT e without a NOT: the planner writes `x NOT IN (1, 2)` as `x != 1 AND x != 2`.
fn denied(e: &Expr) -> Option<Expr> {                                           // none: DataFusion tests it
  Some(match strip_alias(e) {                                                   // the three forms that a NOT IN takes
    Expr::InList(l) =>                                                          // IN becomes NOT IN and the reverse
      Expr::InList(InList { negated: !l.negated, ..l.clone() }),                // over the same list
    Expr::BinaryExpr(b) => match b.op {                                         // an operator
      Operator::And => denied(&b.left)?.or(denied(&b.right)?),                  // one of them is false
      Operator::Or => denied(&b.left)?.and(denied(&b.right)?),                  // both are
      op => Expr::BinaryExpr(BinaryExpr::new(                                   // a comparison
        b.left.clone(), op.negate()?, b.right.clone())),                        // <> becomes =
    },                                                                          // LIKE has no opposite here, so `negate` gives none
    _ => return None,                                                           // text, functions and lists cannot be negated by a sign
  })                                                                            // unknown stays unknown in each of them
}                                                                               // LIKE, CASE and calls are not turned round

fn compile_cmp(                                                                 // a comparison of a column with a constant, on either side
  left: &Expr, op: Operator, right: &Expr,                                      // as it was written
  cols: &HashMap<String, ColInfo>, lits: &mut Vec<PushLiteral>                  // the columns, and the constants so far
) -> Option<String> {                                                           // none: two columns, or no equal test in L
  let (col, eff_op, lit_expr) = if let Some(c) = extract_col(left, cols) {      // where is the column
    (c, op, right)                                                              // on the left, as in x < 5
  } else if let Some(c) = extract_col(right, cols) {                            // on the right, as in 5 > x
    let flipped = match op {                                                    // turned round, so that the column stands first
      Operator::Eq => Operator::Eq,                                             // equality reads the same both ways
      Operator::NotEq => Operator::NotEq,                                       // so does its opposite
      Operator::Lt => Operator::Gt,                                             // 5 < x is x > 5
      Operator::LtEq => Operator::GtEq,                                         // 5 <= x is x >= 5
      Operator::Gt => Operator::Lt,                                             // 5 > x is x < 5
      Operator::GtEq => Operator::LtEq,                                         // 5 >= x is x <= 5
      _ => return None,                                                         // no comparison
    };                                                                          // != and = read the same both ways
    (c, flipped, left)                                                          // the constant was on the left
  } else {                                                                      // a column on neither side
    return None;                                                                // nothing that L could look up
  };                                                                            // lit_expr is the side without the column
  let (float, eq) = (matches!(col.l_type, L_F32 | L_F64),                       // is it a column of floats
    matches!(eff_op, Operator::Eq | Operator::NotEq));                          // and is the test = or <>
  if col.l_kind == L_LIST || (float && eq)                                      // L's = lets nearly equal floats pass
    || (!eq && !supports_order_cmp(col))                                        // no order as in SQL
  {                                                                             // one of the three
    return None;                                                                // the engine compares
  }                                                                             // L compares as SQL does
  let lit = extract_literal(lit_expr, col.l_type)?;                             // the constant in the column's type
  let qop = match eff_op {                                                      // how L writes it
    Operator::Eq => "=",                                                        // equal
    Operator::NotEq => "<>",                                                    // L's sign for not equal is SQL's
    Operator::Lt => "<",                                                        // less
    Operator::LtEq => "<=",                                                     // less or equal
    Operator::Gt => ">",                                                        // greater
    Operator::GtEq => ">=",                                                     // greater or equal
    _ => return None,                                                           // not reached: only comparisons come here
  };                                                                            // text of the operator, not yet the tree
  let c = name_q(&col.name, lits);                                              // the column
  let raw = match lit {                                                         // the test itself
    PushLiteral::F64(v) if v != 0.0 =>                                          // L compares floats exactly only with zero
      format!("({qop};(-;{c};{});0f)", lit_q(lits, lit)),                       // so compare the difference
    _ => format!("({qop};{c};{})", lit_q(lits, lit)),                           // everything else directly
  };                                                                            // both sides have the column's type
  Some(if matches!(eff_op, Operator::Eq | Operator::Gt) { raw }                 // null is below every value in L, so it fails these two
    else { guard_q(col, raw, lits) })                                           // and would pass the others
}                                                                               // float `=` never gets here, whatever the constant

/// The null test of a column; a type without nulls has none.
fn null_q(col: &ColInfo, lits: &mut Vec<PushLiteral>) -> Option<String> {       // none: DataFusion tests it
  (col.l_kind != L_LIST && !never_null(col))                                    // the planner knows the answer for the others
    .then(|| format!("(null;{})", name_q(&col.name, lits)))                     // true where the value is null
}                                                                               // a list is never null as a whole

/// `test` for the rows where the column has a value.
fn guard_q(col: &ColInfo, test: String, lits: &mut Vec<PushLiteral>) -> String {// L text
  if never_null(col) { test } else {                                            // no row to leave out, or perhaps some
    format!("(&;(not;(null;{}));{test})", name_q(&col.name, lits)) }            // SQL drops a null
}                                                                               // the guard comes first, L evaluates both

/// The column under casts that keep every value; any other cast must be computed.
fn extract_col<'a>(                                                             // so that CAST(x AS bigint) = 5 can still use x
  expr: &Expr, cols: &'a HashMap<String, ColInfo>                               // one side of a comparison, and the columns
) -> Option<&'a ColInfo> {                                                      // none when there is more than a column
  let (inner, field) = match strip_alias(expr) {                                // look through a cast
    Expr::Cast(c) => (&c.expr, &c.field),                                       // to the field's type
    Expr::TryCast(c) => (&c.expr, &c.field),                                    // the same, null on failure
    Expr::ScalarFunction(f) if f.name() == "finite" =>                          // left over when a cast or a function became a comparison
      return extract_col(&f.args[0], cols),                                     // which has the right answer for an infinity
    e => return extract_bare_col(e, cols),                                      // a plain column or nothing
  };                                                                            // the inner expression may hold one more cast
  extract_col(inner, cols).filter(|ci| match field.data_type() {                // does the target hold every value?
    DataType::Int64 => matches!(ci.l_type, L_BYTE | L_I16 | L_I32 | L_I64),     // the integers
    DataType::Float64 => matches!(ci.l_type,                                    // a long does not always fit
      L_BYTE | L_I16 | L_I32 | L_F32 | L_F64),                                  // these do
    DataType::Utf8 | DataType::LargeUtf8 => matches!(ci.l_type, L_SYM | L_ENUM),// a symbol is its text
    DataType::Timestamp(TimeUnit::Nanosecond, None) => ci.l_type == L_DATE,     // a date is its midnight
    _ => false,                                                                 // any other cast may change the value
  })                                                                            // so the test on the column equals the test on the cast
}                                                                               // CAST(int AS text) is computed by the engine

fn extract_literal(expr: &Expr, l_type: u32) -> Option<PushLiteral> {           // the constant of a comparison, as the column's type
  let Expr::Literal(sv, _) = expr else { return None };                         // a cast that is still here was not folded, so it is not ours to drop
  if sv.is_null() {                                                             // a comparison with NULL is never true
    return None;                                                                // the engine knows what to do with it
  }                                                                             // a value
  scalar_to_l_lit(sv, l_type)                                                   // none when the type cannot hold it
}                                                                               // the type check is exact, so no rounding slips in

fn scalar_to_l_lit(sv: &ScalarValue, l_type: u32) -> Option<PushLiteral> {      // a constant as a value of an L type, exactly or not at all
  match l_type {                                                                // by the type of the column
    L_BOOL => match sv {                                                        // SQL has no 0 or 1 for it
      ScalarValue::Boolean(Some(b)) => Some(PushLiteral::Bool(*b)),             // the same in L
      _ => None },                                                              // a boolean is no number
    L_BYTE => scalar_as_i64(sv)                                                 // a whole number
      .and_then(|v| u8::try_from(v).ok())                                       // from 0 to 255
      .map(PushLiteral::Byte),                                                  // a byte has no null to avoid
    L_I16 => scalar_as_i64(sv)                                                  // for a smallint column
      .and_then(|v| i16::try_from(v).ok())                                      // none when it does not fit
      .filter(|&v| v != i16::MIN)                                               // -32768 is the null of L
      .map(PushLiteral::I16),                                                   // any other number is itself
    L_I32 => scalar_as_i64(sv)                                                  // for an integer column
      .and_then(|v| i32::try_from(v).ok())                                      // none past 32 bits
      .filter(|&v| v != i32::MIN)                                               // the lowest integer is the null of L
      .map(PushLiteral::I32),                                                   // the rest are the same numbers
    L_I64 => scalar_as_i64(sv).filter(|&v| v != i64::MIN).map(PushLiteral::I64),// the lowest bigint is L's null
    L_F32 | L_F64 => scalar_as_f64(sv)                                          // a real is compared as a float
      .filter(|v| v.is_finite())                                                // infinity has no difference
      .map(PushLiteral::F64),                                                   // to subtract from the column
    L_SYM | L_ENUM => match sv {                                                // text
      ScalarValue::Utf8(Some(s))                                                // as the planner reads '...'
        | ScalarValue::LargeUtf8(Some(s))                                       // the same with longer offsets
        | ScalarValue::Utf8View(Some(s)) if !s.is_empty() => {                  // the empty symbol is L's null
        Some(PushLiteral::Sym(s.clone()))                                       // a symbol with that text
      }                                                                         // case and blanks matter, as in L
      ScalarValue::Dictionary(_, inner) => scalar_to_l_lit(inner, l_type),      // the value a dictionary entry stands for
      _ => None,                                                                // empty text, or no text
    },                                                                          // `x = ''` is left to the engine
    L_DATE => match sv {                                                        // a day
      ScalarValue::Date32(Some(d)) =>                                           // days since 1970
        day(*d, -i64::from(DAY2000)).map(PushLiteral::Date),                    // since 2000; infinities stay
      ScalarValue::TimestampNanosecond(Some(ns), None)                          // a midnight, as from a date plus an interval
        if ns % DAY_NS == 0 => i32::try_from(ns / DAY_NS).ok()                  // its day
          .and_then(|d| day(d, -i64::from(DAY2000)))                            // counted from 2000
          .map(PushLiteral::Date),                                              // is that date
      _ => None,                                                                // no other time of a day equals a date
    },                                                                          // a day outside L's range gives none
    L_TIMESTAMP => match sv {                                                   // an instant without a time zone
      ScalarValue::TimestampNanosecond(Some(ns), None) =>                       // the unit of L
        stamp(*ns, 1).map(|t| PushLiteral::Timestamp(t.0)),                     // since 2000
      ScalarValue::TimestampMicrosecond(Some(us), None) =>                      // from microseconds
        stamp(*us, 1_000).map(|t| PushLiteral::Timestamp(t.0)),                 // a thousand nanoseconds each
      ScalarValue::TimestampMillisecond(Some(ms), None) =>                      // from milliseconds
        stamp(*ms, 1_000_000).map(|t| PushLiteral::Timestamp(t.0)),             // a million each
      ScalarValue::TimestampSecond(Some(s), None) =>                            // from seconds
        stamp(*s, 1_000_000_000).map(|t| PushLiteral::Timestamp(t.0)),          // a thousand million each
      _ => None,                                                                // one with a time zone, or another type
    },                                                                          // past the years of L's timestamp gives none
    L_SECOND => match sv {                                                      // a time of day, for a column of seconds
      ScalarValue::Time64Nanosecond(Some(v)) =>                                 // as the engine keeps it
        narrow(*v, 1_000_000_000).map(PushLiteral::Second),                     // whole seconds only
      _ => None },                                                              // no time of day
    L_TIME => match sv {                                                        // a time of day, for a column of milliseconds
      ScalarValue::Time64Nanosecond(Some(v)) =>                                 // in nanoseconds
        narrow(*v, 1_000_000).map(PushLiteral::Time),                           // whole milliseconds only
      _ => None },                                                              // some other type
    L_TIMESPAN => match sv {                                                    // a length of time
      ScalarValue::DurationNanosecond(Some(ns)) if *ns != i64::MIN =>           // a plain length; the least one is L's null
        Some(PushLiteral::Timespan(*ns)),                                       // L counts nanoseconds too
      _ => None },                                                              // a month has no fixed length
    _ => None,                                                                  // a type that no filter in L compares
  }                                                                             // a SQL NULL matches no arm above, so it gives None too
}                                                                               // a none keeps the filter in the engine

fn scalar_as_i64(sv: &ScalarValue) -> Option<i64> {                             // a constant that is a whole number
  match sv {                                                                    // by its size
    ScalarValue::Int8(Some(v)) => Some(*v as i64),                              // a whole number of one byte
    ScalarValue::Int16(Some(v)) => Some(*v as i64),                             // smallint
    ScalarValue::Int32(Some(v)) => Some(*v as i64),                             // integer
    ScalarValue::Int64(Some(v)) => Some(*v),                                    // bigint
    ScalarValue::UInt8(Some(v)) => Some(*v as i64),                             // a byte
    ScalarValue::UInt16(Some(v)) => Some(*v as i64),                            // two bytes without a sign
    ScalarValue::UInt32(Some(v)) => Some(*v as i64),                            // four bytes without a sign
    ScalarValue::UInt64(Some(v)) => i64::try_from(*v).ok(),                     // eight without a sign: none past 2^63 - 1
    _ => None,                                                                  // a fraction, a decimal or no number
  }                                                                             // booleans are no numbers in SQL
}                                                                               // the caller narrows it to the column's type

fn scalar_as_f64(sv: &ScalarValue) -> Option<f64> {                             // a constant as a double
  match sv {                                                                    // floats first
    ScalarValue::Float32(Some(v)) => Some(*v as f64),                           // every real is a double too
    ScalarValue::Float64(Some(v)) => Some(*v),                                  // a double is itself
    _ => scalar_as_i64(sv).map(|v| v as f64),                                   // an integer, rounded when it is past 2^53
  }                                                                             // a decimal would lose digits, so it is none
}                                                                               // the column is a double as well when compared

macro_rules! collect_lit_list {                                                 // the constants of an IN list as one vector
  ($exprs:expr, $lt:expr, $pat:path, $out_var:path) => {{                       // the list, the L type, and the single and the list form of it
    let mut out = Vec::with_capacity($exprs.len());                             // room for all of them
    for e in $exprs {                                                           // each value in the brackets
      match extract_literal(e, $lt)? {                                          // none ends the whole: a NULL, or a value that does not fit
        $pat(v) => out.push(v),                                                 // of the expected type
        _ => return None,                                                       // the engine searches the list then
      }                                                                         // values are kept twice if the user wrote them twice
    }                                                                           // one failure has left the calling function
    Some($out_var(out))                                                         // one argument for all
  }};                                                                           // an expression, so it can stand in a match arm
}                                                                               // used by `extract_literal_list` alone

fn extract_literal_list(exprs: &[Expr], l_type: u32) -> Option<PushLiteral> {   // an IN list for a column of this type
  match l_type {                                                                // the types whose lists L searches
    L_SYM | L_ENUM => collect_lit_list!(                                        // text
      exprs, l_type, PushLiteral::Sym, PushLiteral::SymList),                   // a symbol vector
    L_I64 => collect_lit_list!(                                                 // bigints
      exprs, L_I64, PushLiteral::I64, PushLiteral::I64List),                    // a long vector
    L_I32 => collect_lit_list!(                                                 // integers
      exprs, L_I32, PushLiteral::I32, PushLiteral::I32List),                    // an int vector
    L_DATE => collect_lit_list!(                                                // days
      exprs, L_DATE, PushLiteral::Date, PushLiteral::DateList),                 // a date vector
    _ => None,                                                                  // floats and the other types: the engine searches
  }                                                                             // a list with one odd item gives None as a whole
}                                                                               // bytes, shorts and times are among the others

fn lit_eq(a: &PushLiteral, b: &PushLiteral) -> bool {                           // the same value of the same type
  match (a, b) {                                                                // 5 as a long is not 5 as an int
    (PushLiteral::Bool(x), PushLiteral::Bool(y)) => x == y,                     // both booleans
    (PushLiteral::Byte(x), PushLiteral::Byte(y)) => x == y,                     // both bytes
    (PushLiteral::I16(x), PushLiteral::I16(y)) => x == y,                       // both shorts
    (PushLiteral::I32(x), PushLiteral::I32(y)) => x == y,                       // both ints
    (PushLiteral::I64(x), PushLiteral::I64(y)) => x == y,                       // both longs
    (PushLiteral::F64(x), PushLiteral::F64(y)) => x.to_bits() == y.to_bits(),   // bit by bit: 0.0 and -0.0 are two arguments
    (PushLiteral::Sym(x), PushLiteral::Sym(y)) => x == y,                       // the same text
    (PushLiteral::Date(x), PushLiteral::Date(y)) => x == y,                     // the same day
    (PushLiteral::Timestamp(x), PushLiteral::Timestamp(y)) => x == y,           // the same instant
    (PushLiteral::Second(x), PushLiteral::Second(y)) => x == y,                 // the same second of the day
    (PushLiteral::Time(x), PushLiteral::Time(y)) => x == y,                     // the same millisecond of the day
    (PushLiteral::Timespan(x), PushLiteral::Timespan(y)) => x == y,             // the same length
    (PushLiteral::SymList(x), PushLiteral::SymList(y)) => x == y,               // the same texts in the same order
    (PushLiteral::I64List(x), PushLiteral::I64List(y)) => x == y,               // the same bigints in the same order
    (PushLiteral::I32List(x), PushLiteral::I32List(y)) => x == y,               // the same integers in the same order
    (PushLiteral::DateList(x), PushLiteral::DateList(y)) => x == y,             // the same days in the same order
    _ => false,                                                                 // two types
  }                                                                             // lists of another type never match
}                                                                               // only a saving: two equal arguments would be right too

fn push_lit(lits: &mut Vec<PushLiteral>, lit: PushLiteral) -> usize {           // the number of a constant in lArg
  if let Some(pos) = lits.iter().position(|e| lit_eq(e, &lit)) {                // a constant used twice is passed once
    return pos;                                                                 // the place it has already
  }                                                                             // a new one
  lits.push(lit);                                                               // goes to the end
  lits.len() - 1                                                                // counted from 0
}                                                                               // the trees print this number behind `lArg`
