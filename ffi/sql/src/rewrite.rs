//! The meaning of expressions: DataFusion's own rules changed to those of the dialect the text was written in.
//!
//! One pass over the logical plan, before the optimizer, so every place an expression can stand is covered: the select list, WHERE, HAVING,
//! ON, ORDER BY, CASE, windows, subqueries, CTEs, the query of an INSERT or CREATE TABLE AS, and views.
//! L has no `numeric`, so `Ty` finds out where PostgreSQL would have one; the value itself is a float (or a decimal).

use crate::dialect::DialectMode;                                                // which rules apply
use crate::udfs;                                                                // the functions the rules call
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit};           // the types of columns
use datafusion::common::tree_node::{Transformed, TreeNode};                     // walking plans and expressions
use datafusion::common::{                                                       // errors, schemas, literals
  plan_err, Column, DFSchema, ExprSchema, Result as DfResult,                   // a plan's columns and what may go wrong
  ScalarValue, TableReference};                                                 // a constant, and the name of a table
use datafusion::functions::string::expr_fn::rtrim;                              // cuts digits at the end
use datafusion::functions::math::expr_fn::round as round_decimal;               // rounds a decimal half away from zero
use datafusion::logical_expr::expr::{Alias, WindowFunction};                    // two expression nodes
use datafusion::logical_expr::binary::BinaryTypeCoercer;                        // the type of an operator's answer
use datafusion::logical_expr::expr_rewriter::NamePreserver;                     // a rewritten column keeps its name
use datafusion::logical_expr::utils::merge_schema;                              // the columns of all inputs
use datafusion::logical_expr::{                                                 // plans and what they are made of
  binary_expr, cast, col, lit, when,                                            // these make expressions
  BinaryExpr, Cast, Distinct, EmptyRelation,                                    // an operator, a CAST, DISTINCT, a table without rows
  Expr, ExprSchemable, Filter, LogicalPlan,                                     // expressions and their types, WHERE, any plan
  Operator, Projection, SubqueryAlias, Union,                                   // + and AND, a select list, a named subquery, UNION
  Values, WindowFunctionDefinition};                                            // VALUES, and what a window computes
use std::sync::Arc;                                                             // shared plans

const VIEW: &str = "lsql view";                                                 // the schema name that marks the plan of a view, whose rules were applied already

/// Give the plan of a statement the meaning of its dialect.
pub fn apply(plan: LogicalPlan, mode: DialectMode) -> DfResult<LogicalPlan> {   // the only entry for statements
  if matches!(&plan, LogicalPlan::SubqueryAlias(a)                              // a view keeps the dialect it was written in
    if a.alias.schema() == Some(VIEW)) {                                        // `view` marked it so
    return Ok(plan);                                                            // and is finished
  }                                                                             // anything else is walked
  if let LogicalPlan::Values(v) = &plan { whole(v)?; }                          // before anything is lost
  let plan = plan.map_children(|c| apply(c, mode).map(Transformed::yes))?.data; // the inputs first: their types are needed here
  let sch = merge_schema(&plan.inputs());                                       // the columns the expressions may name
  let plan = plan.map_subqueries(|c|                                            // plans inside expressions
    apply(outer_types(c, &sch)?, mode).map(Transformed::yes))?.data;            // the outer columns may have new types
  let inputs: Vec<LogicalPlan> = plan.inputs().into_iter().cloned().collect();  // the inputs again, now that the node is consumed
  let sc = Scope { inputs: inputs.iter().collect(), sch: &sch };                // what an expression of this node sees
  let names = NamePreserver::new(&plan);                                        // whether this node names its columns after its expressions
  let plan = plan.map_expressions(|e| {                                         // each expression of the node
    let name = names.save(&e);                                                  // as it was called
    balanced(e)?.data                                                           // long chains first
      .transform_up(|x| meaning(x, mode, &sc).map(Transformed::yes))            // from the leaves up
      .map(|t| t.update_data(|x| name.restore(x)))                              // under the name it had
  })?.data;                                                                     // the node with its new expressions
  match plan {                                                                  // the types may have changed
    LogicalPlan::Union(u) =>                                                    // a union is typed by its inputs
      Union::try_new_with_loose_types(u.inputs).map(LogicalPlan::Union),        // so find a type for each column again
    p @ (LogicalPlan::Window(_) | LogicalPlan::Aggregate(_)) =>                 // row_number, rank, approx_distinct
      counts(p.recompute_schema()?),                                            // count in unsigned numbers
    p => p.recompute_schema(),                                                  // every other node knows how
  }                                                                             // a Projection takes the names saved above
}                                                                               // the optimizer and the casts it adds come later

/// The engine counts in unsigned numbers, and with a signed one they become a decimal: rank() / 2 was 0.5. SQL's counts are bigint.
fn counts(p: LogicalPlan) -> DfResult<LogicalPlan> {                            // windows and aggregates
  let unsigned = |f: &Field| *f.data_type() == DataType::UInt64;                // such a count
  if !p.schema().fields().iter().any(|f| unsigned(f)) { return Ok(p); }         // no unsigned count in it, as after sum or avg
  let cs = p.schema().iter().map(|(q, f)| {                                     // every column of the node
    let c = Expr::Column(Column::from((q, f)));                                 // as it is
    if unsigned(f) {                                                            // a count
      cast(c, DataType::Int64).alias_qualified(q.cloned(), f.name())            // under the same name
    } else { c }                                                                // any other column
  }).collect();                                                                 // the select list
  Projection::try_new(cs, Arc::new(p)).map(LogicalPlan::Projection)             // on top of the node
}                                                                               // a plan without counts passes unchanged

/// VALUES (9007199254740993), (1.5): the planner makes the column a float, which does not hold every integer past 2^53.
fn whole(v: &Values) -> DfResult<()> {                                          // an error, for the value would be another one
  for j in 0..v.schema.fields().len() {                                         // each column
    if !v.values.iter().any(|r| matches!(&r[j],                                 // no number with a point
      Expr::Literal(ScalarValue::Float64(Some(_)), _))) { continue; }           // so no fraction made the column a float
    for r in &v.values {                                                        // any of them may be an integer that a float cannot hold
      let Expr::Cast(c) = &r[j] else { continue };                              // the planner's cast
      let n: i128 = match c.expr.as_ref() {                                     // of an integer, also as text
        Expr::Literal(ScalarValue::Int64(Some(n)), _) => (*n).into(),           // the usual integer
        Expr::Literal(ScalarValue::UInt64(Some(n)), _) => (*n).into(),          // one past 2^63
        Expr::Literal(ScalarValue::Utf8(Some(s)), _) =>                         // '9007199254740993'
          match s.trim().parse() { Ok(n) => n, _ => continue },                 // other text is left to the planner
        _ => continue };                                                        // neither is another expression
      if c.field.data_type() == &DataType::Float64 && n as f64 as i128 != n {   // not the same number
        return plan_err!("{n} in a column with fractions would lose digits: \
          write it in a statement of its own");                                 // where the column is an integer
      }                                                                         // it is exact
    }                                                                           // next row
  }                                                                             // next column
  Ok(())                                                                        // nothing is lost
}                                                                               // columns that hold a real fraction stay floats

/// Long chains of AND or OR as balanced trees. The parser hangs each term one level below the last, and the engine
/// works out the type of all that is below at every level, so its time grew with the square of the length.
/// The terms keep their order, and three-valued logic does not depend on the brackets.
fn balanced(e: Expr) -> DfResult<Transformed<Expr>> {                           // everywhere in the expression
  e.transform_down(|x| {                                                        // from the root, which holds the last term
    let Expr::BinaryExpr(BinaryExpr {                                           // a chain of one operator
      op: op @ (Operator::And | Operator::Or), .. }) = x                        // which is AND or OR
      else { return Ok(Transformed::no(x)) };                                   // another node
    let (mut terms, mut rest) = (Vec::new(), x);                                // the terms from the last to the first
    loop {                                                                      // down the left side, without recursion
      match rest {                                                              // what is left of the chain
        Expr::BinaryExpr(b) if b.op == op => {                                  // one more link
          terms.push(*b.right);                                                 // its term
          rest = *b.left;                                                       // the chain before it
        }                                                                       // the operator is not kept: all links have the same one
        first => break terms.push(first),                                       // the first term
      }                                                                         // `rest` was moved out, and is set again by each link
    }                                                                           // only `first` leaves the loop
    terms.reverse();                                                            // as they were written
    if terms.len() <= 64 {                                                      // short: as it was, so usual plans read as usual
      return Ok(Transformed::no(terms.into_iter()                               // the same tree
        .reduce(|a, b| binary_expr(a, op, b)).expect("two terms or more")));    // put together from the left
    }                                                                           // long from here
    Ok(Transformed::yes(halve(terms, |a, b| binary_expr(a, op, b))))            // as deep as the logarithm of its length
  })                                                                            // its parts are visited next
}                                                                               // the answer of the expression is the same

/// Many values into one, neighbours first: a list of a thousand is no deeper than ten levels, and its order stays.
pub fn halve<T>(mut v: Vec<T>, f: impl Fn(T, T) -> T) -> T {                    // at least one value
  while v.len() > 1 {                                                           // a round halves the list
    let mut it = std::mem::take(&mut v).into_iter();                            // this round's
    while let Some(a) = it.next() { v.push(match it.next() {                    // two at a time
      Some(b) => f(a, b),                                                       // one made of both
      None => a }); }                                                           // an odd one waits
  }                                                                             // each round keeps the order
  v.pop().expect("one is left")                                                 // the only one
}                                                                               // callers never pass an empty list

/// The plan of a view, with the rules of the dialect it was written in; `sql` starts with `CH` when that was ClickHouse.
pub fn view(plan: LogicalPlan, sql: &str, name: &str) -> DfResult<LogicalPlan> {// called once for each view a statement reads
  let mode = if sql.starts_with(CH) { DialectMode::ClickHouse }                 // the mark the parser left
    else { DialectMode::Postgres };                                             // no mark
  SubqueryAlias::try_new(                                                       // the view as a named subquery
    Arc::new(apply(plan, mode)?),                                               // with the rules of its own dialect
    TableReference::partial(VIEW, name)).map(LogicalPlan::SubqueryAlias)        // `apply` stops here
}                                                                               // `apply` on the statement around it changes nothing inside

pub const CH: &str = "/*ch*/";                                                  // a comment in front of the text of a view written in ClickHouse's dialect

const NUMERIC: &str = "lsql.numeric";                                           // the note on a column of floats that stand for numerics

/// CAST(CAST(v AS steps[0]) AS steps[1]) and so on for a column v that is computed already, as a plan over a table of that column.
pub fn casts_of(                                                                // an INSERT casts its values with it
  from: &DataType, numeric: bool,                                               // the type of v, and whether its floats stand for numerics
  steps: Vec<DataType>, mode: DialectMode                                       // the types to go through, and whose rules
) -> DfResult<(LogicalPlan, SchemaRef)> {                                       // the plan and the table's schema
  let note = numeric.then(|| (NUMERIC.to_string(), String::new()));             // what `column` looks for
  let schema = Arc::new(Schema::new(vec![                                       // one column
    Field::new("v", from.clone(), true).with_metadata(note.into_iter()          // which may hold nulls
      .collect::<std::collections::HashMap<_, _>>())]));                        // the note as a map, or an empty one
  let table = LogicalPlan::EmptyRelation(EmptyRelation {                        // its rows come later
    produce_one_row: false,                                                     // it has none of its own
    schema: Arc::new(DFSchema::try_from(Arc::clone(&schema))?) });              // the column v
  let e = steps.into_iter().fold(col("v"), cast);                               // one CAST around the other
  Ok((apply(LogicalPlan::Projection(                                            // with the meaning of the dialect
    Projection::try_new(vec![e], Arc::new(table))?), mode)?, schema))           // SELECT the casts FROM the table
}                                                                               // write.rs takes the expression out and runs it over the new values

/// A correlated subquery holds the types of the outer columns it reads: renew them.
fn outer_types(plan: LogicalPlan, sch: &DFSchema) -> DfResult<LogicalPlan> {    // the outer columns are in sch
  let mut plan = plan.transform_down_with_subqueries(|n|                        // everywhere below
    n.map_expressions(|e| e.transform_up(|x| Ok(match x {                       // every part of every expression
    Expr::OuterReferenceColumn(f, c) => match sch.field_from_column(&c) {       // a column of an outer query
      Ok(new) =>                                                                // of this one
        Transformed::yes(Expr::OuterReferenceColumn(Arc::clone(new), c)),       // with the type it has now
      Err(_) => Transformed::no(Expr::OuterReferenceColumn(f, c)),              // of one further out
    },                                                                          // a subquery in a subquery is renewed when its own turn comes
    x => Transformed::no(x),                                                    // no outer column
  }))))?.data;                                                                  // the plan with fresh types
  if let LogicalPlan::Subquery(s) = &mut plan {                                 // the node keeps a list of them as well
    s.outer_ref_columns = s.subquery.all_out_ref_exprs();                       // read again
  }                                                                             // no other node keeps such a list
  Ok(plan)                                                                      // to be walked
}                                                                               // plans without outer columns come back as they were

/// All rules, for one expression whose parts are done.
fn meaning(e: Expr, mode: DialectMode, sc: &Scope) -> DfResult<Expr> {          // the order does not matter: each looks at another kind of node
  let e = match e {                                                             // mod(a, b) is a % b, with a name of its own
    Expr::ScalarFunction(mut f) if f.args.len() == 2                            // any other number of arguments is refused by the planner
      && ["mod", "modulo"].contains(&f.name()) => {                             // the operator under a name
      let b = f.args.remove(1);                                                 // what to divide by
      Expr::BinaryExpr(BinaryExpr::new(                                         // as the operator, so its rules apply
        Box::new(f.args.remove(0)), Operator::Modulo, Box::new(b))) }           // what is divided goes on the left
    e => e,                                                                     // not mod
  };                                                                            // the operator has the rules for overflow and zero
  if let (DialectMode::Postgres, Expr::ScalarFunction(f)) = (mode, &e) {        // one function has patterns of its own
    if let ("to_char", Some(Expr::Literal(p, _))) = (f.name(), f.args.get(1)) { // date_format is another name for it
      if let Some(p) = p.try_as_str().flatten()                                 // the pattern
        .filter(|p| !p.is_empty() && !p.contains('%')) {                        // it would come back as it is
        return plan_err!("to_char takes a strftime pattern, \
          such as '%Y-%m-%d %H:%M:%S', not '{p}'");                             // YYYY-MM-DD
      }                                                                         // a pattern with % is the engine's to check
    }                                                                           // a pattern from a column is not checked
  }                                                                             // any other function
  if matches!(&e, Expr::ScalarFunction(_) | Expr::Cast(_) | Expr::TryCast(_))   // cardinality(x), toUInt64(x)
    && sc.data(&e) == DataType::UInt64 {                                        // unsigned, in 64 bits
    return Ok(cast(e, DataType::Int64));                                        // beside a bigint the engine would make a decimal, and L a float
  }                                                                             // no such number
  let e = moment(plain(literals(e, mode, sc)?, sc), mode, sc);                  // both dialects
  match mode {                                                                  // then its own
    DialectMode::Postgres => float_text(casts(round(divide(overflow(exact(      // PostgreSQL, from the inside out
      parts(wide(e, sc), sc)?, sc)?, sc)?, sc)?, sc)?, sc)?, mode, sc),         // reals first, text last
    DialectMode::ClickHouse => strict(float_text(ch_in(ch_round(ch_divide(      // ClickHouse, also from the inside
      ch_widen(e, sc)?, sc)?, sc)?)?, mode, sc)?),                              // integers first, concat last
  }                                                                             // each rule passes on what it does not know
}                                                                               // the walk goes on with the expression around it

// ── What PostgreSQL would call the type ──────────────────────────────────────

#[derive(Copy, Clone, Debug, PartialEq, PartialOrd)]                            // the order is the order of promotion
enum Ty {                                                                       // only what the rules ask about
  Other,                                                                        // not a number
  I2,                                                                           // smallint, and L's byte
  I4,                                                                           // integer
  I8,                                                                           // bigint
  Num,                                                                          // numeric, whatever holds the value
  F4,                                                                           // real
  F8,                                                                           // the widest: beside it every number becomes one
}                                                                               // compared with > to find the wider of two

impl Ty {                                                                       // questions about a type
  fn of(dt: &DataType) -> Ty {                                                  // from the type of the data
    match dt {                                                                  // Arrow's name for it
      DataType::Int8 | DataType::Int16 | DataType::UInt8 => Ty::I2,             // two bytes hold it
      DataType::Int32 | DataType::UInt16 => Ty::I4,                             // four
      DataType::Int64 | DataType::UInt32 => Ty::I8,                             // eight
      DataType::Float16 | DataType::Float32 => Ty::F4,                          // real
      DataType::Float64 => Ty::F8,                                              // double
      DataType::UInt64 | DataType::Decimal32(..) | DataType::Decimal64(..)      // exact and wide
        | DataType::Decimal128(..) | DataType::Decimal256(..) => Ty::Num,       // of any size
      DataType::Dictionary(_, v) => Ty::of(v),                                  // the type of the entries, not that of the keys
      DataType::List(f) => Ty::of(f.data_type()),                               // its items
      _ => Ty::Other,                                                           // text, dates and the rest
    }                                                                           // the size of a decimal is not asked for
  }                                                                             // a type that L has no use for is Other
  fn int(self) -> Option<DataType> {                                            // the type of the data when it is an integer
    match self {                                                                // the smallest that holds it
      Ty::I2 => Some(DataType::Int16),                                          // smallint
      Ty::I4 => Some(DataType::Int32),                                          // integer
      Ty::I8 => Some(DataType::Int64),                                          // bigint
      _ => None }                                                               // else none
  }                                                                             // a numeric or a float is never checked for overflow
}                                                                               // a float has no `int`, so the overflow rules pass it by

struct Scope<'a> {                                                              // what the expressions of a node can see
  inputs: Vec<&'a LogicalPlan>,                                                 // to follow a column to its definition
  sch: &'a DFSchema,                                                            // the columns with their data types
}                                                                               // made for one node, and dropped with it

impl Scope<'_> {                                                                // finding types
  fn data(&self, e: &Expr) -> DataType {                                        // the type of the data
    e.get_type(self.sch).unwrap_or(DataType::Null)                              // an unknown one is no number, and the planner reports it later
  }                                                                             // this asks the planner, `ty` asks PostgreSQL's rules

  fn ty(&self, e: &Expr) -> Ty {                                                // PostgreSQL's type
    let most = |es: &mut dyn Iterator<Item = &Expr>|                            // the widest of several
      es.map(|x| self.ty(x)).fold(Ty::Other, |a, b| if b > a { b } else { a }); // by the order of promotion
    match e {                                                                   // by how the value is made
      Expr::Alias(a) => self.ty(&a.expr),                                       // a name changes nothing
      Expr::Column(c) => self.inputs.iter()                                     // its definition
        .find_map(|p| p.schema().maybe_index_of_column(c).map(|i| column(p, i)))// in the first input that has it
        .unwrap_or(Ty::Other),                                                  // no input has it
      Expr::Literal(ScalarValue::Int64(Some(v)), _) =>                          // 1 is an integer
        if i32::try_from(v.unsigned_abs()).is_ok() { Ty::I4 }                   // -2147483648 is minus a bigint
          else { Ty::I8 },                                                      // 3000000000 is a bigint
      Expr::Literal(ScalarValue::Float64(_), _) => Ty::Num,                     // 1.5 is numeric
      Expr::Cast(Cast { expr, .. }) if udfs::int_arith(expr).is_some() =>       // checked arithmetic, cast by `overflow`
        Ty::of(udfs::int_arith(expr).unwrap()),                                 // has the type of its operands
      Expr::Negative(x) => self.ty(x),                                          // -x is what x is
      Expr::BinaryExpr(b) if b.op.is_numerical_operators()                      // 1.5 + k and the like, comparisons not among them
        && Ty::of(&self.data(&b.right)) != Ty::Other                            // on numbers
        => match self.ty(&b.right) {                                            // the right side first: the left may be a long chain
        Ty::F8 => Ty::F8,                                                       // nothing is wider, so a long chain is not walked again
        r => { let l = self.ty(&b.left); if l > r { l } else { r } }            // the wider side
      },                                                                        // a date minus a date, or text, goes to the last arm
      Expr::AggregateFunction(a) => self.agg(e, a.func.name(), &a.params.args), // by its name
      Expr::WindowFunction(w) => self.agg(e, w.fun.name(), &w.params.args),     // the same functions, and lag and its like
      Expr::ScalarFunction(f) => match f.func.name() {                          // by its name
        "arith" | "mod_numeric" | "to_numeric" | "float_numeric"                // made by the rules below
          | "round_numeric" | "trunc_numeric" => Ty::Num,                       // for numerics only
        "make_array" => most(&mut f.args.iter().map(|x| match x {               // ARRAY[1.5, 1, NULL] holds numerics
          Expr::Cast(c) if matches!(*c.expr, Expr::Literal(..))                 // the planner put casts around 1 and NULL
            && self.data(&c.expr) != *c.field.data_type() => c.expr.as_ref(),   // look inside; the user's own 1.5::float8 changes no type
          x => x })),                                                           // any other item as it is
        "abs" | "signum" | "round" | "trunc" | "ceil" | "floor"                 // these keep numeric
          | "coalesce" | "nullif" | "greatest" | "least"                        // so do those that pick a value
          | "power" | "sqrt" | "exp" | "ln" => match most(&mut f.args.iter()) { // and these
          a @ (Ty::I2 | Ty::I4 | Ty::I8) if matches!(f.func.name(),             // or an integer
            "abs" | "coalesce" | "nullif" | "greatest" | "least") => a,         // which only these five keep
          Ty::Num => Ty::Num,                                                   // as here
          Ty::Other => Ty::of(&self.data(e)),                                   // text, dates
          _ => Ty::F8,                                                          // ceil, power and the others of an integer are double precision
        },                                                                      // `most` also sees the NULLs, which are Other
        _ => Ty::of(&self.data(e)),                                             // any other function says what it returns
      },                                                                        // its name alone decides, as the signature is the engine's
      Expr::Case(c) => most(&mut c.when_then_expr.iter()                        // the widest branch
        .map(|(_, t)| t.as_ref()).chain(c.else_expr.as_deref())),               // THEN and ELSE
      Expr::ScalarSubquery(s) => column(&s.subquery, 0),                        // its only column
      _ => Ty::of(&self.data(e)),                                               // the type of the data
    }                                                                           // parameters and the like fall to the last arm
  }                                                                             // for a column this walks down to where it was made

  fn agg(&self, e: &Expr, name: &str, args: &[Expr]) -> Ty {                    // an aggregate or window function
    let a = args.first().map_or(Ty::Other, |x| self.ty(x));                     // the type of its argument
    match name {                                                                // the ones that change it
      "sum" if a == Ty::I2 || a == Ty::I4 => Ty::I8,                            // the sum of integers is a bigint
      "sum" if a == Ty::I8 => Ty::Num,                                          // and of bigints numeric
      "avg" | "stddev" | "stddev_pop" | "var" | "var_pop"                       // means of exact numbers
        if a != Ty::Other && a <= Ty::Num => Ty::Num,                           // are numeric
      "count" | "regr_count" | "approx_distinct" | "row_number"                 // counts
        | "rank" | "dense_rank" | "ntile" => Ty::I8,                            // ntile's integer needs no more care
      "avg" | "stddev" | "stddev_pop" | "var" | "var_pop" | "corr"              // of a real or a double
        | "covar_pop" | "covar_samp" | "regr_slope" | "regr_intercept"          // and what two columns have in common,
        | "regr_r2" | "regr_avgx" | "regr_avgy" | "regr_sxx" | "regr_syy"       // which is double precision for integers too
        | "regr_sxy" | "percent_rank" | "cume_dist" | "percentile_cont"         // a share or a place between 0 and 1, or a value between two
        => Ty::F8,                                                              // so arithmetic on them cuts nothing
      _ if a.int().is_some() && self.data(e).is_floating() => Ty::F8,           // the median of bytes
      _ => a,                                                                   // min, max, lag, first_value and so on return what they read
    }                                                                           // the name is the engine's, in lower case
  }                                                                             // whether it has a window does not change the type
}                                                                               // nothing is remembered: each question walks anew

/// Which columns of a plan are numeric in PostgreSQL: an INSERT rounds those half away from zero, and floats half to even.
pub fn numerics(p: &LogicalPlan) -> Vec<bool> {                                 // one for each column
  (0..p.schema().fields().len()).map(|i| column(p, i) == Ty::Num).collect()     // by its definition
}                                                                               // the INSERT asks this before it makes the casts

/// The type of column i of a plan, found where it was computed.
fn column(p: &LogicalPlan, i: usize) -> Ty {                                    // down to a table
  let at = |inp: &LogicalPlan, e: &Expr|                                        // an expression over one input
    Scope { inputs: vec![inp], sch: inp.schema() }.ty(e);                       // which sees that input only
  let n = p.schema().fields().len();                                            // how many columns there are
  match p {                                                                     // what makes them
    LogicalPlan::Projection(x) => at(&x.input, &x.expr[i]),                     // the expression in the select list
    LogicalPlan::SubqueryAlias(x) => column(&x.input, i),                       // a name for a plan
    LogicalPlan::Filter(x) => column(&x.input, i),                              // WHERE drops rows and leaves the columns
    LogicalPlan::Sort(x) => column(&x.input, i),                                // another order
    LogicalPlan::Limit(x) => column(&x.input, i),                               // its rows are a part of the input's
    LogicalPlan::Distinct(Distinct::All(x)) => column(x, i),                    // equal rows become one, of the same type
    LogicalPlan::Aggregate(x) if i + x.aggr_expr.len() >= n =>                  // the aggregates come last
      at(&x.input, &x.aggr_expr[i + x.aggr_expr.len() - n]),                    // counted from the end
    LogicalPlan::Aggregate(x)                                                   // the keys first
      if x.group_expr.len() + x.aggr_expr.len() == n =>                         // when they are plain, not ROLLUP and its like
        at(&x.input, &x.group_expr[i]),                                         // the i-th key
    LogicalPlan::Window(x) if i + x.window_expr.len() >= n =>                   // the windows come last
      at(&x.input, &x.window_expr[i + x.window_expr.len() - n]),                // behind the input's columns
    LogicalPlan::Window(x) => column(&x.input, i),                              // the input's columns come first
    LogicalPlan::Union(x) => x.inputs.iter().map(|q| column(q, i))              // the column in each arm
      .fold(Ty::Other, |a, b| if b > a { b } else { a }),                       // the widest arm
    LogicalPlan::Join(x) if n >= x.left.schema().fields().len() =>              // both sides, left first
      match i.checked_sub(x.left.schema().fields().len()) {                     // which side column i is on
      None => column(&x.left, i),                                               // of the left
      Some(j) if j < x.right.schema().fields().len() => column(&x.right, j),    // of the right
      Some(_) => Ty::Other,                                                     // a mark, which is a boolean
    },                                                                          // a semi join has the columns of one side only
    LogicalPlan::Values(x) if x.values.iter()                                   // VALUES (1.5), (2)
      .any(|r| at(p, &r[i]) == Ty::Num) => Ty::Num,                             // a literal, or an array of them
    LogicalPlan::EmptyRelation(x)                                               // the column of `casts_of`
      if x.schema.field(i).metadata().contains_key(NUMERIC) => Ty::Num,         // with the note on it
    _ => Ty::of(p.schema().field(i).data_type()),                               // a table, or a node that is not followed
  }                                                                             // the caller asks for one column at a time
}                                                                               // it ends at a table, whose types are L's

// ── Rules of both dialects ───────────────────────────────────────────────────

/// A boolean compared with a string literal: the literal is read as a boolean. (The planner does this for numbers.) A text column is not a number.
/// In PostgreSQL text read as a timestamp without a time zone loses its offset, and text read as bytes has two spellings.
fn literals(e: Expr, mode: DialectMode, sc: &Scope) -> DfResult<Expr> {         // comparisons, and casts from text
  let text = |t: &DataType| item(t) == DataType::Utf8                           // text in any form
    && !matches!(t, DataType::List(_));                                         // but not an array of it
  let read = |x: &mut Expr, other: &DataType| -> DfResult<()> {                 // x is compared with something of type other
    if let (Expr::Literal(ScalarValue::Utf8(Some(s)), _), DataType::Boolean) =  // a string for a boolean
      (&*x, other) {                                                            // such as b = 'yes'
      *x = match ScalarValue::Utf8(Some(s.clone()))                             // the literal is replaced
        .cast_to(&DataType::Boolean) {                                          // t, true, yes, on, 1 and their opposites
        Ok(v) => lit(v),                                                        // a boolean from here on
        Err(_) => return                                                        // as PostgreSQL says
          plan_err!("invalid input syntax for type boolean: \"{s}\""),          // for 'maybe'
      };                                                                        // x is replaced
    } else if (other.is_numeric() || *other == DataType::Boolean)               // a number or a boolean on the other side
      && !matches!(x, Expr::Literal(..)) && text(&sc.data(x)) {                 // text that is no literal
      return plan_err!("text cannot be compared with {other}: {x}");            // both dialects refuse it
    } else if mode == DialectMode::Postgres                                     // a timestamp or a date on the other side
      && matches!(other, DataType::Timestamp(_, None) | DataType::Date32)       // without a time zone
      && text(&sc.data(x)) {                                                    // and text on this one
      match x {                                                                 // a constant stays one, for the planner knows 'infinity'
        Expr::Literal(ScalarValue::Utf8(Some(s)), _) =>                         // text in the statement
          *s = udfs::no_zone(s).to_string(),                                    // without the offset
        x => *x = udfs::call("no_zone", vec![std::mem::take(x)]),               // a column needs a function that works on every value
      }                                                                         // text of a timestamp with a zone keeps its offset
    }                                                                           // numbers are read by the planner
    Ok(())                                                                      // x can be compared
  };                                                                            // it changes x in place or refuses the statement
  Ok(match e {                                                                  // text can meet a number here, or become a date
    Expr::Cast(c) if mode == DialectMode::Postgres                              // CAST(x AS bytea)
      && *c.field.data_type() == DataType::Binary && text(&sc.data(&c.expr)) => // of a text
      udfs::call("text_bytes", vec![*c.expr]),                                  // '\x0405' or the letters themselves
    Expr::Cast(mut c) if matches!(c.field.data_type(),                          // CAST(x AS timestamp), or AS date
      DataType::Timestamp(..) | DataType::Date32) => {                          // with a time zone too: `read` leaves that alone
      let t = c.field.data_type().clone();                                      // the type wanted
      read(&mut c.expr, &t)?;                                                   // its text
      Expr::Cast(c)                                                             // cast as before
    }                                                                           // a cast of a number or a date passes `read` unchanged
    Expr::BinaryExpr(mut b) if matches!(b.op,                                   // a comparison
      Operator::Eq | Operator::NotEq                                            // equal or not
        | Operator::Lt | Operator::LtEq | Operator::Gt | Operator::GtEq         // or their order
        | Operator::IsDistinctFrom | Operator::IsNotDistinctFrom) => {          // the two that take null for a value
      let (l, r) = (sc.data(&b.left), sc.data(&b.right));                       // taken first, as `read` changes one side after the other
      read(&mut b.left, &r)?;                                                   // the left side
      read(&mut b.right, &l)?;                                                  // the right side
      Expr::BinaryExpr(b)                                                       // compared as before
    }                                                                           // two texts, or two numbers, compare without help
    Expr::InList(mut l) => {                                                    // x IN (...)
      let t = sc.data(&l.expr);                                                 // the type of x
      l.list.iter_mut().try_for_each(|x| read(x, &t))?;                         // each item
      Expr::InList(l)                                                           // searched as before
    }                                                                           // x itself is never read as the type of an item
    Expr::Between(mut b) => {                                                   // x BETWEEN low AND high
      let t = sc.data(&b.expr);                                                 // the type of x
      read(&mut b.low, &t)?;                                                    // the lower end
      read(&mut b.high, &t)?;                                                   // the upper end
      Expr::Between(b)                                                          // compared as before
    }                                                                           // both ends are read by the type of x
    Expr::Case(mut c) => {                                                      // CASE x WHEN y THEN ...
      if let Some(t) = c.expr.as_ref().map(|x| sc.data(x)) {                    // only the form with x
        c.when_then_expr.iter_mut().try_for_each(|(w, _)| read(w, &t))?;        // each WHEN
      }                                                                         // the other form has conditions
      Expr::Case(c)                                                             // evaluated as before
    }                                                                           // the values behind THEN are not compared with anything
    e => e,                                                                     // no comparison
  })                                                                            // two values do not meet here
}                                                                               // the planner adds its own casts later

/// A function of a symbol column answers with a dictionary; one of numbers, as from length, becomes a plain column.
fn plain(e: Expr, sc: &Scope) -> Expr {                                         // text stays a dictionary
  // Asking for the type at every step of a long chain would take a time that grows with the square of its length.
  if !matches!(e, Expr::ScalarFunction(_)) { return e; }                        // a column keeps the type of its table
  match sc.data(&e) {                                                           // what the function answers with
    DataType::Dictionary(_, v) if v.is_numeric() => cast(e, *v),                // plain numbers, for arithmetic does not know a dictionary
    _ => e,                                                                     // text, a date, or a plain column of numbers
  }                                                                             // an array of numbers has no dictionary around it
}                                                                               // the planner then compares numbers with numbers

/// A date plus or minus an interval is a timestamp: the engine would keep a date and drop the hours. ClickHouse keeps the date for whole days and months.
fn moment(e: Expr, mode: DialectMode, sc: &Scope) -> Expr {                     // before the planner fixes the type
  let Expr::BinaryExpr(mut b) = e else { return e };                            // arithmetic only
  if !matches!(b.op, Operator::Plus | Operator::Minus) {                        // sums and differences only
    return Expr::BinaryExpr(b); }                                               // any other operator stays
  let whole = |x: &Expr| mode == DialectMode::ClickHouse && matches!(x,         // whole days or months
    Expr::Literal(ScalarValue::IntervalMonthDayNano(Some(i)), _)                // known from the text, so the type does not depend on the data
      if i.nanoseconds == 0);                                                   // no hours in it
  let span = |x: &Expr, t: &DataType|                                           // an interval that needs the hours
    matches!(t, DataType::Interval(_)) && !whole(x);                            // which a date cannot hold
  // The right side decides whether the left is asked: that may be a long chain, whose type takes a walk.
  let r = sc.data(&b.right);                                                    // the type of the right side
  let side = if span(&b.right, &r) && sc.data(&b.left) == DataType::Date32 {    // date + interval, date - interval
    &mut b.left }                                                               // the date is on the left
    else if r == DataType::Date32 && b.op == Operator::Plus                     // interval + date
      && span(&b.left, &sc.data(&b.left)) { &mut b.right }                      // the date is on the right
    else { return Expr::BinaryExpr(b) };                                        // anything else stays
  **side = cast(std::mem::take(&mut **side),                                    // the date
    DataType::Timestamp(TimeUnit::Nanosecond, None));                           // midnight of that day
  Expr::BinaryExpr(b)                                                           // the planner does the rest
}                                                                               // date - date has no interval and stays a count of days

/// Text made from a float: the digits of the dialect (565, not 565.0), in CAST, || and concat.
fn float_text(mut e: Expr, mode: DialectMode, sc: &Scope) -> DfResult<Expr> {   // before the planner adds its own cast
  let text = |x: &mut Expr| {                                                   // x is about to become text
    let t = sc.ty(x);                                                           // PostgreSQL's type
    if mode == DialectMode::Postgres                                            // PostgreSQL shows only the digits that count
      && sc.data(x) == DataType::Decimal128(38, 10) {                           // a plain numeric, held with ten decimals
      let s = cast(std::mem::take(x), DataType::Utf8);                          // 1.0000000000
      *x = rtrim(vec![rtrim(vec![s, lit("0")]), lit(".")]);                     // 1
      return;                                                                   // it is text
    }                                                                           // any other scale shows its zeros, as PostgreSQL does
    let f = match mode {                                                        // which digits
      _ if !matches!(sc.data(x), DataType::Float32 | DataType::Float64) =>      // not a float
        return,                                                                 // the planner's own cast will do
      DialectMode::ClickHouse => "ch_text",                                     // ClickHouse's
      DialectMode::Postgres if t == Ty::Num => "numeric_text",                  // never an exponent
      DialectMode::Postgres => "pg_text",                                       // the shortest that reads back
    };                                                                          // the name of the function
    *x = udfs::call(f, vec![std::mem::replace(x, lit(0i64))]);                  // around x
  };                                                                            // a value that is no float is left alone
  match &mut e {                                                                // a float turns into text in three ways
    Expr::Cast(c) if matches!(c.field.data_type(),                              // CAST(x AS text)
      DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View) =>             // text in any form
      text(&mut c.expr),                                                        // x as text, so the cast has nothing left to do
    Expr::BinaryExpr(b) if b.op == Operator::StringConcat => {                  // x || y
      text(&mut b.left); text(&mut b.right); }                                  // both sides
    Expr::ScalarFunction(f)                                                     // concat(x, y)
      if matches!(f.func.name(), "concat" | "concat_ws" | "tostring") =>        // and toString(x)
      f.args.iter_mut().for_each(text),                                         // every argument
    _ => {}                                                                     // no text is made
  }                                                                             // other functions of text get a float through the planner's cast
  Ok(e)                                                                         // changed or not
}                                                                               // ClickHouse and PostgreSQL differ only in the digits

// ── PostgreSQL ───────────────────────────────────────────────────────────────

/// Arithmetic on numeric constants and results is decimal: 0.1 + 0.2 is 0.3. CAST(x AS numeric) keeps the 15 digits a double has.
fn exact(e: Expr, sc: &Scope) -> DfResult<Expr> {                               // numeric values held in a float
  Ok(match e {                                                                  // two places
    Expr::BinaryExpr(b) if matches!(b.op,                                       // + - * with a numeric on each side
      Operator::Plus | Operator::Minus | Operator::Multiply)                    // sums, differences and products
      && sc.ty(&b.right) == Ty::Num && sc.ty(&b.left) == Ty::Num                // that stand for numerics
      && sc.data(&b.left) == DataType::Float64                                  // and are floats
      && sc.data(&b.right) == DataType::Float64 =>                              // on both sides
      udfs::arith(*b.left, b.op, *b.right),                                     // without the binary dust
    Expr::Cast(c) if matches!(c.field.data_type(), DataType::Decimal128(..))    // CAST(x AS numeric)
      && matches!(sc.data(&c.expr), DataType::Float32 | DataType::Float64) => { // a float to numeric
      let x = if sc.ty(&c.expr) == Ty::Num { *c.expr }                          // it stands for a numeric already
        else { udfs::call("float_numeric", vec![*c.expr]) };                    // its decimal digits
      match c.field.data_type() {                                               // with or without a scale
        DataType::Decimal128(38, 10) => x,                                      // plain numeric, as the planner writes it: no digit is cut
        DataType::Decimal128(p, s) => cast(                                     // numeric(p, s)
          udfs::call("round_numeric", vec![x, lit(*s as i64)]),                 // rounded to s digits
          DataType::Decimal128(*p, *s)),                                        // and held as a decimal
        _ => unreachable!(),                                                    // the guard admits nothing else
      }                                                                         // the precision p is checked by the cast itself
    }                                                                           // the value left its float before it was cut
    e => e,                                                                     // a decimal stays exact without help
  })                                                                            // division and % have rules of their own
}                                                                               // an integer beside a numeric is cast by the planner

/// extract and date_part: the planner cuts the second, and gives a difference of timestamps as its whole length in the unit.
/// PostgreSQL answers seconds with their fraction, and the hours, minutes and seconds beside the whole days.
fn parts(e: Expr, sc: &Scope) -> DfResult<Expr> {                               // date_part('hour', x)
  let Expr::ScalarFunction(mut f) = e else { return Ok(e) };                    // other expressions stay
  let (Some(part), Some(x)) = (match f.args.first() {                           // the part wanted, and of what
    Some(Expr::Literal(p, _)) if f.name() == "date_part" =>                     // extract is planned as date_part
      p.try_as_str().flatten().map(str::to_ascii_lowercase),                    // HOUR is hour
    _ => None }, f.args.get(1))                                                 // any other function has no part
    else { return Ok(Expr::ScalarFunction(f)) };                                // and stays
  let long = matches!(sc.data(x), DataType::Duration(_));                       // a difference
  let unit: i64 = match part.trim_end_matches('s') {                            // in nanoseconds, and only for the parts that differ
    "second" if long || matches!(sc.data(x),                                    // the seconds of the minute
      DataType::Timestamp(..) | DataType::Time64(_)) => 1_000_000_000,          // with the fraction
    "millisecond" if long || matches!(sc.data(x),                               // the same in thousandths
      DataType::Timestamp(..) | DataType::Time64(_)) => 1_000_000,              // of the seconds, with the fraction
    "minute" if long => 60_000_000_000,                                         // of the hour
    "hour" if long => 3_600_000_000_000,                                        // of the day
    "day" | "epoch" => return Ok(Expr::ScalarFunction(f)),                      // whole days, or all of it in seconds
    _ if long => return plan_err!("extract({part} ..) of a difference of \
      timestamps is not supported: take day, hour, minute, second, \
      millisecond or epoch"),                                                   // it would be the whole length too
    _ => return Ok(Expr::ScalarFunction(f)),                                    // a part of a date or a time
  };                                                                            // seconds go on with their fraction, longer units as integers
  f.args[0] = lit("nanosecond");                                                // the second and its fraction, or the whole difference
  let ns = Expr::ScalarFunction(f);                                             // a bigint
  Ok(match unit {                                                               // which of them
    1_000_000 | 1_000_000_000 => udfs::call("to_numeric", vec![                 // seconds or milliseconds
      cast(ns % lit(60_000_000_000i64), DataType::Float64)                      // what is beyond the whole minutes
        / lit(unit as f64)]),                                                   // 9.25
    3_600_000_000_000 => ns / lit(unit) % lit(24i64),                           // beside the days
    _ => ns / lit(unit) % lit(60i64),                                           // beside the hours
  })                                                                            // % keeps the sign, so a negative difference has negative parts
}                                                                               // the name of the column stays extract(..)

/// sqrt, ln and their like take a double precision in PostgreSQL, and so does arithmetic of a real with another type:
/// the engine would compute a real in 4 bytes.
fn wide(e: Expr, sc: &Scope) -> Expr {                                          // sqrt(2::real) is 1.4142135623730951
  const REAL: [&str; 24] = [                                                    // the ones with a form for 4 bytes
    "sqrt", "cbrt", "exp", "ln", "log", "log2", "log10", "power",               // roots, powers and logarithms
    "sin", "cos", "tan", "cot", "asin", "acos", "atan", "atan2",                // angles
    "sinh", "cosh", "tanh", "asinh", "acosh", "atanh",                          // hyperbolic
    "degrees", "radians"];                                                      // units of angles
  match e {                                                                     // a function of the list, or arithmetic with a real
    Expr::ScalarFunction(mut f) if REAL.contains(&f.name()) => {                // of numbers
      f.args = f.args.into_iter().map(|a|                                       // the base of a logarithm too
        if sc.data(&a) == DataType::Float32 { cast(a, DataType::Float64) }      // a real as a double
        else { a }).collect();                                                  // any other type as it is
      if ["ln", "log", "log2", "log10"].contains(&f.name()) {                   // a logarithm
        f.args = f.args.into_iter()                                             // the number, and the base when there is one
          .map(|a| udfs::call("above_zero", vec![a])).collect(); }              // PostgreSQL refuses the logarithm of anything else
      Expr::ScalarFunction(f)                                                   // the same function
    }                                                                           // ceil and round of a real have rules elsewhere
    Expr::BinaryExpr(mut b) if matches!(b.op,                                   // a real beside a wider or an exact number
      Operator::Plus | Operator::Minus                                          // of a real and another number
        | Operator::Multiply | Operator::Divide) => {                           // all four operators
      let four = [&b.left, &b.right].map(|x| sc.data(x) == DataType::Float32);  // which is the real
      if four[0] != four[1] {                                                   // two reals stay real
        let x = if four[0] { &mut b.left } else { &mut b.right };               // the real
        **x = cast(std::mem::take(&mut **x), DataType::Float64);                // 7 * 0.1::real is 0.7000000104308128
      }                                                                         // real with real is computed in 4 bytes, as in PostgreSQL
      Expr::BinaryExpr(b)                                                       // the same operator
    }                                                                           // a comparison of a real is not touched
    e => e,                                                                     // no function of the list and no arithmetic
  }                                                                             // a cast to a real by the user stays a real
}                                                                               // later rules see doubles where PostgreSQL has them

/// Rule 1, overflow: + - * on integers and sum are checked, and an integer literal is as narrow as PostgreSQL's.
fn overflow(e: Expr, sc: &Scope) -> DfResult<Expr> {                            // the answer is an error, never a wrapped number
  Ok(match e {                                                                  // arithmetic and sum
    Expr::BinaryExpr(b) if matches!(b.op,                                       // the operators that can overflow
      Operator::Plus | Operator::Minus | Operator::Multiply) => {               // for every type of number
      let (l, r) = (sc.ty(&b.left), sc.ty(&b.right));                           // PostgreSQL's, as a literal such as 1 is narrower there
      match (l.int(), r.int()) {                                                // are both integers
        (Some(lt), Some(rt)) => {                                               // the only case that is checked for overflow
          let t = if l > r { lt } else { rt };                                  // the wider one
          let back = BinaryTypeCoercer::new(                                    // the planner's own type
            &sc.data(&b.left), &b.op, &sc.data(&b.right)).get_result_type()?;   // which the rest of the plan expects
          let left = match *b.left {                                            // a + b, when this is a + b + c
            Expr::Cast(c) if udfs::int_arith(&c.expr) == Some(&t) => *c.expr,   // goes on in the same type
            x => cast(x, t.clone()),                                            // any other operand
          };                                                                    // the cast between two steps would hide the chain
          cast(udfs::arith(left, b.op, cast(*b.right, t)), back)                // checked, then as before
        }                                                                       // the cast around it is what the next + looks for
        _ => Expr::BinaryExpr(b),                                               // floats, dates, numerics
      }                                                                         // `t` is the type whose limits are checked
    }                                                                           // a sum of many terms is checked at each step
    Expr::AggregateFunction(mut a) if a.func.name() == "sum"                    // a sum
      && a.params.args.iter().all(|x| sc.ty(x).int().is_some()) => {            // of integers
      a.func = udfs::checked_sum();                                             // the same sum with a wider state
      Expr::AggregateFunction(a)                                                // under the same name
    }                                                                           // the sum of numerics or floats cannot wrap
    Expr::WindowFunction(w) if w.fun.name() == "sum" && !w.params.distinct      // the same over a window
      && w.params.args.iter().all(|x| sc.ty(x).int().is_some()) => {            // of integers too
      Expr::WindowFunction(Box::new(WindowFunction {                            // another function in the same place
        fun: WindowFunctionDefinition::AggregateUDF(udfs::checked_sum()),       // the checked sum
        params: w.params }))                                                    // with the same frame
    }                                                                           // sum(DISTINCT ..) OVER is left to the planner
    e => e,                                                                     // nothing that can overflow
  })                                                                            // a division never overflows but for the smallest integer by -1
}                                                                               // - x on the smallest integer is not checked here

// Rule 2, 1.0/0 answers 0w, and rule 3, date - date is a count of days, are what the planner does already: tests hold them.

/// Rule 4, division: integers truncate; when one side is numeric (sum of a bigint, avg, a literal with a point) or a float nothing is cut.
fn divide(e: Expr, sc: &Scope) -> DfResult<Expr> {                              // by PostgreSQL's types, not by the planner's
  let float = |x: Box<Expr>| Box::new(match sc.ty(&x) {                         // a side as a float
    _ if sc.data(&x).is_floating() => *x,                                       // it is one
    Ty::F4 | Ty::F8 => cast(*x, DataType::Float64),                             // ceil of an integer
    _ => udfs::call("to_numeric", vec![cast(*x, DataType::Float64)]),           // a float that counts as numeric
  });                                                                           // a side that is a float already gets no second cast
  Ok(match e {                                                                  // one operator
    Expr::BinaryExpr(b) if b.op == Operator::Divide =>                          // a / b
      match (sc.ty(&b.left), sc.ty(&b.right)) {                                 // PostgreSQL decides, not the type of the data
      (l, r) if l != Ty::Other && r != Ty::Other                                // two numbers
        && (l >= Ty::Num || r >= Ty::Num) =>                                    // at least one that is no integer
        Expr::BinaryExpr(BinaryExpr::new(                                       // the same division
          float(b.left), Operator::Divide, float(b.right))),                    // as floats
      _ => Expr::BinaryExpr(b),                                                 // integers, or no numbers
    },                                                                          // 5 / 2 is 2, sum(k) / 2 is not cut
    Expr::BinaryExpr(b) if b.op == Operator::Modulo                             // a % b
      && [&b.left, &b.right].iter().all(|x|                                     // both exact numbers in PostgreSQL
        ![Ty::Other, Ty::F4, Ty::F8].contains(&sc.ty(x)))                       // integers or numerics
      && [&b.left, &b.right].iter().any(|x| sc.data(x).is_floating()) =>        // numerics held in floats
      udfs::call("mod_numeric", vec![*float(b.left), *float(b.right)]),         // 0.3 % 0.1 is 0
    e => e,                                                                     // not a division
  })                                                                            // % of integers or of doubles is the planner's
}                                                                               // a / 0 stays the planner's: an infinity, or an error

/// Rule 5, round: double precision goes half to even, numeric half away from zero.
fn round(e: Expr, sc: &Scope) -> DfResult<Expr> {                               // integers and decimals are left to the planner
  Ok(match e {                                                                  // round, and trunc where digits matter
    Expr::ScalarFunction(f) if f.func.name() == "round"                         // round(x) or round(x, n)
      && !f.args.is_empty()                                                     // round() is refused by the planner
      && matches!(sc.data(&f.args[0]),                                          // by the type of x
        DataType::Float32 | DataType::Float64) => {                             // of an integer the planner's round is right
      let name = if sc.ty(&f.args[0]) == Ty::Num { "round_numeric" }            // half away from zero
        else { "round_even" };                                                  // half to even
      udfs::call(name, digits(f.args))                                          // with its number of digits
    }                                                                           // the answer is a float again, as numerics are held here
    Expr::ScalarFunction(f) if f.func.name() == "trunc"                         // trunc(x) or trunc(x, n)
      && (f.args.len() == 2                                                     // with digits only a numeric has it
        || f.args.first().is_some_and(|x| sc.ty(x) == Ty::Num))                 // without them a double is cut by the planner
      && matches!(sc.data(&f.args[0]), DataType::Float32 | DataType::Float64) =>// held in a float
      udfs::call("trunc_numeric", digits(f.args)),                              // trunc(0.29, 2) is 0.29, trunc(1.15 * 100) is 115
    e => e,                                                                     // not a round
  })                                                                            // a real answers as a double, as PostgreSQL's round does
}                                                                               // round(x) and round(x, 0) are the same call

fn digits(mut args: Vec<Expr>) -> Vec<Expr> {                                   // the arguments of a round
  if args.len() == 1 { args.push(lit(0i64)); }                                  // to a whole number unless told otherwise
  args                                                                          // x and the digits
}                                                                               // round_even, round_numeric and trunc_numeric are defined with two arguments

fn item(t: &DataType) -> DataType {                                             // the type of the values, in an array, a dictionary or alone
  match t {                                                                     // open what holds other values
    DataType::List(f) => item(f.data_type()),                                   // an array, or an array of arrays
    DataType::Dictionary(_, v) => item(v),                                      // symbols are a dictionary of texts
    DataType::LargeUtf8 | DataType::Utf8View => DataType::Utf8,                 // text in any form is text
    t => t.clone() }                                                            // a plain type
}                                                                               // only the innermost type is asked for by the casts

/// A cast to an integer rounds as `round` does, and does not cut. So do the items of an array.
/// A cast to a float does not make infinity or zero of another number.
fn casts(e: Expr, sc: &Scope) -> DfResult<Expr> {                               // from a float or a decimal
  Ok(match e {                                                                  // five kinds of cast need help
    Expr::Cast(mut c) if c.field.data_type().is_integer()                       // CAST(x AS int)
      && matches!(sc.ty(&c.expr), Ty::Num | Ty::F4 | Ty::F8)                    // of a number with a fraction
      && !sc.data(&c.expr).is_integer() => {                                    // held as one: a fraction may be lost
      let x = *c.expr;                                                          // the value
      c.expr = Box::new(match sc.ty(&x) {                                       // rounded by its type
        Ty::Num if sc.data(&x) != DataType::Float64 => round_decimal(vec![x]),  // a decimal
        Ty::Num => udfs::call("round_numeric", digits(vec![x])),                // a numeric in a float
        _ => udfs::call("round_even", digits(vec![x])),                         // a real or a double: 2.5 becomes 2
      });                                                                       // cut to whole numbers, so the cast loses nothing
      Expr::Cast(c)                                                             // now exact, or an error when out of range
    }                                                                           // a boolean or text goes through the planner's cast
    Expr::Cast(c) if matches!((sc.data(&c.expr), c.field.data_type()),          // ARRAY[1, 2]::int[][]
      (DataType::List(f), DataType::List(t))                                    // from array to array
        if !matches!(f.data_type(), DataType::Null | DataType::List(_))         // of plain values
          && matches!(t.data_type(), DataType::List(_))) =>                     // to one of arrays
      return plan_err!("a list cannot be cast to a list of lists: \
        write one [] after the type"),                                          // each value would become a list
    Expr::Cast(c) if matches!((sc.data(&c.expr), c.field.data_type()),          // ARRAY[1.5, 2]::text[]
      (DataType::List(f), DataType::List(t))                                    // both are arrays
        if item(f.data_type()).is_floating()                                    // a decimal prints its digits right without help
          && item(t.data_type()) == DataType::Utf8) =>                          // their digits would be those of the engine
      return plan_err!("an array of floats cannot be cast to text[]: \
        cast each value where the array is made"),                              // 2 would be 2.0
    Expr::Cast(mut c) if matches!((sc.data(&c.expr), c.field.data_type()),      // ARRAY[1.5, 2.5]::int[]
      (DataType::List(f), DataType::List(t))                                    // again two arrays
        if item(t.data_type()).is_integer() && matches!(                        // to integers
          Ty::of(&item(f.data_type())), Ty::Num | Ty::F4 | Ty::F8)) => {        // from numbers with a fraction
      c.expr = Box::new(udfs::call("round_items", vec![                         // the same for the items of an array
        lit(sc.ty(&c.expr) == Ty::Num), *c.expr]));                             // by the kind of its items
      Expr::Cast(c)                                                             // now exact
    }                                                                           // nulls among the items stay nulls
    Expr::Cast(c) if matches!(                                                  // a cast to a real or a double
      (item(&sc.data(&c.expr)), item(c.field.data_type())),                     // from f to t, also in arrays
      (f, t) if t.is_floating() && f != t && (f == DataType::Utf8               // from text
        || (t == DataType::Float32 && Ty::of(&f) >= Ty::Num))) => {             // or to a real: a value may be too large or too small
      let null = ScalarValue::try_from(c.field.data_type())?;                   // it stands for the type
      // It casts and compares: a second copy of the value would double the tree at every cast inside.
      udfs::call("in_range", vec![*c.expr, lit(null)])                          // an error for a value that the type cannot hold
    }                                                                           // a wider float holds every value, so no check is made
    e => e,                                                                     // any other cast
  })                                                                            // TRY_CAST is another node: it answers null, not an error
}                                                                               // the value under the cast was rewritten before

// ── ClickHouse: the same five, by its documentation ──────────────────────────

/// Rule 1: arithmetic on narrow integers has a wider result; 64 bits wrap, which is what the planner and L do.
fn ch_widen(e: Expr, sc: &Scope) -> DfResult<Expr> {                            // Int32 * Int32 is an Int64
  Ok(match e {                                                                  // three operators
    Expr::BinaryExpr(b) if matches!(b.op,                                       // + - * of two integers
      Operator::Plus | Operator::Minus | Operator::Multiply)                    // the ones that can overflow
      && [&b.left, &b.right].iter().all(|x|                                     // both sides
        matches!(Ty::of(&sc.data(x)), Ty::I2 | Ty::I4)) => {                    // narrower than 64 bits
      Expr::BinaryExpr(BinaryExpr::new(                                         // the same operator
        Box::new(cast(*b.left, DataType::Int64)), b.op,                         // on two bigints
        Box::new(cast(*b.right, DataType::Int64))))                             // so in 64 bits
    }                                                                           // so 2147483647 + 1 is 2147483648
    e => e,                                                                     // other types, or one side of 64 bits
  })                                                                            // division is a Float64 in any case, see ch_divide
}                                                                               // Int64 wraps, as ClickHouse documents

// Rules 2 and 3: 1/0 is inf because every division is one of floats (below), and a difference of dates is a number of days.

/// Rule 4: a / b is always a Float64; intDiv is the other one.
fn ch_divide(e: Expr, sc: &Scope) -> DfResult<Expr> {                           // whatever the types are
  Ok(match e {                                                                  // one operator
    Expr::ScalarFunction(f) if f.name() == "sqrt" => udfs::call("root", f.args),// nan below zero, as its logarithm
    Expr::BinaryExpr(b) if b.op == Operator::Divide                             // a / b
      && sc.data(&b.left).is_numeric()                                          // a date divided has no meaning, so leave it for the error
      && sc.data(&b.right).is_numeric() => {                                    // text on the right is refused by the planner too
      Expr::BinaryExpr(BinaryExpr::new(                                         // the same division
        Box::new(cast(*b.left, DataType::Float64)), Operator::Divide,           // of two floats
        Box::new(cast(*b.right, DataType::Float64))))                           // so 7 / 2 is 3.5
    }                                                                           // a date or an interval divided is left to the planner
    e => e,                                                                     // neither a root nor a division
  })                                                                            // intDiv and modulo keep integers
}                                                                               // intDiv is a function, and no operator comes from it

/// Rule 5: round of a float is the banker's rounding.
fn ch_round(e: Expr, sc: &Scope) -> DfResult<Expr> {                            // a literal with a point is a float here
  Ok(match e {                                                                  // integers and decimals are the planner's to round
    Expr::ScalarFunction(f) if f.func.name() == "round"                         // the same call
      && !f.args.is_empty()                                                     // the planner refuses round()
      && matches!(sc.data(&f.args[0]),                                          // by the type of x
        DataType::Float32 | DataType::Float64) => {                             // ClickHouse's Decimal is not one of them
      udfs::call("round_even", digits(f.args))                                  // half to even
    }                                                                           // an integer has no fraction to round
    e => e,                                                                     // not a round
  })                                                                            // ceil and floor need no rule
}                                                                               // `digits` adds the 0 that ClickHouse assumes

/// A null in the set is ignored (transform_null_in is off): it cannot make NOT IN unknown. For a null on the left the answer is null.
fn ch_in(e: Expr) -> DfResult<Expr> {                                           // a list or a subquery
  Ok(match e {                                                                  // two forms
    Expr::InList(mut l) => {                                                    // x IN (1, NULL)
      l.list.retain(|x| !matches!(x, Expr::Literal(v, _) if v.is_null()));      // without the nulls
      if l.list.is_empty() { binary_expr(                                       // an empty list holds nothing
        l.expr.as_ref().clone(),                                                // x beside itself: null for a null x
        if l.negated { Operator::Eq } else { Operator::NotEq }, *l.expr) }      // true for NOT IN, false for IN
        else { Expr::InList(l) }                                                // something is left to look for
    }                                                                           // IN with one item less asks the same question
    Expr::InSubquery(mut s) => {                                                // x IN (SELECT ...)
      let col = Expr::from(s.subquery.subquery.schema().qualified_field(0));    // its only column
      s.subquery.subquery = Arc::new(LogicalPlan::Filter(Filter::try_new(       // without the nulls
        col.is_not_null(), Arc::clone(&s.subquery.subquery))?));                // around the query
      when(s.expr.as_ref().clone().is_not_null(),                               // only for an x that has a value
        Expr::InSubquery(s)).end()?                                             // no row is searched for a null
    }                                                                           // a null x gives null, as WHEN without ELSE does
    e => e,                                                                     // no IN
  })                                                                            // a comparison with = never comes here
}                                                                               // a tuple on the left has no rule here

/// concat of a null is null in ClickHouse. The engine leaves the null out.
fn strict(e: Expr) -> DfResult<Expr> {                                          // the arguments are texts by now
  let Expr::ScalarFunction(f) = &e else { return Ok(e) };                       // a call
  if !matches!(f.func.name(), "concat" | "concat_ws") { return Ok(e); }         // of these two
  let there = f.args.iter()                                                     // the arguments to test: constants need none
    .filter(|x| !matches!(x, Expr::Literal(v, _) if !v.is_null()))              // that may be null
    .map(|x| x.clone().is_not_null()).reduce(Expr::and);                        // all of them have a value
  match there { Some(all) => when(all, e).end(), None => Ok(e) }                // null when one is
}                                                                               // with constants alone nothing can be null

/// An aggregate is named after its argument without the casts, so sum(k) and sum(CAST(k AS real)) would clash: name the cast.
pub fn name_casts(args: &mut [Expr]) {                                          // called while the text is planned
  for a in args {                                                               // sum has one, corr has two
    if a.exists(|x| Ok(matches!(x, Expr::Cast(_) | Expr::TryCast(_))))          // is there a cast in it
      .unwrap_or(false) {                                                       // the look itself cannot fail
      let name = a.to_string();                                                 // as it is written out, with the cast
      *a = Expr::Alias(Alias::new(                                              // under that name
        std::mem::replace(a, lit(0i64)), None::<TableReference>, name));        // of no table
    }                                                                           // others keep theirs
  }                                                                             // next argument
}                                                                               // so the two sums get different names
