//! PostgreSQL (`pg`) and ClickHouse (`ch`) SQL parser, AST normalizer, and
//! DDL/DML/metadata classifier built on `sqlparser`'s `Visit` / `VisitMut`.

use arrow::compute::kernels::cast_utils::string_to_timestamp_nanos;             // a time with its offset
use arrow::temporal_conversions::timestamp_ns_to_datetime;                      // and back to text
use sqlparser::ast::{                                                           // the tree the parser builds from a statement
  self, ArrayElemTypeDef, BinaryOperator, ColumnOption, CreateTableOptions,     // array types, operators, the options of columns and tables
  DataType, DuplicateTreatment, Expr, Function,                                 // types, DISTINCT in a call, expressions, functions
  FunctionArg, FunctionArgExpr, FunctionArgumentList, FunctionArguments, Ident, // the arguments of a call, and one name
  LimitClause, ObjectName,                                                      // LIMIT and OFFSET, and a name with its schema
  ObjectNamePart, ObjectType, OneOrManyWithParens, OrderBy, OrderByExpr, Query, // parts of a name, DROP's kinds, ORDER BY, a whole query
  Select,                                                                       // one SELECT with its clauses
  SelectItem, SetExpr, SqlOption, Statement, TableConstraint, TableFactor,      // the select list, set operations, options, constraints, FROM
  TableObject, TableWithJoins,                                                  // the target of an INSERT, a table with its joins
  Value, Visit, VisitMut, Visitor, VisitorMut, WindowType,                      // literals, the walks over the tree, and what OVER names
};                                                                              // only what this file matches on; the rest goes by ast::
use sqlparser::ast::ExactNumberInfo::PrecisionAndScale;                         // numeric(p, s)
use crate::rewrite::halve;                                                      // many values into one
use crate::run::{levels, MAX_LEVELS};                                           // how long a statement may be
use sqlparser::dialect::{ClickHouseDialect, Dialect, PostgreSqlDialect};        // the syntax rules of the two dialects
use sqlparser::keywords::Keyword;                                               // the words of SQL
use sqlparser::parser::{Parser, ParserError};                                   // the parser, and what it says when it fails
use sqlparser::tokenizer::{Token, TokenWithSpan, Tokenizer};                    // the text in pieces, with their places
use std::collections::HashSet;                                                  // names, each kept once
use std::ops::ControlFlow;                                                      // how a walk over the tree goes on or stops

#[derive(Copy, Clone, Debug, Eq, PartialEq)]                                    // a small value: copied, compared and printed freely
pub enum DialectMode {                                                          // the SQL dialect a statement is written in
  Postgres = 0,                                                                 // `pg in L
  ClickHouse = 1,                                                               // `ch in L
}                                                                               // more dialects would need a parser of their own

impl DialectMode {                                                              // between a dialect and its name in L
  pub fn from_name(name: &str) -> Result<Self, String> {                        // the first argument of every .sql call
    match name.to_ascii_lowercase().as_str() {                                  // letter case does not matter
      "" | "pg" | "postgres" | "postgresql" | "ansi" => Ok(Self::Postgres),     // PostgreSQL is also the default
      "ch" | "clickhouse" => Ok(Self::ClickHouse),                              // the short name and the full one
      other => Err(format!(                                                     // any other name is refused, not guessed
        "unknown SQL dialect '{other}' (expected `pg or `ch)"                   // what may be written instead
      )),                                                                       // the caller adds where in the call it was
    }                                                                           // every name leads to a dialect or to the refusal
  }                                                                             // the text of the statement was not looked at yet

  pub fn as_str(self) -> &'static str {                                         // the name to show in reports
    match self {                                                                // always the short name
      Self::Postgres => "pg",                                                   // PostgreSQL's
      Self::ClickHouse => "ch",                                                 // ClickHouse's
    }                                                                           // no other dialect can exist
  }                                                                             // statistics and .sql.explain use the same word
}                                                                               // from_name takes what as_str gives

pub const RW_SETTINGS: u64 = 1 << 0;                                            // a SETTINGS clause was removed
pub const RW_FORMAT: u64 = 1 << 1;                                              // a FORMAT clause was removed
pub const RW_PREWHERE: u64 = 1 << 2;                                            // PREWHERE became part of WHERE
pub const RW_LIMIT_BY: u64 = 1 << 3;                                            // LIMIT n BY became a row_number() filter
pub const RW_COMBINATOR_IF: u64 = 1 << 4;                                       // an -If function such as sumIf became FILTER (WHERE ..)
pub const RW_COMBINATOR_DISTINCT: u64 = 1 << 5;                                 // a -Distinct function became f(DISTINCT x)
pub const RW_PARAM_QUANTILE: u64 = 1 << 6;                                      // quantile(0.5)(x) became a call with two arguments
pub const RW_CH_TYPES: u64 = 1 << 7;                                            // a ClickHouse type name became a standard one
pub const RW_CH_IF_FUNC: u64 = 1 << 8;                                          // if and multiIf became CASE
pub const RW_CH_ALIAS: u64 = 1 << 9;                                            // a function goes by its name in the engine

pub fn rewrite_names(bits: u64) -> Vec<&'static str> {                          // what was rewritten, in words, for .sql.explain
  [                                                                             // each bit and the word for it
    (RW_SETTINGS, "settings"),                                                  // SETTINGS name = value
    (RW_FORMAT, "format"),                                                      // FORMAT name
    (RW_PREWHERE, "prewhere"),                                                  // the filter in front of WHERE
    (RW_LIMIT_BY, "limit_by"),                                                  // n rows for each key
    (RW_COMBINATOR_IF, "combinator_if"),                                        // countIf, sumIf and the like
    (RW_COMBINATOR_DISTINCT, "combinator_distinct"),                            // sumDistinct and the like
    (RW_PARAM_QUANTILE, "param_quantile"),                                      // the level of a quantile in brackets of its own
    (RW_CH_TYPES, "ch_types"),                                                  // Int64, String, DateTime and the like
    (RW_CH_IF_FUNC, "ch_if"),                                                   // if(c, a, b) and multiIf(..)
    (RW_CH_ALIAS, "ch_alias"),                                                  // a function under another name
  ]                                                                             // a new RW_ bit needs its row here
  .into_iter()                                                                  // one after the other
  .filter_map(|(b, n)| (bits & b != 0).then_some(n))                            // keep the words whose bit is set
  .collect()                                                                    // in the order above
}                                                                               // empty when the text needed no rewrite

#[derive(Clone, Debug, Default)]                                                // empty until a CREATE TABLE fills it
pub struct CreateTableMeta {                                                    // what CREATE TABLE says that the engine's plan does not keep
  pub name: String,                                                             // the new table
  pub or_replace: bool,                                                         // OR REPLACE: an old table gives way
  pub if_not_exists: bool,                                                      // IF NOT EXISTS: an old table stays, without an error
  pub primary_keys: Vec<String>,                                                // the key columns, which make a keyed table in L
  pub guid_cols: HashSet<String>,                                               // the UUID columns, which L stores as guid
  pub order_by: Vec<String>,                                                    // the sort columns, first one first
}                                                                               // a statement of another kind has none of this

#[derive(Clone, Debug)]                                                         // kept with the parsed statement
pub enum StmtKind {                                                             // what a statement does, for those handled outside the engine
  Query,                                                                        // a query, or anything else the engine plans itself
  Describe(String),                                                             // DESCRIBE, with the name of the table
  DropTable {                                                                   // DROP TABLE a, b
    names: Vec<String>,                                                         // the tables to remove
    if_exists: bool,                                                            // IF EXISTS: a missing table is no error
  },                                                                            // without IF EXISTS, one missing table stops all
  DropView {                                                                    // DROP VIEW a, b
    names: Vec<String>,                                                         // the views to remove
    if_exists: bool,                                                            // IF EXISTS: a missing view is no error
  },                                                                            // a table of that name is refused, not dropped
  CreateView {                                                                  // CREATE VIEW name AS query
    name: String,                                                               // the new view
    or_replace: bool,                                                           // OR REPLACE: an old view gives way
    if_not_exists: bool,                                                        // IF NOT EXISTS: an old view stays, without an error
    query_sql: String,                                                          // its query as text, planned again at each use
  },                                                                            // the text carries the dialect it was written in
  Insert {                                                                      // INSERT INTO table [(columns)] source
    table: String,                                                              // where the rows go
    columns: Vec<String>,                                                       // the columns named, none for all of them
    overwrite: bool,                                                            // OVERWRITE: the new rows replace the old
    source: String,                                                             // the query that makes the rows
  },                                                                            // an UPDATE or DELETE is no kind of its own: the planner sees it
}                                                                               // whatever is not here goes to the planner as a query

#[derive(Clone, Debug)]                                                         // copied when a report needs it
pub struct ParsedSql {                                                          // one statement, parsed and rewritten for the planner
  pub normalized: String,                                                       // its text in PostgreSQL's syntax, whatever the dialect was
  pub tables: Vec<String>,                                                      // the tables and views it reads, each once
  pub rewrites: u64,                                                            // which ClickHouse forms were rewritten, as RW_ bits
  pub kind: StmtKind,                                                           // what it does
  pub ct_meta: Option<CreateTableMeta>,                                         // the details of a CREATE TABLE, none otherwise
  pub needs_full_catalog: bool,                                                 // it reads the catalog, so every table must be known
}                                                                               // the text of the user is not kept

impl ParsedSql {                                                                // what the planner is given
  pub fn plan_text(&self) -> &str {                                             // the query inside an INSERT, else the whole statement
    match &self.kind {                                                          // only INSERT differs
      StmtKind::Insert { source, .. } => source,                                // the SELECT or VALUES that yields the rows to store
      _ => &self.normalized,                                                    // everything else is planned as it stands
    }                                                                           // a CREATE TABLE is planned whole, with its query
  }                                                                             // the caller keeps the ParsedSql while it plans
}                                                                               // how to run the statement is up to run.rs

#[derive(Clone, Debug)]                                                         // a plain value, easy to pass on
pub struct SqlParseError {                                                      // why a statement was refused, and where
  pub message: String,                                                          // what is wrong, for the user
  pub line: u64,                                                                // the line in the statement, 0 when unknown
  pub col: u64,                                                                 // the column in that line, 0 when unknown
}                                                                               // .sql shows it with the phase that failed

pub fn extract_line_col(msg: &str) -> (u64, u64) {                              // the place that the parser puts into its message
  let parse_after = |needle: &str| -> u64 {                                     // the number that follows a word
    msg.find(needle)                                                            // where the word stands, if it does
      .and_then(|pos| {                                                         // from there on
        let s: String = msg[pos + needle.len()..]                               // the text behind the word
          .trim_start()                                                         // without the blanks in front
          .chars()                                                              // letter by letter
          .take_while(|c| c.is_ascii_digit())                                   // up to the first letter that is no digit
          .collect();                                                           // the digits as text
        s.parse::<u64>().ok()                                                   // as a number; none if there was no digit
      })                                                                        // a message without a place gives none
      .unwrap_or(0)                                                             // 0 stands for an unknown place
  };                                                                            // it reads both numbers, as they have the same form
  (parse_after("Line:"), parse_after("Column:"))                                // the parser writes "at Line: 2, Column: 5"
}                                                                               // each is 0 if the message does not hold it

/// The tokens of a statement as its own dialect splits it: a quote that another dialect reads differently would change all that follows.
/// Every kind of text, 'a', E'a', U&'a' or $$a$$, becomes one kind that keeps each quote in it doubled, as standard SQL writes it: the parser
/// prints a text back as it is only then. A name has its quotes singly, for names are compared; `text_of` doubles them again.
pub fn tokens(sql: &str, syntax: &dyn Dialect)                                  // the text and the dialect it is written in
  -> Result<Vec<TokenWithSpan>, ParserError> {                                  // each token with its place in the text
  let bad = |m: String| ParserError::ParserError(m);                            // better an error than another meaning
  let is_ch = syntax.is::<ClickHouseDialect>();                                 // only there a backslash means something in a text
  let mut all: Vec<TokenWithSpan> = vec![];                                     // with blanks and comments, which the caller may drop
  for mut t in Tokenizer::new(syntax, sql).with_unescape(false)                 // quotes and backslashes as they stand in the statement
    .tokenize_with_location()? {                                                // or what is wrong, such as a quote without its end
    let wide = t.span.end.column - t.span.start.column.min(t.span.end.column);  // how many letters it takes
    let text = |s: &str| Token::SingleQuotedString(s.replace('\'', "''"));      // a text whose quotes stand singly
    t.token = match t.token {                                                   // only texts, names and numbers need a hand
      Token::SingleQuotedString(s) if is_ch && s.contains('\\') =>              // a text of ClickHouse
        text(&ch_text(&s, '\'')?),                                              // without its escapes
      Token::EscapedStringLiteral(s) | Token::UnicodeStringLiteral(s) =>        // PostgreSQL's two forms that know a backslash
        text(&s),                                                               // the tokenizer has taken their escapes out
      Token::DollarQuotedString(d) => text(&d.value),                           // nothing between the dollars has a meaning
      Token::NationalStringLiteral(s) if !is_ch => Token::SingleQuotedString(s),// N'..' is '..' in PostgreSQL
      Token::NationalStringLiteral(_) =>                                        // ClickHouse has no such text
        return Err(bad("N'..' is not a text of ClickHouse".into())),            // and two readers would end it at two places
      Token::Number(d, true) =>                                                 // 1L
        return Err(bad(format!("{d}L is neither a number nor a name"))),        // as with any other letter behind a number
      Token::HexStringLiteral(s) if wide == s.len() as u64 + 2 =>               // 0x1F is a number; X'1F', a letter longer, is bytes
        whole(&s, 16).ok_or_else(|| bad(format!("the number 0x{s}")))?,         // its value in the usual digits
      Token::HexStringLiteral(s) if !digits(&s, 16) =>                          // X'..' holds digits and nothing else
        return Err(bad(format!("X'{s}' has other letters than 0 to F"))),       // a backslash or a quote is none
      Token::SingleQuotedByteStringLiteral(s) if !digits(&s, 2) =>              // B'..' in the same way
        return Err(bad(format!("B'{s}' has other letters than 0 and 1"))),      // so every kind of text was looked at
      Token::Word(mut w) => {                                                   // a name or a keyword
        if let Some(q) = w.quote_style {                                        // a name in quotes
          w.value = if is_ch { ch_text(&w.value, q)? }                          // ClickHouse has escapes in a name, too
            else { w.value.replace(&format!("{q}{q}"), &q.to_string()) };       // a doubled quote is one
        } else if let Some(Token::Number(d, _)) = all.last().map(|p| &p.token) {// letters right behind a number: 0b101, or 12abc
          let base = match w.value.as_bytes()[0] | 32 {                         // in either case
            b'x' => 16, b'o' => 8, b'b' => 2, _ => 0 };                         // PostgreSQL has all three, ClickHouse 0x and 0b
          let v = if d == "0" && base > 0 { whole(&w.value[1..], base) }        // the digits behind the letter
            else { None };                                                      // any other letters belong to no number
          let v = v.ok_or_else(|| bad(format!(                                  // taken for a name, 12abc would be 12 AS abc
            "{d}{} is neither a number nor a name", w.value)))?;                // what was written
          all.pop();                                                            // the 0 in front is a part of it
          all.push(TokenWithSpan { token: v, span: t.span });                   // the whole number
          continue;                                                             // the letters are used up
        }                                                                       // a bare word is ready
        Token::Word(w)                                                          // with its quote style, so that the parser takes it for a name
      }                                                                         // all words are done
      other => other                                                            // operators, blanks, plain texts and digits in quotes
    };                                                                          // the place in the text stays
    all.push(t);                                                                // in the order of the text
  }                                                                             // all tokens are done
  let marked = |w: &[TokenWithSpan]| matches!((&w[0].token, &w[1].token),       // b'01': the tokenizer gives ClickHouse a name and a text
    (Token::Word(n), Token::SingleQuotedString(_)) if n.value.len() == 1        // one letter, and the quote right behind it
      && n.quote_style.is_none() && w[0].span.end == w[1].span.start);          // with a blank between them it is a column and its new name
  if let Some(w) = all.windows(2).find(|w| marked(w)) {                         // no dialect means a column by it
    return Err(bad(format!("{}'..' is not a text that is supported{}",          // better than the column b under the name 01
      w[0].token, w[0].span.start))); }                                         // with its place
  Ok(all)                                                                       // ready for the parser
}                                                                               // one split for both dialects

fn digits(s: &str, base: u32) -> bool {                                         // of X'1F' or B'01'
  s.chars().all(|c| c.is_digit(base)) }                                         // an empty one is no bytes

fn whole(digits: &str, base: u32) -> Option<Token> {                            // none: not a number of 64 bits in this base
  let d = digits.replace('_', "");                                              // 1F_FF is 1FFF
  let v = u64::from_str_radix(&d, base).ok().filter(|_| !d.starts_with('+'))?;  // a sign parses, but is no digit
  Some(Token::Number(v.to_string(), false)) }                                   // as if it had been written with ten digits

/// A part of the statement as SQL text, to be parsed again: here and nowhere else a tree becomes text that is run. Each quote in a name is
/// doubled, as `tokens` left it in a text, and the parser prints both as they are; with a single one behind a backslash it would end the name.
fn text_of<T: Clone + VisitMut + std::fmt::Display>(part: &T) -> String {       // an expression, a query or a statement
  struct Twice;                                                                 // the walk that doubles them
  impl VisitorMut for Twice {                                                   // it only looks at names
    type Break = ();                                                            // and never stops
    fn pre_visit_ident(&mut self, id: &mut Ident) -> ControlFlow<()> {          // each name, in quotes or not
      if let Some(q) = id.quote_style {                                         // a bare name has no quote in it
        id.value = id.value.replace(q, &format!("{q}{q}")); }                   // as SQL writes it
      ControlFlow::Continue(())                                                 // the next name
    }                                                                           // every kind of name comes by here
  }                                                                             // texts are doubled already
  let mut part = part.clone();                                                  // the tree itself keeps the plain names
  let _ = VisitMut::visit(&mut part, &mut Twice);                               // all of them
  part.to_string()                                                              // as it is in the tree
}                                                                               // what comes back from the parser is the same tree

/// A text or a name of ClickHouse without its escapes and doubled quotes. A backslash before any other letter stays: '\d' and '\%' are for a pattern.
fn ch_text(raw: &str, quote: char) -> Result<String, ParserError> {             // raw: what stands between the quotes
  let bad = |m: &str| ParserError::ParserError(format!(                         // better an error than another text
    "{m} in the text '{raw}'"));                                                // which text it is
  let (mut out, mut it) = (Vec::new(), raw.chars());                            // bytes, as \xD0\x96 is one letter
  while let Some(c) = it.next() {                                               // letter by letter
    let mut put = |c: char| out.extend_from_slice(                              // one letter of the answer
      c.encode_utf8(&mut [0; 4]).as_bytes());                                   // as UTF-8
    if c == quote && it.next() != Some(quote) {                                 // one alone: the tokenizer missed an escape before it
      return Err(bad("a quote behind a backslash")); }                          // so the name goes on where the server would end it
    if c != '\\' { put(c); continue; }                                          // any other letter, or one quote for two
    match it.next().ok_or_else(|| bad("a backslash at the end"))? {             // the letter behind the backslash
      'a' => put('\x07'), 'b' => put('\x08'), 'e' => put('\x1b'),               // bell, backspace, escape
      'f' => put('\x0c'), 'n' => put('\n'), 'r' => put('\r'),                   // new page, new line, start of the line
      't' => put('\t'), 'v' => put('\x0b'), '0' => put('\0'),                   // tabs and the zero byte
      'N' => {}                                                                 // the null of its text formats: nothing in a literal
      'x' => {                                                                  // one byte as two hex digits
        let two: String = it.by_ref().take(2).collect();                        // both have to be there
        let b = if two.len() == 2 { u8::from_str_radix(&two, 16).ok() }         // a sign is no digit, but +1 parses
          else { None }.filter(|_| !two.starts_with('+'));                      // so it is asked for
        out.push(b.ok_or_else(|| bad("\\x without two hex digits"))?);          // the byte, maybe a part of a letter
      }                                                                         // two digits were read
      c @ ('\\' | '\'' | '"' | '`' | '/') => put(c),                            // these stand for themselves
      c if (c as u32) < 32 => put(c),                                           // so does a line break
      c => { put('\\'); put(c); }                                               // anything else keeps its backslash, as the server does
    }                                                                           // the escape is done
  }                                                                             // the whole text was read
  String::from_utf8(out).map_err(|_| bad("bytes that are not UTF-8"))           // a text of the engine is UTF-8
}                                                                               // the caller doubles the quotes of a text

pub fn parse_and_normalize(sql: &str, dialect: DialectMode)                     // the one way in for the text of a user
  -> Result<ParsedSql, SqlParseError> {                                         // a statement for the planner, or what is wrong with it
  let trimmed = sql.trim();                                                     // blanks around the statement mean nothing
  if trimmed.is_empty() {                                                       // nothing is left
    return Err(SqlParseError {                                                  // say so, rather than report a missing token
      message: "empty SQL query".to_string(),                                   // what the user reads
      line: 1,                                                                  // the first line
      col: 1,                                                                   // its first column
    });                                                                         // a comment alone is found further down, as no statement
  }                                                                             // there is something to parse

  let mut rewrites = 0u64;                                                      // no form was rewritten yet
  let syntax: &dyn Dialect = if dialect == DialectMode::ClickHouse {            // whose quotes and words count
    &ClickHouseDialect {}                                                       // backquotes, PREWHERE, LIMIT BY
  } else { &PostgreSqlDialect {} };                                             // PostgreSQL's quotes and casts
  let mut stmts = tokens(trimmed, syntax).and_then(|t| {                        // split once: the parser takes the tokens
    if levels(&t) > MAX_LEVELS {                                                // refuse it before anything recurses
      return Err(ParserError::ParserError(                                      // a deeper tree could use up the stack of its thread
        "expression chain too long; use IN (...)".to_string()));                // IN takes a list of any length
    }                                                                           // the statement is short enough
    let t = if dialect == DialectMode::ClickHouse {                             // only ClickHouse has SETTINGS and FORMAT
      strip_ch_clauses(t, &mut rewrites)?                                       // they speak of a server, and mean nothing here
    } else { t };                                                               // PostgreSQL's text stays whole
    Parser::new(syntax).with_tokens_with_locations(t).parse_statements()        // the statements
  })                                                                            // no statement was looked at beyond its grammar
  .map_err(|e| {                                                                // the parser's error becomes one of this library
    let msg = e.to_string();                                                    // its text
    let (line, col) = extract_line_col(&msg);                                   // the place is inside the text
    SqlParseError {                                                             // with the place as numbers
      message: msg,                                                             // as the parser says it
      line,                                                                     // for an editor to go to
      col,                                                                      // for the same purpose
    }                                                                           // the caller learns the place without reading text
  })?;                                                                          // a text that does not parse ends here

  if stmts.len() != 1 {                                                         // two statements, or only a semicolon
    return Err(SqlParseError {                                                  // one call runs one statement
      message: format!("expected 1 SQL statement, found {}", stmts.len()),      // how many there were
      line: 1,                                                                  // no better place than the start
      col: 1,                                                                   // of the text
    });                                                                         // a trailing semicolon alone is no second statement
  }                                                                             // exactly one statement is left

  let mut stmt = stmts.pop().unwrap();                                          // there is one, as was just checked
  let _ = VisitMut::visit(&mut stmt,                                            // from here on every name is exact
    &mut Names { is_ch: dialect == DialectMode::ClickHouse });                  // folded or kept, as the dialect wants it
  let mut norm = Normalizer {                                                   // the pass that turns ClickHouse's forms into standard SQL
    is_ch: dialect == DialectMode::ClickHouse,                                  // most rules are for one dialect
    rewrites: &mut rewrites,                                                    // it notes here what it rewrites
    ct_meta: None,                                                              // filled in by a CREATE TABLE
    ctes: HashSet::new(),                                                       // no WITH was seen yet
    grown: 0,                                                                   // no text was added yet
  };                                                                            // the walk below fills in the rest
  if let ControlFlow::Break(e) = VisitMut::visit(&mut stmt, &mut norm) {        // it names what is not supported
    return Err(e);                                                              // the first such part ends the parse
  }                                                                             // the whole statement was accepted
  let ct_meta = norm.ct_meta;                                                   // keys and order, now out of the tree

  let mut collector = TableCollector::default();                                // gathers the names of the tables it reads
  let _ = stmt.visit(&mut collector);                                           // this walk never stops early

  let mut kind = StmtKind::Query;                                               // until the statement says otherwise
  let mut normalized = text_of(&stmt);                                          // the planner parses this text again

  match stmt {                                                                  // the statements that need more than a plan
    Statement::ExplainTable { table_name, .. } => {                             // DESCRIBE t
      kind = StmtKind::Describe(obj_name(&table_name));                         // answered from the table itself
    }                                                                           // no plan is made for it
    Statement::ShowColumns { .. } => {                                          // SHOW COLUMNS FROM t
      collector.needs_full_catalog = true;                                      // its answer is in information_schema
    }                                                                           // the planner rewrites it into a query of its own
    Statement::ShowTables { terse: false, history: false, extended: false,      // SHOW TABLES without extra words
      full: false, external: false, ref show_options } => {                     // with or without a LIKE
      collector.needs_full_catalog = true;                                      // it reads the catalog
      normalized = show("", show_options, dialect)?;                            // tables and views
    }                                                                           // the text was replaced, the kind stays a query
    Statement::ShowViews { terse: false, materialized: false,                   // SHOW VIEWS without extra words
      ref show_options } => {                                                   // its LIKE, if there is one
      collector.needs_full_catalog = true;                                      // the same catalog
      normalized = show(" AND table_type = 'VIEW'", show_options, dialect)?;    // views only
    }                                                                           // materialized ones do not exist here
    Statement::ShowTables { .. } | Statement::ShowViews { .. } =>               // with a word more, such as FULL
      return Err(refuse("SHOW TABLES and SHOW VIEWS take only LIKE")),          // an error, for the word would have no effect
    Statement::Drop {                                                           // a table leaves the workspace
      object_type: ObjectType::Table,                                           // a table, not a view
      if_exists,                                                                // whether a missing one is an error
      names,                                                                    // one or more
      ..                                                                        // the rest was checked before
    } => {                                                                      // the parts that count
      kind = StmtKind::DropTable {                                              // done by L, not by the engine
        names: names.iter().map(obj_name).collect(),                            // the exact names
        if_exists,                                                              // as it was written
      };                                                                        // the engine never sees the DROP
    }                                                                           // no plan is made for a DROP
    Statement::Drop {                                                           // a view is forgotten
      object_type: ObjectType::View,                                            // a view, not a table
      if_exists,                                                                // whether a missing view is an error
      names,                                                                    // one view or more
      ..                                                                        // CASCADE and the like were refused before
    } => {                                                                      // what is needed to drop it
      kind = StmtKind::DropView {                                               // done by this library, which keeps the views
        names: names.iter().map(obj_name).collect(),                            // the exact names of the views
        if_exists,                                                              // with or without IF EXISTS
      };                                                                        // the tables below it stay
    }                                                                           // every other DROP goes to the planner, which refuses it
    Statement::CreateView(ast::CreateView { name, or_replace, if_not_exists,    // the parts of a view that are kept
      query, .. }) => {                                                         // options were refused before
      kind = StmtKind::CreateView {                                             // the view is stored, not planned here
        name: obj_name(&name),                                                  // the exact name of the view
        or_replace,                                                             // may an old one be replaced
        if_not_exists,                                                          // may an old one stay
        query_sql: format!("{}{}", if dialect == DialectMode::ClickHouse {      // its text is parsed later, on its own
          crate::rewrite::CH } else { "" }, text_of(&query)),                   // a mark in front says that it had ClickHouse's meaning
      };                                                                        // its columns are found when it is read
    }                                                                           // a mistake in the query shows at the first use
    Statement::Insert(ins) => {                                                 // the target and the query are handled apart
      let (TableObject::TableName(name), Some(query)) =                         // the table and the rows it gets
        (&ins.table, &ins.source) else {                                        // a function as target, or no rows at all
        return Err(refuse("INSERT needs a table and VALUES or a query"));       // nothing to insert into or from
      };                                                                        // both are there
      let plain = ast::Insert {                                                 // the same statement with only the parts handled here
        insert_token: ins.insert_token.clone(), into: ins.into,                 // where the rows go
        table: ins.table.clone(), columns: ins.columns.clone(),                 // the target and the columns named for it
        overwrite: ins.overwrite, source: ins.source.clone(),                   // OVERWRITE, and the query or VALUES
        has_table_keyword: ins.has_table_keyword,                               // INSERT INTO TABLE t is the same as INSERT INTO t
        optimizer_hints: vec![], or: None, ignore: false, table_alias: None,    // no hints, OR REPLACE, IGNORE or alias
        assignments: vec![], partitioned: None,                                 // no SET a = 1, no partition
        after_columns: vec![], on: None, returning: None, output: None,         // no columns behind the partition, ON CONFLICT or RETURNING
        replace_into: false, priority: None,                                    // no REPLACE INTO and no priority
        insert_alias: None, settings: None, format_clause: None,                // no alias of the new row, SETTINGS or FORMAT
        multi_table_insert_type: None,                                          // not INSERT ALL, which has several targets
        multi_table_into_clauses: vec![], multi_table_when_clauses: vec![],     // none of its targets or conditions
        multi_table_else_clause: None,                                          // and no ELSE for the rows that match none
      };                                                                        // every field is named, so a new one in the parser breaks the build
      if plain != ins {                                                         // a clause such as ON CONFLICT or RETURNING was written
        return Err(refuse("this INSERT has a clause that is not supported (ON \
          CONFLICT, RETURNING, an alias, PARTITION)"));                         // never ignore a clause: the user counts on it
      }                                                                         // only the plain form goes on
      kind = StmtKind::Insert {                                                 // what the caller needs
        table: obj_name(name),                                                  // the exact target
        columns: ins.columns.iter().map(obj_name).collect(),                    // the exact columns
        overwrite: ins.overwrite,                                               // replace or append
        source: text_of(query),                                                 // planned like any query
      };                                                                        // types are matched with the table's when the rows are there
    }                                                                           // the rows are planned first, then appended
    Statement::Truncate(_) => return Err(refuse("TRUNCATE is not supported: \
      INSERT OVERWRITE or DROP TABLE and CREATE TABLE do it")),                 // the planner would speak of a missing table
    Statement::Copy { .. } => return Err(refuse("COPY is not supported")),      // the same
    Statement::ShowCreate { .. } =>                                             // the statement that made a table is not kept
      return Err(refuse(                                                        // so its text cannot be shown
      "SHOW CREATE is not supported: DESCRIBE shows the columns")),             // names and types are what is known
    Statement::CreateIndex(_) =>                                                // a column's attribute in L is set in L
      return Err(refuse("CREATE INDEX is not supported")),                      // the user must not think that one was made
    _ => {}                                                                     // the planner handles or refuses all others
  }                                                                             // kind and text agree from here on

  Ok(ParsedSql {                                                                // everything the caller needs
    normalized,                                                                 // the text to plan
    tables: collector.tables,                                                   // what to look up in the workspace
    rewrites,                                                                   // for .sql.explain
    kind,                                                                       // how to run it
    ct_meta,                                                                    // how to store a new table
    needs_full_catalog: collector.needs_full_catalog,                           // whether to describe every table
  })                                                                            // nothing refers to the parser's tree any more
}                                                                               // the same text always gives the same result

/// SHOW TABLES or SHOW VIEWS as a query over the user's own tables and views, with its LIKE.
fn show(only: &str, options: &ast::ShowStatementOptions, d: DialectMode)        // only: one more condition
  -> Result<String, SqlParseError> {                                            // the text of the query
  use ast::{ShowStatementFilter::*, ShowStatementFilterPosition::*};            // where the filter may stand
  let own = |p: &str| if d == DialectMode::ClickHouse {                         // the pattern as the planner reads it
    crate::udfs::like_text(p) } else { p.to_string() };                         // ClickHouse has its own rule for a backslash
  let like = match &options.filter_position {                                   // a condition to add behind the others
    None => String::new(),                                                      // without a filter every name is listed
    Some(Infix(Like(p)) | Suffix(Like(p))) =>                                   // LIKE before or behind the other parts
      format!(" AND table_name LIKE '{}'", own(p)),                             // a quote in the pattern is still doubled, as SQL wants it
    Some(Infix(ILike(p)) | Suffix(ILike(p))) =>                                 // ILIKE does not look at case
      format!(" AND table_name ILIKE '{}'", own(p)),                            // with the pattern as a text again
    Some(_) => return Err(refuse("SHOW TABLES and SHOW VIEWS take only LIKE")), // WHERE
  };                                                                            // the text is a condition or empty
  if options.show_in.is_some() || options.starts_with.is_some()                 // IN a schema, STARTS WITH
    || options.limit.is_some() || options.limit_from.is_some() {                // LIMIT, and LIMIT .. FROM
    return Err(refuse("SHOW TABLES and SHOW VIEWS take only LIKE"));            // never ignore it
  }                                                                             // nothing else was written
  Ok(format!("SELECT table_catalog, table_schema, table_name, table_type FROM \
    information_schema.tables WHERE table_schema = 'public'{only}{like}"))      // the workspace appears as the schema public
}                                                                               // the planner runs it like a query of the user

/// Clauses that parse and that the planner would leave out without a word: the first one that was written is an error, with what to write.
fn unread(parts: &[(bool, &str)]) -> ControlFlow<SqlParseError> {               // whether it was written, and what is said then
  parts.iter().find(|p| p.0).map_or(ControlFlow::Continue(()),                  // none was written: go on
    |p| ControlFlow::Break(refuse(p.1)))                                        // the first one is the error
}                                                                               // every clause that is read passes through

fn refuse(message: &str) -> SqlParseError {                                     // a statement that parses but is not supported
  SqlParseError { message: message.to_string(), line: 1, col: 1 }               // no better place is known
}                                                                               // callers that know a place build the error themselves

// ── ClickHouse clauses that no other dialect has (SETTINGS/FORMAT) ───────────

/// Settings of ClickHouse that change how a server works and never what it answers: speed, memory, logs and the printed form. A name ends with * for all
/// that begin so. Any other setting is an error, for nothing here would do what it asks.
const CH_WORK: &str = concat!("max_threads max_final_threads max_insert_",      // threads and blocks
  "threads max_block_size max_insert_block_size preferred_block_size_bytes ",   // the size of a piece of work
  "max_memory_usage max_memory_usage_for_user max_bytes_before_external_* ",    // memory, and when to go to disk
  "max_execution_time max_read_buffer_size max_compress_block_size ",           // it ends a query, never cuts its answer
  "min_compress_block_size max_query_size max_ast_* max_parser_* priority ",    // limits on the text of a query
  "optimize_* compile_* query_plan_* query_cache_* use_query_cache ",           // how a plan is made
  "use_uncompressed_cache use_skip_indexes index_* min_bytes_for_* ",           // what is read, and how a table is stored
  "min_rows_for_* async_insert wait_for_async_insert insert_quorum* ",          // when a row is on the disk
  "log_* send_* output_format_* format_* interactive_delay ",                   // logs, progress and printing
  "storage_policy merge_max_block_size old_parts_lifetime");                    // of a MergeTree table

/// The statement without its SETTINGS and FORMAT clauses, which say how a server runs it and prints the answer. It goes by tokens, so that
/// comments, strings and quoted names are left alone, and a clause can only follow something complete: elsewhere the word is a name.
fn strip_ch_clauses(mut t: Vec<TokenWithSpan>, rewrites: &mut u64)              // the tokens of the whole statement
  -> Result<Vec<TokenWithSpan>, ParserError> {                                  // for the parser, each with its place in the text
  t.retain(|t| !matches!(t.token, Token::Whitespace(_)));                       // comments are white space
  let tok = |i: usize| t.get(i).map_or(&Token::EOF, |t| &t.token);              // behind the last one is the end
  let word = |i: usize| matches!(tok(i), Token::Word(_));                       // a name or a keyword
  let is = |i: usize, k: Keyword| matches!(tok(i), Token::Word(w)               // is the token this keyword
    if w.keyword == k);                                                         // quoted words are no keywords
  let settings = |mut i: usize| {                                               // the token behind name = value, name = value; i itself when there is none
    while word(i) && *tok(i + 1) == Token::Eq {                                 // one setting
      i += if *tok(i + 2) == Token::Minus { 4 } else { 3 };                     // with its value
      if *tok(i) == Token::Comma && word(i + 1) && *tok(i + 2) == Token::Eq {   // a comma and a second name = value
        i += 1;                                                                 // past the comma, to the next setting
      } else { break; }                                                         // the list of settings ends here
    }                                                                           // a trailing comma is not taken: it separates something else
    i                                                                           // equal to where it began if no setting stood there
  };                                                                            // the caller compares it with its start
  use Keyword::*;                                                               // the words before a name
  let complete = |i: usize| match tok(i) {                                      // does an expression or a clause end here
    Token::Word(w) => !matches!(w.keyword, SELECT | DISTINCT | ALL | BY | AS    // behind these words a name comes next
      | FROM | JOIN | INTO | TABLE | WHERE | PREWHERE | HAVING | ON | AND | OR  // so a FORMAT or SETTINGS there is that name
      | NOT | IN | LIKE | ILIKE | BETWEEN | CASE | WHEN | THEN | ELSE | WITH    // and behind an operator an operand comes
      | USING),                                                                 // behind any other word something is complete
    Token::Number(..) | Token::SingleQuotedString(_) | Token::RParen            // the end of a value
      | Token::RBracket => true,                                                // or of brackets
    _ => false,                                                                 // a comma, a dot, an operator
  };                                                                            // so FORMAT in "SELECT format" is a column
  let (mut cuts, mut i) = (Vec::new(), 1);                                      // the tokens to leave out, from and to
  while i < t.len() {                                                           // no statement starts with a clause
    let mut end = i;                                                            // nothing to cut
    if is(i, ASOF) && (is(i + 1, JOIN) || is(i + 1, LEFT) || is(i + 1, INNER))  // ASOF JOIN, ASOF LEFT JOIN
      || (is(i - 1, LEFT) && is(i, ASOF)) {                                     // LEFT ASOF JOIN
      return Err(ParserError::ParserError(format!("ASOF JOIN is not supported: \
        L's own aj joins the last earlier row, aj[`sym`ts; t; q]{}",            // what L has instead
        t[i].span.start)));                                                     // where it stands, as the parser would write it
    }                                                                           // no ASOF here
    if complete(i - 1) && is(i, SETTINGS) && settings(i + 1) > i + 1 {          // SETTINGS name = value
      (end, *rewrites) = (settings(i + 1), *rewrites | RW_SETTINGS);            // the cut takes the word and all its values
      let lost = (i + 1..end).filter(|&k| *tok(k + 1) == Token::Eq)             // the names of the settings
        .find(|&k| !matches!(tok(k), Token::Word(w) if CH_WORK                  // one that is not in the list
          .split_whitespace().any(|s| match s.strip_suffix('*') {               // against each name of it
            Some(s) => w.value.to_ascii_lowercase().starts_with(s),             // all that begin so
            None => w.value.eq_ignore_ascii_case(s) })));                       // or this one
      if let Some(k) = lost {                                                   // its value would have no effect
        return Err(ParserError::ParserError(format!(                            // never left out without a word
          "the setting {} is not supported{}", tok(k), t[k].span.start))); }    // its name and its place
      if !matches!(tok(end), Token::EOF | Token::SemiColon | Token::RParen)     // the end of the statement or of a subquery
        && ![AS, SELECT, WITH, VALUES, FORMAT, UNION, EXCEPT, INTERSECT].iter() // or the start of the next clause
        .any(|k| is(end, *k)) {                                                 // else the value goes on: 1 + 2
        return Err(ParserError::ParserError(format!("SETTINGS takes name = \
          value, and a value is one number, text or name; found {}{}",          // what was read, and what follows it
          tok(end), t[end].span.start)));                                       // never cut in front of what is left
      }                                                                         // each value is whole
    } else if complete(i - 1) && is(i, FORMAT) && is(i + 1, VALUES)             // INSERT .. FORMAT Values (..)
      && *tok(i + 2) == Token::LParen {                                         // the rows follow in brackets
      (end, *rewrites) = (i + 1, *rewrites | RW_FORMAT);                        // the rows stay
    } else if complete(i - 1) && is(i, FORMAT) && word(i + 1)                   // FORMAT name
      && (matches!(tok(i + 2), Token::EOF | Token::SemiColon)                   // at the end of the statement
      || (is(i + 2, SETTINGS) && settings(i + 3) > i + 3)) {                    // or in front of SETTINGS, which go next
      (end, *rewrites) = (i + 2, *rewrites | RW_FORMAT);                        // the word and the name
    }                                                                           // any other token stays
    if end > i { cuts.push(i..end); }                                           // which tokens they are
    i = end.max(i + 1);                                                         // the next token
  }                                                                             // the cuts are in order and do not overlap
  Ok(t.into_iter().enumerate().filter(|(i, _)| !cuts.iter()                     // every token with its number
    .any(|c| c.contains(i))).map(|(_, t)| t).collect())                         // the ones in no cut, in their order
}                                                                               // the places in the text are kept for error messages

/// The one name rule. After this pass a name is exact: PostgreSQL's unquoted names are lower case and ClickHouse's keep their letters, in
/// quotes when lower-casing would change them. The planner folds unquoted names only, so nothing below has to ask about case again.
struct Names {                                                                  // walks every name of a statement
  is_ch: bool,                                                                  // ClickHouse keeps case
}                                                                               // it holds no state: each name is judged alone

impl VisitorMut for Names {                                                     // one hook for names, one for functions
  type Break = ();                                                              // never stops early

  fn pre_visit_ident(&mut self, id: &mut Ident) -> ControlFlow<()> {            // a table, column, alias or function name
    match id.quote_style {                                                      // was it quoted
      None if !self.is_ch => id.value.make_ascii_lowercase(),                   // PostgreSQL folds
      None if id.value.bytes().any(|b| b.is_ascii_uppercase()) =>               // a capital letter in ClickHouse
        id.quote_style = Some('"'),                                             // in quotes, so that the planner keeps it
      Some('`') => id.quote_style = Some('"'),                                  // the planner reads double quotes only
      Some('\'') => id.value = id.value.replace("''", "'"),                     // a text as an alias: it comes with its quotes doubled
      _ => {}                                                                   // already exact
    }                                                                           // a quoted name in either dialect keeps its letters
    ControlFlow::Continue(())                                                   // on to the next name
  }                                                                             // a name never needs a second look

  fn post_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<()> {           // after the names inside were visited
    if let (true, Expr::Function(f)) = (self.is_ch, expr) {                     // a function is found in any case
      for p in &mut f.name.0 {                                                  // each part of its name
        if let ObjectNamePart::Identifier(id) = p {                             // a plain part
          id.quote_style = None;                                                // so that the planner folds it
        }                                                                       // a generated part has no quotes
      }                                                                         // next part
    }                                                                           // other expressions are done
    ControlFlow::Continue(())                                                   // on to the next expression
  }                                                                             // only ClickHouse's calls were changed
}                                                                               // later code compares names letter by letter

/// An expression from its text, in the planner's own syntax. The pieces in it come from the parser, so it parses.
fn parsed(sql: &str) -> Option<Expr> {                                          // none: the text is not an expression
  tokens(sql, &PostgreSqlDialect {}).and_then(|t| Parser::new(                  // split like the statement itself, so a quote in a text survives
    &PostgreSqlDialect {}).with_tokens_with_locations(t).parse_expr()).ok()     // nothing when it does not parse
}                                                                               // the caller decides what none means

/// (l op r), in brackets: the statement goes on as text, where a wider operator beside it would take it apart.
fn pair(l: Expr, op: BinaryOperator, r: Expr) -> Expr {                         // two values
  Expr::Nested(Box::new(Expr::BinaryOp { left: Box::new(l), op,                 // the operator with its left side
    right: Box::new(r) }))                                                      // and its right side
}                                                                               // the brackets survive when the text is parsed again

/// Regular expressions as the two servers read them, for an engine that reads those of Rust. A point also matches a line break, and in the new
/// text of a replacement a dollar is a letter: `re_new` turns the servers' \1 into the engine's form. In ClickHouse's LIKE a backslash is a letter
/// unless %, _ or a backslash follows. No other place knows of this.
fn patterns(e: &mut Expr, is_ch: bool) {                                        // a call or an operator with a pattern
  let dot = |p: &mut Expr| {                                                    // the pattern: a literal, or any text
    let mut p = p;                                                              // a form puts it in brackets
    while let Expr::Nested(x) = p { p = x; }                                    // the pattern itself
    if let Expr::Value(v) = p {                                                 // known now
      if let Value::SingleQuotedString(s) = &mut v.value {                      // a text
        if s.contains('.') { s.insert_str(0, "(?s)"); }                         // only a point is meant by this flag, and the engine has fast forms without it
      }                                                                         // null stays null
    } else if let Some(x) = parsed(&format!("('(?s)' || {})", text_of(p))) {    // from a column
      *p = x;                                                                   // the flag in front of each
    }                                                                           // it always parses, as it comes from the parser
  };                                                                            // flags of the call are added in front of it
  match e {                                                                     // two forms
    Expr::BinaryOp { op: BinaryOperator::PGRegexMatch                           // s ~ 'a.b'
      | BinaryOperator::PGRegexIMatch | BinaryOperator::PGRegexNotMatch         // ~* and !~: only these four have a pattern on their right
      | BinaryOperator::PGRegexNotIMatch, right, .. } => dot(right),            // a call can also become a product, as sumIf(2, c) does
    Expr::Like { pattern: p, .. } | Expr::ILike { pattern: p, .. } => {         // only ClickHouse's come here
      let mut p = p.as_mut();                                                   // the pattern
      while let Expr::Nested(x) = p { p = x; }                                  // without its brackets
      if let Expr::Value(v) = p {                                               // known now
        if let Value::SingleQuotedString(s) = &mut v.value {                    // a text; null stays null
          *s = crate::udfs::like_text(s); }                                     // still a literal, which L can filter by
      } else if let Some(x) = parsed(&format!("like_ch({})", text_of(p))) {     // from a column
        *p = x; }                                                               // each row's own
    }                                                                           // the rest of the operator stays
    Expr::Function(f) => {                                                      // a call
      let name = obj_name(&f.name).to_ascii_lowercase();                        // of one of these
      if !matches!(name.as_str(), "regexp_like" | "regexp_match"                // all of the engine's functions with a pattern
        | "regexp_replace" | "regexp_count" | "regexp_instr") { return; }       // any other has none
      let FunctionArguments::List(l) = &mut f.args else { return };             // f(..)
      for (i, a) in l.args.iter_mut().enumerate() {                             // by place
        let FunctionArg::Unnamed(FunctionArgExpr::Expr(x)) = a else { return }; // the engine takes no names here
        if i == 1 { dot(x); }                                                   // the pattern
        if i == 2 && name == "regexp_replace" {                                 // the new text
          let f = if is_ch { "re_new_ch" } else { "re_new_pg" };                // PostgreSQL also knows \&
          if let Some(n) = parsed(&format!("{f}({})", text_of(x))) { *x = n; }  // for a literal the engine does it once
        }                                                                       // the other arguments mean the same
      }                                                                         // each argument was seen
    }                                                                           // the call is ready
    _ => {}                                                                     // no caller sends anything else
  }                                                                             // in place
}                                                                               // the parts of the call were visited before, and are not again

/// The arguments of a call: (a, b) or (DISTINCT a).
fn list(duplicate_treatment: Option<DuplicateTreatment>,                        // DISTINCT or not
  args: Vec<FunctionArgExpr>) -> FunctionArguments {                            // by place, not by name
  FunctionArguments::List(FunctionArgumentList { duplicate_treatment,           // the call's brackets
    args: args.into_iter().map(FunctionArg::Unnamed).collect(),                 // the engine's functions know no argument names
    clauses: vec![] })                                                          // no ORDER BY or other clause inside
}                                                                               // the caller puts it behind the name of a function

/// A TIME with `p` digits, rounded by a function whose type says how fine it is.
fn time_round(x: Expr, p: u64) -> Expr {                                        // x is a plain TIME
  parsed(&format!("{}({}, {p})", if p < 4 { "time_ms" } else { "time_round" },  // up to 3 digits is a time of L, more a timespan
    text_of(&x)))                                                               // the value as text
    .unwrap_or(x)                                                               // the value itself, should the text not parse
}                                                                               // no digits asked for: the caller does not come here

// ── AST Normalizer via `VisitorMut` ──────────────────────────────────────────

/// public.t is the table t: information_schema gives the workspace that schema, and tools write names with it.
fn local(name: &mut ObjectName) {                                               // other names stay as they are
  if name.0.len() == 2 && name.0[0].as_ident()                                  // two parts, the first of them
    .is_some_and(|s| s.value == "public") {                                     // public, in any quotes
    name.0.remove(0);                                                           // the table alone
  }                                                                             // any other schema stays
}                                                                               // a longer name, such as db.public.t, is not shortened

const NOT_IN: &str = "(a, b) NOT IN (SELECT ..) is not supported: write NOT \
  EXISTS (SELECT 1 FROM .. WHERE x = a AND y = b)";                             // used for NOT IN and for NOT (.. IN ..)

/// Forms that parse, and that the planner answers wrongly: each is an error that says what to write.
fn joins(from: &TableWithJoins) -> ControlFlow<SqlParseError> {                 // FROM a JOIN b ..
  use ast::{JoinConstraint::{Natural, Using}, JoinOperator::{FullOuter, Right,  // the two ways to join without ON
    RightOuter}};                                                               // the joins that keep rows of the right side
  for j in &from.joins {                                                        // each join of the chain
    if let Right(Using(_) | Natural) | RightOuter(Using(_) | Natural)           // RIGHT JOIN .. USING (k)
      | FullOuter(Using(_) | Natural) = &j.join_operator {                      // without a partner on the left its key would be null
      return ControlFlow::Break(refuse("RIGHT and FULL JOIN take ON, not USING \
        or NATURAL: FROM a FULL JOIN b ON a.k = b.k, and coalesce(a.k, b.k) \
        for the key"));                                                         // what to write instead
    }                                                                           // an INNER or LEFT JOIN has the key on the left
  }                                                                             // a join in brackets is visited as a relation of its own
  ControlFlow::Continue(())                                                     // all of them can be planned
}                                                                               // the chain itself is not changed

fn sets(e: &SetExpr, is_ch: bool) -> ControlFlow<SqlParseError> {               // a UNION b EXCEPT c ..
  use ast::{SetOperator::Union, SetQuantifier::{Distinct, None as Plain}};      // what may be written
  if let SetExpr::SetOperation { op, set_quantifier: q, left, right } = e {     // one operator
    if *op != Union && !(*q == Distinct || (*q == Plain && !is_ch)) {           // the planner keeps or drops equal rows, and never counts them
      return ControlFlow::Break(refuse(if is_ch { "EXCEPT and INTERSECT need \
        DISTINCT here: equal rows are not counted"                              // for ClickHouse, where the bare word means ALL
        } else { "EXCEPT ALL and INTERSECT ALL are not supported: leave ALL \
        out, or number equal rows with row_number()" }));                       // for PostgreSQL, where the bare word means DISTINCT
    }                                                                           // equal rows are one
    sets(left, is_ch)?;                                                         // a chain without brackets nests here: a UNION b EXCEPT c
    sets(right, is_ch)?;                                                        // one operator beside another of a higher rank, as in a UNION b INTERSECT c
  }                                                                             // a query in brackets comes by itself
  ControlFlow::Continue(())                                                     // it can be planned
}                                                                               // the tree is only read here

/// (a, b) = (c, d) as a = c AND b = d, so a null inside makes the answer null and not false; the order of rows is that of their first difference.
fn rows(l: &[Expr], op: &BinaryOperator, r: &[Expr]) -> Expr {                  // rows of one length
  use BinaryOperator::{And, Eq, Gt, GtEq, Lt, LtEq, NotEq, Or};                 // the operators
  let one = |i: usize, op: &BinaryOperator| pair(l[i].clone(), op.clone(),      // one item of the left row
    r[i].clone());                                                              // beside the same item of the right row
  let all = |op: &BinaryOperator| (0..l.len()).map(|i| one(i, op)).collect();   // every item
  let (and, or) = (|a, b| pair(a, And, b), |a, b| pair(a, Or, b));              // two answers as one
  match op {                                                                    // = and <> look at every item, an order at the first difference
    Eq => halve(all(op), and),                                                  // each is equal
    NotEq => halve(all(op), or),                                                // one differs
    _ => {                                                                      // an order
      let less = match op { LtEq => Lt, GtEq => Gt, op => op.clone() };         // before the last item
      (0..l.len() - 1).rev().fold(one(l.len() - 1, op),                         // from the last item back to the first
        |rest, i| or(one(i, &less), and(one(i, &Eq), rest)))                    // the first items decide, or are equal and the rest does
    }                                                                           // equal rows end at the last item, so <= and >= count there
  }                                                                             // no other operator between rows comes here
}                                                                               // the answer of a comparison of rows is one boolean

/// Whether a value is a TIMESTAMPTZ in PostgreSQL, as far as its text says: AT TIME ZONE then gives the time there, and else a moment.
fn zoned(e: &Expr) -> bool {                                                    // by its form
  use ast::{DataType::Timestamp, TimezoneInfo::{Tz, WithTimeZone}};             // both spellings of WITH TIME ZONE
  match e {                                                                     // how it is written
    Expr::Nested(x) => zoned(x),                                                // brackets
    Expr::Value(v) => matches!(v.value, Value::SingleQuotedString(_)),          // PostgreSQL reads a bare text so
    Expr::Cast { data_type: Timestamp(_, WithTimeZone | Tz), .. } => true,      // x::timestamptz
    Expr::TypedString(t) =>                                                     // TIMESTAMPTZ '2024-01-01 12:00+02'
      matches!(t.data_type, Timestamp(_, WithTimeZone | Tz)),                   // WITH TIME ZONE is the long form of the same type
    Expr::Function(f) => ["now", "current_timestamp"]                           // the functions that give the present
      .contains(&f.name.to_string().to_ascii_lowercase().as_str()),             // both are TIMESTAMPTZ
    Expr::AtTimeZone { timestamp, .. } => !zoned(timestamp),                    // each turns one into the other
    _ => false,                                                                 // a column of L has no zone
  }                                                                             // when in doubt it is false, and the planner's rule holds
}                                                                               // the text of a column's type is not known here

/// The text of a TIMESTAMPTZ with an offset as the same moment in UTC, which is what L stores.
fn utc(dt: &ast::DataType, v: &mut Value) -> ControlFlow<SqlParseError> {       // any other text stays
  if let (ast::DataType::Timestamp(_, ast::TimezoneInfo::WithTimeZone           // only for a type with a time zone
    | ast::TimezoneInfo::Tz), Value::SingleQuotedString(s)) = (dt, v) {         // and only for a literal text
    if crate::udfs::no_zone(s) != s.trim_end() {                                // it has one
      let Some(t) = string_to_timestamp_nanos(s).ok()                           // the moment in nanoseconds
        .and_then(timestamp_ns_to_datetime) else {                              // as a date and time in UTC
        return ControlFlow::Break(refuse("the offset of this TIMESTAMPTZ \
          cannot be read: write it as +02:00"))                                 // a wrong offset must not be dropped: the time would be another one
      };                                                                        // the offset was read
      *s = t.to_string();                                                       // without an offset
    }                                                                           // no offset is UTC
  }                                                                             // a number or a parameter has no offset to read
  ControlFlow::Continue(())                                                     // the text is in UTC, or needs no change
}                                                                               // other types read the text as it stands

/// Functions that mean the same in ClickHouse and in the engine. A name that is in none of these lists, and is no function of udfs.rs, is refused.
const CH_SAME: &str = "\
  abs acos acosh asin asinh atan atan2 atanh cbrt ceil cos cosh \
  degrees exp factorial floor gcd lcm ln log10 log2 mod modulo pi pow \
  power radians random round sign sin sinh sqrt tan tanh trunc coalesce \
  greatest least nullif isnan ascii char_length character_length concat \
  concat_ws initcap instr left lower lpad ltrim octet_length overlay \
  position repeat replace reverse right rpad rtrim substr substring \
  substring_index translate trim upper array_length array_to_string \
  cardinality current_date current_timestamp date_bin date_part date_trunc \
  datetrunc generate_series to_char today unnest any_value avg bit_and \
  bit_or bit_xor corr count covar_pop covar_samp grouping max median min \
  stddev_pop stddev_samp string_agg sum var_pop var_samp cume_dist \
  dense_rank lag lead nth_value ntile percent_rank rank row_number";            // in lower case, with a blank between

/// Functions that have another name here.
const CH_AS: &[(&str, &str)] = &[                                               // ClickHouse's name and the engine's
  ("ceiling", "ceil"),                                                          // the engine has the short name only
  ("ifnull", "coalesce"), ("log", "ln"), ("truncate", "trunc"),                 // coalesce does all that ifNull does; log is the natural one
  ("length", "ch_length"), ("lengthutf8", "character_length"),                  // length counts bytes or array items, lengthUTF8 letters
  ("startswith", "starts_with"), ("endswith", "ends_with"),                     // tests of the start and the end of a text
  ("replaceall", "replace"), ("replaceregexpone", "regexp_replace"),            // every match, or the first one
  ("match", "regexp_like"),                                                     // whether a pattern occurs
  ("leftpad", "lpad"), ("rightpad", "rpad"), ("trimleft", "ltrim"),             // filled up to a length; blanks cut on the left
  ("trimright", "rtrim"), ("lcase", "lower"), ("ucase", "upper"),               // blanks cut on the right; letters in one case
  ("has", "array_has"), ("arrayconcat", "array_concat"),                        // array_has asks whether an item is in it
  ("arrayjoin", "unnest"), ("date_diff", "datediff"),                           // one row for each item; the time between two dates in a unit
  ("any", "first_value"), ("anylast", "last_value"),                            // a value of the group, without the nulls
  ("first_value", "first_value"), ("last_value", "last_value"),                 // the first and last that are not null
  ("grouparray", "array_agg"), ("array_agg", "array_agg"),                      // the values as an array, without the nulls
  ("sumornull", "sum"), ("avgornull", "avg"), ("stddevpop", "stddev_pop"),      // sum and avg are null without rows in any case
  ("stddevsamp", "stddev_samp"), ("varpop", "var_pop"), ("varsamp", "var_samp"),// deviation and variance
  ("covarpop", "covar_pop"), ("covarsamp", "covar_samp"),                       // covariance
];                                                                              // a name that stands for itself is here only to count as known

/// Functions of one row that are an expression here: _1 is the first argument.
const CH_FORM: &[(&str, usize, &str)] = &[                                      // the name, how many arguments, what it stands for
  ("toyear", 1, "CAST(date_part('year', _1) AS BIGINT)"),                       // the year as a whole number
  ("toquarter", 1, "CAST(date_part('quarter', _1) AS BIGINT)"),                 // 1 to 4
  ("tomonth", 1, "CAST(date_part('month', _1) AS BIGINT)"),                     // 1 to 12
  ("todayofmonth", 1, "CAST(date_part('day', _1) AS BIGINT)"),                  // 1 to 31
  ("todayofyear", 1, "CAST(date_part('doy', _1) AS BIGINT)"),                   // 1 to 366
  ("todayofweek", 1, "CAST(date_part('dow', _1) + 6 AS BIGINT) % 7 + 1"),       // 1 is Monday, 7 is Sunday; dow counts from Sunday
  ("tohour", 1, "CAST(date_part('hour', _1) AS BIGINT)"),                       // 0 to 23
  ("tominute", 1, "CAST(date_part('minute', _1) AS BIGINT)"),                   // 0 to 59
  ("tosecond", 1, "CAST(date_part('second', _1) AS BIGINT)"),                   // the seconds, without their fraction
  ("tomonday", 1, "CAST(date_trunc('week', _1) AS DATE)"),                      // the Monday of that week, as a date
  ("now", 0, "tostartofsecond(now())"),                                         // the present, without a fraction of a second
  ("isnull", 1, "_1 IS NULL"), ("isnotnull", 1, "_1 IS NOT NULL"),              // tests that are never null themselves
  ("bitand", 2, "_1 & _2"), ("bitor", 2, "_1 | _2"), ("bitxor", 2, "_1 # _2"),  // PostgreSQL writes # for exclusive or
  ("regexp_replace", 3, "regexp_replace(_1, _2, _3, 'g')"),                     // in ClickHouse it replaces every match
  ("replaceregexpall", 3, "regexp_replace(_1, _2, _3, 'g')"),                   // the same function under its older name
];                                                                              // a call with another number of arguments is refused in `ch_form`

/// One of these forms with its arguments in place.
fn form(text: &str, args: &[Expr]) -> Option<Expr> {                            // in brackets
  let mut e = parsed(&format!("({text})"))?;                                    // the form
  let _ = ast::visit_expressions_mut(&mut e, |x| {                              // each part of it
    if let Expr::Identifier(id) = x {                                           // the place of an argument
      if let Some(a) = id.value.strip_prefix('_')                               // _1, _2: the places for arguments
        .and_then(|n| n.parse::<usize>().ok()).and_then(|n| args.get(n - 1)) {  // which argument it is, if there are as many
        *x = Expr::Nested(Box::new(a.clone()));                                 // the argument, in brackets
      }                                                                         // any other name is left alone
    }                                                                           // another part
    ControlFlow::<()>::Continue(())                                             // on to the next part, never into the argument put in
  });                                                                           // other names in the form are functions, which are no identifiers
  Some(e)                                                                       // the whole expression, ready to use
}                                                                               // none only if the form itself is mistyped

/// A name of the select list stands for its expression wherever ClickHouse reads it, also where a column has that name.
/// Inside its own expression it is the column.
struct Stand<'a, 'b> {                                                          // walks one clause
  named: &'a [(String, Expr)],                                                  // the names and what they stand for
  open: Vec<usize>,                                                             // the names being replaced
  deep: usize,                                                                  // how many subqueries around: they have names of their own
  all: &'a mut Normalizer<'b>,                                                  // counts what is added
}                                                                               // made anew for each SELECT, as its names end there

impl VisitorMut for Stand<'_, '_> {                                             // after the parts of an expression, so that what is put in is not walked again
  type Break = SqlParseError;                                                   // names in a circle, a random one, or too much text

  fn pre_visit_query(&mut self, _: &mut Query) -> ControlFlow<SqlParseError> {  // into a subquery
    self.deep += 1;                                                             // one level deeper: names mean other things there
    ControlFlow::Continue(())                                                   // look at its expressions all the same
  }                                                                             // a name used in the subquery is not touched
  fn post_visit_query(&mut self, _: &mut Query) -> ControlFlow<SqlParseError> { // out of a subquery
    self.deep -= 1;                                                             // back to the names outside
    ControlFlow::Continue(())                                                   // on to the rest of the clause
  }                                                                             // self.deep is 0 again behind the outermost one

  fn post_visit_expr(&mut self, e: &mut Expr) -> ControlFlow<SqlParseError> {   // one expression
    let Expr::Identifier(id) = &*e else { return ControlFlow::Continue(()) };   // a.x is always a column
    let Some(i) = self.named.iter().position(|(n, _)| self.deep == 0            // only outside of subqueries
      && *n == id.value) else {                                                 // every name was folded before, so equal letters are enough
      return ControlFlow::Continue(())                                          // a column that has no such name
    };                                                                          // it is the name number i
    if self.open.last() == Some(&i) { return ControlFlow::Continue(()); }       // abs(x) AS x: the column
    let mut x = self.named[i].1.clone();                                        // what it stands for
    unread(&[                                                                   // no answer would be right
      (self.open.contains(&i), &format!("the names in this select list stand \
        for each other (\"{}\"): write t.{} for the column",                    // they would go round without an end
        id.value, id.value)),                                                   // the name, and how to mean the column
      (x.to_string().contains("random("), &format!("\"{}\" is random, and \
        would be drawn anew each time it is read: put it into a subquery",      // random() must give one value for a row
        id.value)),                                                             // the name that stands for it
    ])?;                                                                        // it can be replaced
    self.all.grow(std::slice::from_ref(&x), 1)?;                                // a name can stand for two others, and so on
    self.open.push(i);                                                          // inside it
    VisitMut::visit(&mut x, self)?;                                             // the names in it
    self.open.pop();                                                            // and out
    *e = Expr::Nested(Box::new(x));                                             // in its place
    ControlFlow::Continue(())                                                   // the text put in was walked already
  }                                                                             // what stands under the name has been replaced to the bottom
}                                                                               // the parts of a table name are no expressions and stay

impl Normalizer<'_> {                                                           // ClickHouse's names
  fn stand(&mut self, select: &mut Select) -> ControlFlow<SqlParseError> {      // in every clause but ORDER BY, which reads the answer
    let named: Vec<(String, Expr)> = select.projection.iter()                   // every item of the select list
      .filter_map(|i| match i {                                                 // that has a name of its own
      SelectItem::ExprWithAlias { expr, alias }                                 // expr AS name
        if !matches!(expr, Expr::Identifier(x) if x.value == alias.value) =>    // x AS x says nothing new
        Some((alias.value.clone(), expr.clone())),                              // the name and its expression
      _ => None                                                                 // a column or an expression without a name
    }).collect();                                                               // as a list, in the order written
    if named.is_empty() { return ControlFlow::Continue(()); }                   // nothing to do
    let mut s = Stand { named: &named, open: vec![], deep: 0, all: self };      // one walk
    for item in &mut select.projection {                                        // the select list itself
      let (e, own) = match item {                                               // the item's expression, and which name is its own
        SelectItem::ExprWithAlias { expr, alias } =>                            // expr AS alias
          (expr, named.iter().position(|(n, _)| *n == alias.value)),            // its place among the names, none for x AS x
        SelectItem::UnnamedExpr(e) => (e, None),                                // an expression that was given no name
        _ => continue                                                           // f(*) and * hold no names
      };                                                                        // qualified stars have no expression to walk
      s.open = own.into_iter().collect();                                       // its own name is a column in it
      VisitMut::visit(e, &mut s)?;                                              // the names of the others
    }                                                                           // next item
    s.open.clear();                                                             // outside the list
    [&mut select.selection, &mut select.having, &mut select.qualify].into_iter()// WHERE, HAVING and QUALIFY
      .flatten().try_for_each(|e| VisitMut::visit(e, &mut s))?;                 // those that were written
    VisitMut::visit(&mut select.named_window, &mut s)?;                         // WINDOW w AS (..)
    if let ast::GroupByExpr::Expressions(keys, _) = &mut select.group_by {      // other forms of GROUP BY hold no names of the list
      for k in keys {                                                           // each of them
        let name = matches!(k, Expr::Identifier(_));                            // a name alone
        VisitMut::visit(k, &mut s)?;                                            // what it stands for
        if name && constant(k) && !matches!(k, Expr::Identifier(_)) {           // GROUP BY 1 would mean the first item of the list
          *k = form("coalesce(_1, _1)", std::slice::from_ref(k))                // so a constant is wrapped into a function
            .unwrap_or_else(|| k.clone());                                      // the constant itself, should that fail
        }                                                                       // the key is safe
      }                                                                         // next key
    }                                                                           // GROUP BY ALL
    ControlFlow::Continue(())                                                   // every name stands for its expression now
  }                                                                             // the select list keeps its names for the reader
}                                                                               // PostgreSQL's names mean columns first, so it does none of this

/// What stands behind the last SELECT of a UNION belongs to that SELECT alone in ClickHouse.
/// ORDER BY without a limit changes no rows and orders the whole answer.
fn to_last(query: &mut Query) -> ControlFlow<SqlParseError> {                   // the clauses that choose rows
  if !matches!(query.body.as_ref(), SetExpr::SetOperation { .. })               // one SELECT keeps its clauses
    || (query.limit_clause.is_none() && query.fetch.is_none()) {                // and so does a UNION without a limit
    return ControlFlow::Continue(());                                           // nothing to move
  }                                                                             // a UNION with a LIMIT or FETCH
  let mut last = query.body.as_mut();                                           // from the top
  while let SetExpr::SetOperation { right, .. } = last {                        // to the right, where the text ends
    last = right.as_mut();                                                      // one operator further
  }                                                                             // the last SELECT is found
  unread(&[(!matches!(last, SetExpr::Select(_)), "a LIMIT behind a UNION \
    belongs to its last SELECT, and this one is in brackets: put the UNION \
    into FROM (..) AS q, or the LIMIT into the brackets")])?;                   // ClickHouse refuses it too
  let Ok(mut q) = Parser::new(&PostgreSqlDialect {}).try_with_sql("SELECT 1")   // an empty query, to hold the SELECT
    .and_then(|mut p| p.parse_query()) else {                                   // it has none of the clauses
    return ControlFlow::Continue(())                                            // it always parses
  };                                                                            // the holder is there
  std::mem::swap(q.body.as_mut(), last);                                        // the SELECT goes into it
  (q.order_by, q.limit_clause, q.fetch) = (query.order_by.take(),               // ORDER BY goes along: it chooses the rows
    query.limit_clause.take(), query.fetch.take());                             // the UNION itself keeps none of them
  *last = SetExpr::Query(q);                                                    // in brackets
  ControlFlow::Continue(())                                                     // the limit works on the last SELECT alone
}                                                                               // the first SELECTs of the UNION keep all their rows

struct Normalizer<'a> {                                                         // turns each dialect's forms into those of the planner
  is_ch: bool,                                                                  // whether the statement is ClickHouse's
  rewrites: &'a mut u64,                                                        // RW_ bits of what was rewritten
  ct_meta: Option<CreateTableMeta>,                                             // what CREATE TABLE said about keys and order
  ctes: HashSet<String>,                                                        // the names of WITH so far
  grown: usize,                                                                 // the letters added by names and by comparisons of rows
}                                                                               // made for one statement and dropped with it

impl Normalizer<'_> {                                                           // one limit for the whole statement
  /// Rows are compared item by item, so the items are written again for each row beside them: rows inside rows multiply.
  fn grow(&mut self, items: &[Expr], times: usize)                              // times: how often each item is copied
    -> ControlFlow<SqlParseError> {                                             // an error when it is too much
    self.grown = items.iter().fold(self.grown,                                  // with what was added before
      |n, e| n.saturating_add(e.to_string().len().saturating_mul(times)));      // letters times copies, never past the largest number
    if self.grown > 1 << 22 {                                                   // 4 million letters
      return ControlFlow::Break(refuse("the rows compared here are too large \
        or nested too deep: join a table of the values, or compare column by \
        column"));                                                              // two ways to write it that stay small
    }                                                                           // it is within the limit
    ControlFlow::Continue(())                                                   // it fits
  }                                                                             // self.grown stays at the new sum for the next call
}                                                                               // the 4 million hold for names and rows together

impl VisitorMut for Normalizer<'_> {                                            // what is done at each part of the tree
  type Break = SqlParseError;                                                   // a part that would have no effect

  fn pre_visit_statement(&mut self, stmt: &mut Statement)                       // the first look at the whole statement
    -> ControlFlow<SqlParseError> {                                             // an error when a clause would have no effect
    match stmt {                                                                // the names that are no relations to the visitor
      Statement::CreateTable(ct) => local(&mut ct.name),                        // the new table
      Statement::CreateView(v) => local(&mut v.name),                           // the new view
      Statement::Insert(ast::Insert { table: TableObject::TableName(name),      // INSERT INTO t
        .. }) => local(name),                                                   // OVERWRITE and the rest do not matter to the name
      Statement::Drop { names, .. } => names.iter_mut().for_each(local),        // each one
      Statement::ExplainTable { table_name, .. } => local(table_name),          // DESCRIBE
      _ => {}                                                                   // the rest has none
    }                                                                           // names in FROM get the same treatment in pre_visit_relation
    match stmt {                                                                // the clauses the planner would miss or refuse
      Statement::CreateTable(ct) if ct.columns.is_empty()                       // CREATE TABLE t () with nothing inside
        && ct.query.is_none() =>                                                // and no AS SELECT either
        return ControlFlow::Break(                                              // refused here, before anything is stored
        refuse("CREATE TABLE needs a column or a query")),                      // L has no table without columns
      Statement::CreateTable(ct) => {                                           // any other CREATE TABLE
        let mut meta = CreateTableMeta {                                        // what the plan will not tell the caller
          name: obj_name(&ct.name),                                             // the exact name of the table
          or_replace: ct.or_replace,                                            // with or without OR REPLACE
          if_not_exists: ct.if_not_exists,                                      // with or without IF NOT EXISTS
          ..Default::default()                                                  // no keys and no order so far
        };                                                                      // the loops below fill in the keys and the order
        for col in &mut ct.columns {                                            // each column that is declared
          if is_uuid_type(&col.data_type) {                                     // a UUID is stored in 16 bytes
            meta.guid_cols.insert(col.name.value.clone());                      // the exact name
          }                                                                     // any other type needs no note
          normalize_data_type(&mut col.data_type, self.is_ch, self.rewrites)?;  // the type in words that the planner knows
          for opt in &col.options {                                             // what follows the type
            match opt.option {                                                  // what is said about the column
              ColumnOption::PrimaryKey(_) => push_unique(&mut meta.primary_keys,// id bigint PRIMARY KEY
                &col.name.value),                                               // the first key column is the first one marked
              ColumnOption::Null | ColumnOption::NotNull                        // any column of L can hold a null
                | ColumnOption::Unique(_) | ColumnOption::Comment(_) => {}      // UNIQUE and COMMENT have no place in L either
              _ => return ControlFlow::Break(                                   // DEFAULT, CHECK, GENERATED
                refuse(&format!("{} of column \"{}\" is not supported",         // it would change what INSERT stores
                opt.option, col.name.value))),                                  // which option, and of which column
            }                                                                   // every option makes a key, has no effect here or is refused
          }                                                                     // the options of this column are read
        }                                                                       // types and keys declared with a column are known
        for c in &ct.constraints {                                              // what stands behind the columns
          if let TableConstraint::PrimaryKey(pk) = c {                          // PRIMARY KEY (a, b)
            for ic in &pk.columns {                                             // each key column is an index expression
              if let Err(e) = key_names("PRIMARY KEY", &ic.column.expr,         // only the name of a column may be a key
                &mut meta.primary_keys) {                                       // behind the keys found so far
                return ControlFlow::Break(e);                                   // such as lower(sym)
              }                                                                 // it is a name
            }                                                                   // next key column
          }                                                                     // other constraints are left to the planner
        }                                                                       // the planner refuses a CHECK or FOREIGN KEY by itself
        if let Some(pk_expr) = ct.primary_key.take() {                          // PRIMARY KEY as a clause behind ENGINE, in ClickHouse
          if let Err(e) = key_names("PRIMARY KEY", &pk_expr,                    // it may be one name or a tuple of them
            &mut meta.primary_keys) {                                           // added to the same list
            return ControlFlow::Break(e);                                       // a key that is an expression
          }                                                                     // all of them are names
        }                                                                       // it goes, for the planner has no such clause
        if let Some(ob) = ct.order_by.take() {                                  // taken out, for the planner does not know it here
          let es = match &ob {                                                  // both ways to write it, as one list
            OneOrManyWithParens::One(e) => std::slice::from_ref(e),             // ORDER BY a
            OneOrManyWithParens::Many(es) => es                                 // ORDER BY (a, b)
          };                                                                    // one name without brackets counts as a list of one
          if let Err(e) = es.iter().try_for_each(|e| key_names("ORDER BY", e,   // each must be the name of a column
            &mut meta.order_by)) {                                              // the first one sorts first
            return ControlFlow::Break(e);                                       // an expression, which L could not keep in order
          }                                                                     // the order can be kept
        }                                                                       // the table keeps the order of its rows
        if let CreateTableOptions::Plain(opts) = &mut ct.table_options {        // options written without a keyword
          let engine = |o: &SqlOption| match o {                                // what one option says about the engine
            SqlOption::NamedParenthesizedList(l)                                // ENGINE = name or ENGINE = name(..)
              if l.key.value.eq_ignore_ascii_case("engine") =>                  // the word may be in any case
              Some(l.name.as_ref().map_or(String::new(),                        // the engine's name, empty if there is none
              |n| n.value.to_ascii_lowercase())),                               // in lower case, to compare it
            _ => None                                                           // an option that names no engine
          };                                                                    // none for every option but ENGINE
          unread(&[(opts.iter().filter_map(engine)                              // each engine that was named
            .any(|e| !["memory", "mergetree", "log", "tinylog", "stripelog"]    // these keep every row as it was inserted
            .contains(&e.as_str())), "ENGINE can be MergeTree, Memory or Log: \
            the others merge, drop or fetch rows, which a table of L does \
            not")])?;                                                           // SummingMergeTree, for one, adds rows up
          opts.retain(|o| engine(o).is_none());                                 // a plain engine says nothing more
          if opts.is_empty() {                                                  // nothing else was given
            ct.table_options = CreateTableOptions::None;                        // so the clause goes
          }                                                                     // an unknown option stays and is refused by the planner
        }                                                                       // WITH (...) and TBLPROPERTIES (...) stay, and are refused too
        self.ct_meta = Some(meta);                                              // for the caller, who makes the table
      }                                                                         // what is left in the tree, the planner can read
      Statement::Insert(ins) => {                                               // INSERT INTO t SETTINGS ..
        ins.settings = None;                                                    // settings of a server, which L does not have
      }                                                                         // a SETTINGS behind VALUES was cut with the tokens
      Statement::CreateView(v) => return unread(&[                              // the parts a view cannot keep
        (v.temporary, "TEMP is not supported: a view lasts until it is dropped \
          or the process ends"),                                                // as for a table
        (v.materialized || !v.columns.is_empty(), "CREATE VIEW takes neither \
          MATERIALIZED nor a column list: name the columns in the query"),      // it is a query with a name
        (v.or_alter || v.secure || v.copy_grants || v.with_no_schema_binding    // OR ALTER, SECURE, COPY GRANTS and the like
          || v.to.is_some() || v.params.is_some() || v.comment.is_some()        // TO a table, parameters, COMMENT
          || !v.cluster_by.is_empty() || v.options != CreateTableOptions::None, // CLUSTER BY and WITH (..)
          "CREATE VIEW takes no options: write CREATE [OR REPLACE] VIEW name \
            AS SELECT .."),                                                     // the form that works
      ]),                                                                       // the rest is a plain view
      Statement::Drop { cascade, restrict, purge, .. } =>                       // DROP with one of these words
        return unread(                                                          // none of them would do anything
        &[(*cascade || *restrict || *purge, "DROP takes no CASCADE, RESTRICT \
        or PURGE: a view of the table stays, drop it by its name")]),           // no DROP looks for the views that read the table
      Statement::ShowColumns { extended, full, .. } =>                          // SHOW EXTENDED COLUMNS, SHOW FULL COLUMNS
        return unread(                                                          // the answer has the same columns for all
        &[(*extended || *full,                                                  // one of the two words was written
        "SHOW COLUMNS takes neither EXTENDED nor FULL: leave the word out")]),  // there is one form only
      Statement::ExplainTable { hive_format, .. } =>                            // DESCRIBE EXTENDED t
        return unread(                                                          // this statement has a single form as well
        &[(hive_format.is_some(),                                               // any such word
        "DESCRIBE takes neither EXTENDED nor FORMATTED: leave the word out")]), // the plain form says all that is known
      _ => {}                                                                   // other statements have no such clause
    }                                                                           // every clause that would be ignored has been named
    ControlFlow::Continue(())                                                   // now the parts of the statement
  }                                                                             // what is left of the statement can be planned or handled here

  fn pre_visit_relation(&mut self, rel: &mut ObjectName)                        // each table that is read or written
    -> ControlFlow<SqlParseError> {                                             // it only renames, and never fails
    if !(rel.0.len() == 2 && rel.0[1].as_ident()                                // public.x
      .is_some_and(|t| self.ctes.contains(&t.value))) {                         // where x is also a name of a WITH
      local(rel);                                                               // public.t becomes t
    }                                                                           // public.x stays, for it means the table and not the WITH
    if self.is_ch {                                                             // ClickHouse has catalog tables of its own
      match obj_name(rel).to_ascii_lowercase().as_str() {                       // the catalog is found in any case
        "system.tables" | "information_schema.tables" =>                        // the list of the tables
          *rel = qualified_obj_name("information_schema", "tables"),            // one table for both names
        "system.columns" | "information_schema.columns" =>                      // the list of all columns
          *rel = qualified_obj_name("information_schema", "columns"),           // it has the columns of PostgreSQL's catalog
        _ => {}                                                                 // a table of the user
      }                                                                         // other tables of the system schema are not offered
    }                                                                           // PostgreSQL's names are the planner's already
    ControlFlow::Continue(())                                                   // the name is settled
  }                                                                             // the visitor calls this for each side of a join as well

  fn post_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<SqlParseError> {// when the parts inside are done
    match expr {                                                                // the expressions that need another form
      Expr::Cast { data_type, expr: x, .. } => {                                // CAST(x AS type), x::type
        let mut x = x.as_mut();                                                 // what is cast
        while let Expr::Nested(y) = x { x = y; }                                // without its brackets
        if let Expr::Value(v) = x { utc(data_type, &mut v.value)?; }            // '..+02'::timestamptz
        normalize_data_type(data_type, self.is_ch, self.rewrites)?;             // the type in the planner's words
        if let ast::DataType::Time(p @ Some(_), _) = data_type {                // CAST(x AS TIME(p))
          let p = p.take().unwrap_or(6);                                        // the planner knows TIME without digits only
          *expr = time_round(expr.clone(), p);                                  // so a function rounds to them
        }                                                                       // any other type
      }                                                                         // the cast itself stays: the planner does it
      Expr::TypedString(t) if matches!(t.data_type, ast::DataType::Time(Some(_),// TIME(3) '12:00:00.1234'
        _)) => {                                                                // with digits; without them nothing is to be done
        if let ast::DataType::Time(p, _) = &mut t.data_type {                   // it is one
          let p = p.take().unwrap_or(6);                                        // the digits, taken off the type
          *expr = time_round(expr.clone(), p);                                  // rounded by the same function
        }                                                                       // the guard let only a TIME through
      }                                                                         // without digits the planner reads the literal itself
      Expr::TypedString(t) => utc(&t.data_type, &mut t.value.value)?,           // TIMESTAMPTZ '..+02'
      Expr::Substring { expr: x, substring_from: Some(from), substring_for, .. }// substring(x, from, count)
        if self.is_ch && !matches!(from.as_ref(), Expr::Value(v)                // in ClickHouse a start below 0 counts from the end
        if matches!(&v.value, Value::Number(n, _) if n != "0")) => {            // a plain positive number means the same in both
        let all = form("9223372036854775807", &[]).map(Box::new);               // to the end
        let args = [Some(x.clone()), Some(from.clone()), substring_for.take()   // the text, the start and the length
          .or(all)].into_iter().flatten().map(|a| *a).collect::<Vec<_>>();      // without a length up to the end
        if let Some(e) = form("ch_substring(_1, _2, _3)", &args) { *expr = e; } // this text always parses, so the call takes its place
      }                                                                         // not for ClickHouse: PostgreSQL counts from 1 only, as the planner does
      Expr::Like { escape_char: None, .. }                                      // s LIKE 'C:\\dir%'
        | Expr::ILike { escape_char: None, .. } if self.is_ch =>                // with ESCAPE the text says itself what it means
        patterns(expr, true),                                                   // ClickHouse's rule for a backslash
      Expr::BinaryOp { op: BinaryOperator::PGRegexMatch                         // s ~ 'a.b'
        | BinaryOperator::PGRegexIMatch | BinaryOperator::PGRegexNotMatch       // ~* and !~
        | BinaryOperator::PGRegexNotIMatch, .. } => patterns(expr, self.is_ch), // !~*: the pattern is on the right
      Expr::UnaryOp { op: ast::UnaryOperator::Minus, expr: x }                  // - -a
        if matches!(x.as_ref(), Expr::UnaryOp { op: ast::UnaryOperator::Minus,  // a minus in front of another minus
        .. }) => {                                                              // whatever stands behind it
        **x = Expr::Nested(Box::new(x.as_ref().clone()));                       // -(-a): written without a blank, the two would begin a comment
      }                                                                         // the brackets keep the text of the statement whole
      Expr::BinaryOp { left, op: op @ (BinaryOperator::Eq                       // (a, b) = (c, d)
        | BinaryOperator::NotEq | BinaryOperator::Lt | BinaryOperator::LtEq     // rows can be different or have an order too
        | BinaryOperator::Gt | BinaryOperator::GtEq), right } if !self.is_ch => // PostgreSQL's rule; ClickHouse's tuples stay as they are
        {                                                                       // the body of this rule
        if let (Expr::Tuple(l), Expr::Tuple(r)) =                               // a row on the left and a row on the right
          (left.as_ref(), right.as_ref()) {                                     // anything else is compared by the planner
          if l.len() == r.len() && !l.is_empty() {                              // of one length; else the planner says so
            self.grow(l, 2)?;                                                   // an order needs each item twice
            self.grow(r, 2)?;                                                   // on both sides
            *expr = rows(l, op, r);                                             // item by item
          }                                                                     // rows of other lengths stay, and fail in the planner
        }                                                                       // two plain values
      }                                                                         // left and right were visited before, so rows inside are done
      Expr::InList { expr: x, list, negated } if !self.is_ch => {               // (a, b) IN ((c, d), ..)
        if let Expr::Tuple(l) = x.as_ref() {                                    // a row
          self.grow(l, list.len())?;                                            // it stands beside each row of the list
          let any = list.iter().map(|r| match r {                               // the row beside each row of the list
            Expr::Tuple(r) if r.len() == l.len() =>                             // a row of the same length
              Some(rows(l, &BinaryOperator::Eq, r)),                            // equal when all items are equal
            _ => None                                                           // one that does not fit ends it all
          }).collect::<Option<Vec<_>>>();                                       // all the comparisons, or none
          if let Some(any) = any.filter(|v| !v.is_empty()) {                    // all are such rows
            let any = Expr::Nested(                                             // in brackets, for NOT may stand in front
              Box::new(halve(any, |a, b| pair(a, BinaryOperator::Or, b))));     // equal to the first, or to the second ..
            *expr = if *negated {                                               // NOT IN
              Expr::Nested(Box::new(Expr::UnaryOp { op: ast::UnaryOperator::Not,// not equal to any of them
                expr: Box::new(any) }))                                         // a null inside can still make this null, as in PostgreSQL
            } else { any };                                                     // IN alone
          }                                                                     // the planner says what is wrong
        }                                                                       // one value
      }                                                                         // ClickHouse compares its tuples in the planner
      Expr::Function(func) => {                                                 // any call of a function
        if let (true, Some(WindowType::WindowSpec(w))) =                        // OVER (.. ORDER BY ..)
          (self.is_ch, &mut func.over) {                                        // only ClickHouse's default differs from the planner's
          nulls_last(&mut w.order_by);                                          // the same default
        }                                                                       // not a window
        let (many, distinct, nulls) = (of_rows(func), is_distinct(func),        // what the call says, before it is rewritten
          func.null_treatment.clone());                                         // IGNORE NULLS or RESPECT NULLS, if written
        let formed = if self.is_ch { ch_form(func)? } else { None };            // ClickHouse's names
        let one = formed.is_some();                                             // a function of one row
        let repl = match formed {                                               // what the call becomes, if it is no longer that call
          None if self.is_ch => rewrite_ch_function(func, self.rewrites),       // an aggregate, a combinator or another name
          e => e                                                                // the form found above, or none in PostgreSQL
        };                                                                      // none: func is still the call to run
        let name = obj_name(&func.name).to_ascii_lowercase();                   // the planner's name
        let row = match &repl {                                                 // whether it works on one row, not on many
          None => crate::udfs::of_a_row(&name),                                 // the call itself, perhaps with a new name
          Some(Expr::Function(f)) => crate::udfs::of_a_row(&obj_name(&f.name)   // another function has taken its place
            .to_ascii_lowercase()),                                             // names are compared in lower case
          Some(e) => one || !matches!(e, Expr::Nested(_))                       // CASE is of one row; sumIf of a constant is in brackets
        };                                                                      // an aggregate may have the clauses, a function of one row not
        unread(&[                                                               // the planner, or the new name, would leave them out
          (many && row, &format!("DISTINCT, ORDER BY, FILTER, WITHIN GROUP, \
            IGNORE NULLS and OVER belong to aggregates and window functions, \
            and {name} is a function of one row")),                             // such as abs(DISTINCT a)
          (distinct && (repl.is_some() || !is_distinct(func)                    // DISTINCT was written and would get lost
            || ["lag", "lead", "nth_value", "quantile_val", "approx_median",    // these functions would not look at it
            "approx_percentile_cont", "approx_percentile_cont_with_weight"]     // the engine's quantiles that estimate
            .contains(&name.as_str())), "DISTINCT is not supported in this \
            function: select the DISTINCT rows in a subquery"),                 // such as sumIf(DISTINCT a, c)
          (nulls.is_some() && (repl.is_some() || nulls != func.null_treatment), // the word would be lost, or turned into its opposite
            "this function takes neither IGNORE NULLS nor RESPECT NULLS: \
              filter the nulls, or use array_agg"),                             // groupArray leaves nulls out in any case
        ])?;                                                                    // nothing is lost
        if let Some(repl) = repl { *expr = repl; }                              // another expression, or the function
        let mut e = expr;                                                       // a form stands in brackets
        while let Expr::Nested(x) = e { e = x; }                                // the call inside them
        patterns(e, self.is_ch);                                                // whose pattern is written for a server
      }                                                                         // a plain call goes on under its new name
      _ => {}                                                                   // other expressions mean the same everywhere
    }                                                                           // their parts were changed where it was needed
    ControlFlow::Continue(())                                                   // the expression is ready
  }                                                                             // the parts of what was put in are not visited again

  fn pre_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<SqlParseError> { // before its parts
    let no = |e: &Expr| matches!(e, Expr::InSubquery { expr, negated: false,    // is it (a, b) IN (SELECT ..)
      .. } if matches!(**expr, Expr::Tuple(_)));                                // with a row on the left, not one value
    match expr {                                                                // four forms
      Expr::Cast { data_type: t @ (DataType::Numeric(PrecisionAndScale(38, 10)) // x::numeric looks the same as numeric(38, 10) later
        | DataType::Decimal(PrecisionAndScale(38, 10))                          // decimal is another word for numeric
        | DataType::Dec(PrecisionAndScale(38, 10))), expr: x, .. }              // and so is dec
        if !self.is_ch => {                                                     // a rule of PostgreSQL's types only
        *t = DataType::Numeric(ast::ExactNumberInfo::None);                     // so it is one
        let Some(cut) = parsed(&format!("round(CAST({} AS {t}), 10)",           // rounded to ten digits after the point
          text_of(x))) else {                                                   // the value as text
          return ControlFlow::Break(refuse("this cast to numeric is not \
            supported: put its value into a subquery"))                         // never left out: the digits would be wrong
        };                                                                      // the text has parsed
        *expr = cut;                                                            // with the ten digits that were asked for
      }                                                                         // other precisions are the planner's own rounding
      Expr::Cast { data_type: ast::DataType::Array(                             // ARRAY[2.5, x]::int[]
        ArrayElemTypeDef::SquareBracket(t, _)), expr: x, .. } if !self.is_ch    // the type of the items, one level deep
        && !matches!(**t, ast::DataType::Array(_)) => {                         // arrays of arrays are left to the planner
        if let Expr::Array(a) = x.as_mut() {                                    // the values are there
          for e in &mut a.elem {                                                // each value of the array
            *e = parsed(&format!("CAST({} AS {})", text_of(e), text_of(t)))     // by the rules for its own type, such as rounding
              .unwrap_or(e.clone());                                            // as it was, should the text not parse
          }                                                                     // every item has the new type
        }                                                                       // an array from elsewhere is cast as a whole
      }                                                                         // an empty array gets its type from the cast around it
      Expr::AtTimeZone { timestamp, time_zone } if !self.is_ch                  // AT TIME ZONE of a time that has a zone
        && zoned(timestamp) => {                                                // what comes out is the time on the clocks there
        let there = parsed(&format!("to_local_time(arrow_cast(({})\
          ::timestamptz, 'Timestamp(Nanosecond, Some(\"UTC\"))') \
          AT TIME ZONE {})", text_of(timestamp), text_of(time_zone)));          // first the moment in UTC, then the clocks there
        if let Some(e) = there { *expr = e; }                                   // the time there, unless the zone cannot be read as text
      }                                                                         // a time without a zone is left to the planner's AT TIME ZONE
      Expr::InSubquery { expr: x, negated: true, .. }                           // (a, b) NOT IN (SELECT ..)
        if matches!(**x, Expr::Tuple(_)) =>                                     // one value alone is no problem
        return ControlFlow::Break(refuse(NOT_IN)),                              // a null inside would count as a difference
      Expr::UnaryOp { op: ast::UnaryOperator::Not, expr: x }                    // NOT ((a, b) IN (SELECT ..))
        if match x.as_ref() {                                                   // with brackets around it or without
        Expr::Nested(x) => no(x),                                               // look inside the brackets
        x => no(x)                                                              // the IN itself
      } => return ControlFlow::Break(refuse(NOT_IN)),                           // it means the same as NOT IN
      _ => {}                                                                   // no other expression turns its parts round
    }                                                                           // these must be seen whole: later their parts have changed
    ControlFlow::Continue(())                                                   // on into the parts of the expression
  }                                                                             // what was put in here is visited like the rest

  fn pre_visit_select(&mut self, select: &mut Select)                           // one SELECT, before its joins and expressions
    -> ControlFlow<SqlParseError> {                                             // an error when a part of it would be ignored
    let (ast::GroupByExpr::All(with) | ast::GroupByExpr::Expressions(_, with)) =// what stands behind the keys
      &select.group_by;                                                         // of GROUP BY ALL or of GROUP BY a, b
    unread(&[                                                                   // the planner reads neither
      (!with.is_empty(), "GROUP BY .. WITH ROLLUP, CUBE or TOTALS is not \
        supported: write GROUP BY ROLLUP (a, b), CUBE (a, b) or GROUPING SETS \
        ((a, b), ())"),                                                         // the keys alone would be grouped
      (select.into.is_some(), "SELECT .. INTO is not supported: write CREATE \
        TABLE name AS SELECT .."),                                              // that is how a query makes a table
      (!select.connect_by.is_empty(),                                           // a query that follows a tree of rows
        "START WITH .. CONNECT BY is not supported: write WITH RECURSIVE"),     // the standard's way to do it
    ])?;                                                                        // neither was written
    if let Some(pre) = select.prewhere.take() {                                 // ClickHouse's filter before WHERE
      *self.rewrites |= RW_PREWHERE;                                            // .sql.explain names it
      select.selection = Some(match select.selection.take() {                   // one filter
        Some(wh) => pair(Expr::Nested(Box::new(pre)), BinaryOperator::And,      // both filters must hold
          Expr::Nested(Box::new(wh))),                                          // in brackets of its own: an OR inside would come apart
        None => pre,                                                            // it alone
      });                                                                       // the engine reads the filter first in any case
    }                                                                           // no PREWHERE
    if self.is_ch { self.stand(select)?; }                                      // the names of the select list
    for w in select.named_window.iter_mut().filter(|_| self.is_ch) {            // WINDOW w AS (.. ORDER BY ..)
      if let ast::NamedWindowExpr::WindowSpec(w) = &mut w.1 {                   // a window that is spelled out
        nulls_last(&mut w.order_by);                                            // nulls last, as in OVER (..)
      }                                                                         // WINDOW a AS b has no order of its own
    }                                                                           // next window
    select.from.iter().try_for_each(joins)                                      // each item of FROM
  }                                                                             // the select list and WHERE are visited after this

  fn pre_visit_table_factor(&mut self, tf: &mut TableFactor)                    // one item of FROM
    -> ControlFlow<SqlParseError> {                                             // an error when a word in it would be ignored
    const SAMPLE: &str = "TABLESAMPLE and SAMPLE are not supported: filter \
      with WHERE random() < 0.1, or take ORDER BY random() LIMIT 100";          // two ways to take a part of the rows
    const NUMBERS: &str = "WITH ORDINALITY is not supported: number the rows \
      with row_number() OVER ()";                                               // how to number rows instead
    let alias = match tf {                                                      // each kind of table, and its name
      TableFactor::NestedJoin { table_with_joins, alias } => {                  // (a JOIN b ON ..) AS x
        joins(table_with_joins)?;                                               // the joins inside follow the same rules
        alias                                                                   // the name of the whole
      }                                                                         // names inside the brackets are visited one by one
      TableFactor::Table { sample, with_ordinality, with_hints, version,        // a table, or a function such as generate_series(1, 9)
        partitions, json_path, index_hints, alias, .. } => {                    // with everything that can stand beside its name
        unread(&[                                                               // the planner reads the name and the arguments
          (sample.is_some(), SAMPLE),                                           // every row would be read
          (*with_ordinality, NUMBERS),                                          // the column would be missing
          (!with_hints.is_empty() || version.is_some() || !partitions.is_empty()// WITH (NOLOCK), FOR SYSTEM_TIME, PARTITION (p)
            || json_path.is_some() || !index_hints.is_empty(),                  // a path into JSON, USE INDEX
            "a table in FROM takes no hints, version or partition: write its \
              name alone"),                                                     // the name is all that works
        ])?;                                                                    // none was written
        alias                                                                   // its other name
      }                                                                         // the tables of the workspace come through here
      TableFactor::Derived { sample, alias, .. } => {                           // (SELECT ..) AS q
        unread(&[(sample.is_some(), SAMPLE)])?;                                 // a sample of its rows
        alias                                                                   // the name of the subquery
      }                                                                         // the subquery is visited as a query of its own
      TableFactor::Function { with_ordinality, alias, .. } => {                 // LATERAL f(x)
        unread(&[(*with_ordinality, NUMBERS)])?;                                // a number for each of its rows
        alias                                                                   // the name of its answer
      }                                                                         // a table with arguments comes as TableFactor::Table instead
      _ => return ControlFlow::Continue(()),                                    // the planner answers or refuses the others
    };                                                                          // every item left here can have another name
    let Some(alias) = alias else { return ControlFlow::Continue(()) };          // no other name
    unread(&[                                                                   // words that are no names
      (self.is_ch && !alias.explicit && ["any", "paste"].iter()                 // a ANY JOIN b: the parser takes ANY for a's other name
        .any(|w| alias.name.value.eq_ignore_ascii_case(w)),                     // any AS any is fine, for there AS was written
        "ANY JOIN and PASTE JOIN are not supported: join a subquery with LIMIT \
          1 BY the key, or with row_number()"),                                 // two ways to have one partner for each row
      (alias.columns.iter().any(|c| c.data_type.is_some()),                     // AS q (x int)
        "a name in FROM takes no types: write AS q (x, y) and cast in the \
          select list"),                                                        // the types would not be used
    ])                                                                          // else it is a name
  }                                                                             // the item is only judged, not changed

  fn pre_visit_query(&mut self, query: &mut Query)                              // a query or subquery, before the tables in it
    -> ControlFlow<SqlParseError> {                                             // an error when a clause of it would be ignored
    let fill = query.order_by.as_ref().is_some_and(|o| o.interpolate.is_some()  // rows that ClickHouse would add to the answer
      || matches!(&o.kind, ast::OrderByKind::Expressions(es) if es.iter()       // WITH FILL stands behind a key
      .any(|e| e.with_fill.is_some())));                                        // one such key is enough
    unread(&[                                                                   // what may follow a query
      (!query.locks.is_empty(), "FOR UPDATE and FOR SHARE are not supported: \
        no row is ever locked, so leave the clause out"),                       // there are no transactions to protect
      (query.for_clause.is_some(), "FOR JSON, FOR XML and FOR BROWSE are not \
        supported: the answer is a table"),                                     // forms of output of another database
      (fill, "ORDER BY .. WITH FILL and INTERPOLATE are not supported: join \
        generate_series(..) for the missing rows"),                             // a join adds the missing rows
      (query.order_by.as_ref()                                                  // ORDER BY ALL
        .is_some_and(|o| matches!(o.kind, ast::OrderByKind::All(_))),           // LIMIT BY needs to know the keys
        "ORDER BY ALL is not supported: name the columns, or write their \
          numbers"),                                                            // both ways work
    ])?;                                                                        // none was written
    sets(&query.body, self.is_ch)?;                                             // EXCEPT and INTERSECT
    if self.is_ch { to_last(query)?; }                                          // a UNION's LIMIT belongs to its last SELECT there
    self.ctes.extend(query.with.iter().flat_map(|w| &w.cte_tables)              // the names that WITH gives in this query
      .map(|c| c.alias.name.value.clone()));                                    // exact names, as everywhere here
    ControlFlow::Continue(())                                                   // the body and the CTEs come next
  }                                                                             // LIMIT BY waits until the names in it are settled

  fn post_visit_query(&mut self, query: &mut Query)                             // a query whose parts are all done
    -> ControlFlow<SqlParseError> {                                             // an error when LIMIT BY cannot be written otherwise
    if !self.is_ch {                                                            // PostgreSQL has nothing left to do
      return ControlFlow::Continue(());                                         // its limits are the planner's
    }                                                                           // from here on it is ClickHouse
    if let Some(OrderBy { kind: ast::OrderByKind::Expressions(es), .. }) =      // the keys of the query's own ORDER BY
      &mut query.order_by {                                                     // if there are any
      nulls_last(es);                                                           // ClickHouse's default
    }                                                                           // before LIMIT BY moves it
    // ClickHouse `LIMIT n BY ...` becomes `QUALIFY row_number() OVER (...) <= n`
    let (limit, offset, limit_by) = match query.limit_clause.take() {           // both spellings into one
      Some(LimitClause::LimitOffset { limit, offset, limit_by }) =>             // LIMIT n OFFSET m, or LIMIT n BY keys
        (limit, offset, limit_by),                                              // its three parts
      Some(LimitClause::OffsetCommaLimit { offset, limit }) => {                // LIMIT m, n is not PostgreSQL
        (Some(limit), Some(ast::Offset { value: offset,                         // n is the limit, m the number of rows to skip
          rows: ast::OffsetRows::None }), vec![])                               // and there are no keys
      }                                                                         // it is written back in PostgreSQL's order below
      None => (None, None, vec![]),                                             // no limit
    };                                                                          // the parts are owned here
    if limit_by.is_empty() {                                                    // an ordinary limit
      if limit.is_some() || offset.is_some() {                                  // put back what was written
        query.limit_clause = Some(LimitClause::LimitOffset { limit, offset,     // written as LIMIT n OFFSET m
          limit_by });                                                          // with an empty list of keys
      }                                                                         // no clause otherwise
    } else {                                                                    // LIMIT n BY keys
      query.limit_clause =                                                      // the BY part goes, an OFFSET stays
        offset.map(|o| LimitClause::LimitOffset { limit: None, offset: Some(o), // it skips rows of the whole answer
        limit_by: vec![] });                                                    // and it has no keys either
      *self.rewrites |= RW_LIMIT_BY;                                            // noted before the clause is known to fit
      limit_by_keys(query,                                                      // the filter that keeps n rows for each key
        limit.unwrap_or_else(|| Expr::Value(Value::Number("1".to_string(),      // one row, should no number be there
        false).into())), limit_by)?;                                            // and the keys themselves
    }                                                                           // the query's own LIMIT is gone, its OFFSET stays
    ControlFlow::Continue(())                                                   // the query is in the planner's syntax
  }                                                                             // the outer query comes after its subqueries
}                                                                               // the statement can be written out as PostgreSQL's text

/// ClickHouse puts nulls last in both directions unless told otherwise.
fn nulls_last(es: &mut [OrderByExpr]) {                                         // the keys of an ORDER BY
  es.iter_mut().for_each(|e| { e.options.nulls_first.get_or_insert(false); });  // PostgreSQL puts them first when descending
}                                                                               // a NULLS FIRST in the text wins

/// LIMIT n BY keys: QUALIFY row_number() OVER (PARTITION BY keys ORDER BY ..) <= n. What is done before it, DISTINCT among them, goes into a subquery.
fn limit_by_keys(query: &mut Query, n: Expr, mut keys: Vec<Expr>)               // n rows for each value of the keys
  -> ControlFlow<SqlParseError> {                                               // an error when the query has no place for it
  let mut order = match &query.order_by {                                       // which rows of a key come first
    Some(OrderBy { kind: ast::OrderByKind::Expressions(es), .. }) => es.clone(),// the order of the query itself
    _ => vec![]                                                                 // without one, any n rows will do
  };                                                                            // it is a copy: the query still sorts its answer
  if let SetExpr::Select(s) = query.body.as_ref() {                             // only a single SELECT can have DISTINCT ON
    unread(&[(matches!(s.distinct, Some(ast::Distinct::On(_))),                 // it also keeps one row for each key
      "DISTINCT ON and LIMIT BY do not go together: LIMIT 1 BY does what \
        DISTINCT ON does")])?;                                                  // both would choose rows by the same ORDER BY
  }                                                                             // any other query can go on
  if !matches!(query.body.as_ref(), SetExpr::Select(s) if s.distinct.is_none()  // a UNION, or a SELECT with DISTINCT
    && s.qualify.is_none()) {                                                   // or with a filter on windows already
    let Some(Expr::Subquery(q)) =                                               // it becomes a subquery
      parsed(&format!("(SELECT * FROM ({}) AS __lsql_lb)",                      // its rows are counted, and its columns are the names
        text_of(&query.body))) else {                                           // the query as it was
      return ControlFlow::Break(refuse("LIMIT BY cannot follow this query: put \
        the query into FROM (..) AS q"))                                        // never left out without a word
    };                                                                          // the subquery has parsed
    query.body = q.body;                                                        // around it
  }                                                                             // a plain SELECT
  let SetExpr::Select(select) = query.body.as_mut() else {                      // the SELECT that gets the filter
    return ControlFlow::Continue(())                                            // not reached: anything else was wrapped above
  };                                                                            // it is one by now
  let named: Vec<(String, Expr)> = select.projection.iter()                     // the names given in the select list
    .filter_map(|i| match i {                                                   // from the left
    SelectItem::ExprWithAlias { expr, alias } =>                                // an expression AS a name
      Some((alias.value.clone(), expr.clone())),                                // what the name is short for
    _ => None                                                                   // a plain column is found without help
  }).collect();                                                                 // the borrow of the body ends here
  let places: Vec<Option<Expr>> = select.projection.iter().scan(true,           // what LIMIT 1 BY 1 and ORDER BY 2 point to
    |known, i| Some(match i {                                                   // each name with its expression
      SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. }    // one column of the answer
        if *known => Some(e.clone()),                                           // and all before it are, too
      _ => { *known = false; None }                                             // a * has any number of columns
    })).collect();                                                              // a copy, as with the names
  let mean = |e: &mut Expr| {                                                   // a name of the select list goes before a column, as in ORDER BY
    if let Some((_, x)) = named.iter()                                          // is it one of those names
      .find(|(name, _)| matches!(e, Expr::Identifier(id)                        // a name that stands alone, without a table
      if id.value == *name)) {                                                  // names are compared exactly
      *e = Expr::Nested(Box::new(x.clone()));                                   // what it stands for, in brackets
    }                                                                           // it is a column, or something larger
    ControlFlow::<()>::Continue(())                                             // the next one
  };                                                                            // it borrows nothing of the query, for `named` is a copy
  for e in keys.iter_mut().chain(order.iter_mut().map(|o| &mut o.expr)) {       // a number alone is a place in the select list
    if !constant(e) { continue; }                                               // a column, or something made from one
    let at = e.to_string().parse::<usize>().ok()                                // 1 is the first; 1 + 1 and '1' are no places
      .filter(|&n| (1..=places.len()).contains(&n));                            // or there is no such place
    let Some(Some(x)) = at.map(|n| places[n - 1].clone()) else {                // or it is behind a *
      return ControlFlow::Break(refuse("in LIMIT BY, and in the ORDER BY of a \
        query with it, name the column instead of a constant"))                 // the window would take it for one value of all rows
    };                                                                          // the expression at that place
    *e = Expr::Nested(Box::new(x));                                             // instead of the number
  }                                                                             // now no key is a constant
  let _ = ast::visit_expressions_mut(&mut keys, mean);                          // LIMIT 1 BY x may mean an expression called x
  let _ = ast::visit_expressions_mut(&mut order, mean);                         // and in the order
  let text = |es: Vec<String>| es.join(", ");                                   // expressions as SQL text, for the window written below
  let order = if order.is_empty() {                                             // the order inside each key
    String::new()                                                               // none: the window has no ORDER BY
  } else {                                                                      // the keys of the query's order
    format!(" ORDER BY {}", text(order.iter().map(text_of)                      // as they are written there
      .collect()))                                                              // with DESC and NULLS LAST
  };                                                                            // it starts with a blank, or is empty
  let Some(rank) =                                                              // the filter as one expression
    parsed(&format!("row_number() OVER (PARTITION BY {}{order}) <= {}",         // the rows of each key get numbers from 1
    text(keys.iter().map(text_of).collect()), text_of(&n))) else {              // the keys, separated by commas, and how many rows
    return ControlFlow::Break(                                                  // better an error than all the rows
      refuse(                                                                   // with a way around it
      "LIMIT BY does not take these expressions: name them in a subquery"))     // there each expression has a plain name
  };                                                                            // the filter has parsed
  select.qualify = Some(rank);                                                  // WHERE could not see a window function
  ControlFlow::Continue(())                                                     // the planner does the rest
}                                                                               // the rank is no column, so the answer keeps its shape

/// 1, -1 or (1 + 0): an expression of literals alone.
fn constant(e: &Expr) -> bool {                                                 // no column and no function in it
  ast::visit_expressions(e, |x| if matches!(x, Expr::Value(_) | Expr::Nested(_) // literals and brackets
    | Expr::UnaryOp { .. } | Expr::BinaryOp { .. } | Expr::Cast { .. }) {       // signs, operators and casts between them
    ControlFlow::Continue(()) } else { ControlFlow::Break(()) }).is_continue()  // the first other part ends the search
}                                                                               // it also holds for null, which is a literal

fn is_distinct(f: &Function) -> bool {                                          // f(DISTINCT x)
  matches!(&f.args, FunctionArguments::List(l) if l.duplicate_treatment == Some(// the word stands in front of the arguments
    DuplicateTreatment::Distinct))                                              // count(DISTINCT x), for one
}                                                                               // a call without brackets, such as current_date, has none

/// Whether a call has a clause that only a function of many rows can have.
fn of_rows(f: &Function) -> bool {                                              // one of six
  is_distinct(f) || f.filter.is_some() || f.over.is_some()                      // DISTINCT, FILTER (WHERE ..), OVER (..)
    || f.null_treatment.is_some() || !f.within_group.is_empty()                 // IGNORE NULLS, WITHIN GROUP (ORDER BY ..)
    || matches!(&f.args, FunctionArguments::List(l) if !l.clauses.is_empty())   // an ORDER BY among the arguments
}                                                                               // a call for which this is false can still be an aggregate

fn take_unnamed_exprs(args: &FunctionArguments) -> Option<Vec<Expr>> {          // the plain arguments of a call
  let FunctionArguments::List(list) = args else {                               // a subquery as argument, or no brackets at all
    return None;                                                                // has no list of arguments
  };                                                                            // it has a list
  list.args                                                                     // the arguments in brackets
    .iter()                                                                     // one after another
    .map(|a| match a {                                                          // each must be a plain expression
      FunctionArg::Unnamed(FunctionArgExpr::Expr(e)) => Some(e.clone()),        // f(x)
      _ => None,                                                                // f(name => x), f(*)
    })                                                                          // a name or a star has no value to rewrite
    .collect()                                                                  // one that is not plain, and there is no list
}                                                                               // the call itself is left as it was

/// A function that is an expression here; an error for a name that nobody has compared with ClickHouse's meaning.
fn ch_form(func: &mut Function) -> ControlFlow<SqlParseError, Option<Expr>> {   // none: a function of the engine, or a combinator
  let lower = func.name.to_string().to_ascii_lowercase();                       // its name
  let args = take_unnamed_exprs(&func.args).unwrap_or_default();                // f(*) has none
  if lower == "tostartofinterval" {                                             // its second argument is an INTERVAL
    return interval_start(&args).map_continue(Some);                            // it depends on the unit, so it has rules of its own
  }                                                                             // any other function
  if let Some((_, n, text)) = CH_FORM.iter().find(|f| f.0 == lower) {           // one of the forms
    unread(&[(args.len() != *n, &format!("{} takes {n} argument{}", func.name,  // too many or too few would be put in the wrong place
      if *n == 1 { "" } else { "s" }))])?;                                      // one argument, two arguments
    return ControlFlow::Continue(form(text, &args));                            // none here would mean that the form does not parse
  }                                                                             // another function
  let part = |s: &str| matches!(s, "if" | "multiif")                            // the names that rewrite_ch_function knows
    || matches!(s.strip_suffix("if").unwrap_or(s), "count" | "sum" | "avg"      // -If may follow any of these
    | "min" | "max" | "any" | "anylast" | "uniq" | "uniqexact" | "grouparray"   // the usual aggregates, and distinct counts
    | "argmin" | "argmax" | "sumdistinct" | "countdistinct" | "avgdistinct"     // the value at the least or greatest key; distinct values
    | "groupuniqarray" | "quantile" | "quantileexact" | "quantiledeterministic" // an array of distinct values; quantiles, exact or not
    | "quantiletdigest");                                                       // this one is an estimate in ClickHouse
  unread(&[(!part(&lower) && !CH_SAME.split_whitespace().any(|n| n == lower)    // a name from none of the lists
    && !CH_AS.iter().any(|n| n.0 == lower) && !crate::udfs::own(&lower),        // nor one that this library defines
    &format!("the function {} is not supported in the `ch dialect",             // an engine's function of that name may do something else
    func.name)), (lower.starts_with("quantile") && lower.ends_with("if")        // as the user wrote it
    && args.len() != 2, &format!("{} takes a value and a condition",            // without a condition it would count every row
    func.name))])?;                                                             // both are needed
  ControlFlow::Continue(None)                                                   // the engine's
}                                                                               // other names pass without a count of their arguments

/// toStartOfInterval(ts, INTERVAL n unit): seconds to days are counted, longer units only one at a time.
fn interval_start(args: &[Expr]) -> ControlFlow<SqlParseError, Expr> {          // the start of the interval
  use ast::DateTimeField::*;                                                    // the variants from Second to Year
  let what = if let [ts, Expr::Interval(i)] = args {                            // as it is written
    let n = i.value.to_string().trim_matches('\'').parse::<i64>().ok()          // how many units, as a number or as a text
      .filter(|n| *n > 0);                                                      // only a whole number above 0
    match (n, &i.leading_field) {                                               // of which
      (Some(1), Some(Week(_) | Weeks)) =>                                       // INTERVAL 1 WEEK
        form("CAST(date_trunc('week', _1) AS DATE)", &[ts.clone()]),            // the Monday, as a date
      (Some(1), Some(Month | Months)) =>                                        // INTERVAL 1 MONTH
        form("tostartofmonth(_1)", &[ts.clone()]),                              // the first of the month
      (Some(1), Some(Quarter)) => form("tostartofquarter(_1)", &[ts.clone()]),  // a date
      (Some(1), Some(Year | Years)) => form("tostartofyear(_1)", &[ts.clone()]),// the first of January
      (Some(n), Some(Second | Seconds)) =>                                      // INTERVAL 15 SECOND
        form(&format!("ch_interval(_1, {n}, 1)"), &[ts.clone()]),               // one unit is 1 second
      (Some(n), Some(Minute | Minutes)) =>                                      // INTERVAL 5 MINUTE
        form(&format!("ch_interval(_1, {n}, 60)"), &[ts.clone()]),              // one unit is 60 seconds
      (Some(n), Some(Hour | Hours)) =>                                          // INTERVAL 6 HOUR
        form(&format!("ch_interval(_1, {n}, 3600)"), &[ts.clone()]),            // counted from midnight of each day
      (Some(n), Some(Day | Days)) =>                                            // INTERVAL 7 DAY
        form(&format!("ch_interval(_1, {n}, 86400)"), &[ts.clone()]),           // counted from 1970-01-01
      _ => None,                                                                // several months
    }                                                                           // a count of 0 or a unit such as MILLISECOND ends here too
  } else { None };                                                              // another form
  match what {                                                                  // whether the interval can be done
    Some(e) => ControlFlow::Continue(e),                                        // the start of the interval, as an expression
    None => ControlFlow::Break(refuse("toStartOfInterval takes a time and \
      INTERVAL n SECOND, MINUTE, HOUR or DAY, or INTERVAL 1 WEEK, MONTH, \
      QUARTER or YEAR"))                                                        // the intervals that can be done
  }                                                                             // the message lists all that was matched above
}                                                                               // the caller puts it in the place of the call

fn rewrite_ch_function(func: &mut Function, rewrites: &mut u64)                 // changes a ClickHouse aggregate in place
  -> Option<Expr> {                                                             // or gives the expression that replaces it
  let lower = func.name.to_string().to_ascii_lowercase();                       // names of functions have no case

  if let Some(base) = match lower.strip_suffix("if").unwrap_or(&lower) {        // a quantile, with or without -If
    "quantile" | "quantiledeterministic" | "quantiletdigest" =>                 // for these the answer may lie between two values
      Some("quantile_val"),                                                     // one function does all three
    "quantileexact" => Some("quantile_exact"),                                  // the exact one gives a value that is there
    _ => None                                                                   // no quantile
  } {                                                                           // the engine's name of the function
    let level = std::mem::replace(&mut func.parameters,                         // the level, from the first brackets
      FunctionArguments::None);                                                 // which the engine does not have
    if let FunctionArguments::List(x) = &mut func.args {                        // without brackets there is no value to take a quantile of
      if lower.ends_with("if") && x.args.len() == 2 {                           // quantileIf(0.5)(x, c)
        if let Some(FunctionArg::Unnamed(FunctionArgExpr::Expr(c))) =           // the condition is the last argument
          x.args.pop() {                                                        // so only the value is left
          func.filter = Some(Box::new(c));                                      // FILTER (WHERE c)
        }                                                                       // `ch_form` has refused anything but two plain arguments
      }                                                                         // all rows
      match level {                                                             // which quantile
        FunctionArguments::List(level) => x.args.extend(level.args),            // the one named
        _ => x.args.push(                                                       // no level was named
          FunctionArg::Unnamed(                                                 // as one more argument
          FunctionArgExpr::Expr(Expr::Value(Value::Number("0.5".into(), false)  // 0.5, the median
          .into())))),                                                          // a number literal
      }                                                                         // the level stands behind the value, as quantile_val wants it
      *rewrites |= RW_PARAM_QUANTILE;                                           // the name follows the level: both or none
      func.name = simple_obj_name(base);                                        // of x at that level
    }                                                                           // a call without brackets stays as it is
    return None;                                                                // changed in place
  }                                                                             // no other function has brackets for parameters

  if lower == "if" || lower == "multiif" {                                      // if(c, a, b), multiIf(c1, a, c2, b, d)
    if let Some(args) = take_unnamed_exprs(&func.args) {                        // with plain arguments
      if args.len() >= 3 && args.len() % 2 == 1 {                               // pairs of a condition and a value, and one value more
        let mut iter = args.into_iter();                                        // taken out one by one, since the CASE owns them
        let mut conditions = Vec::with_capacity(iter.len() / 2);                // one WHEN for each pair
        while iter.len() > 1 {                                                  // until the last value alone is left
          conditions.push(ast::CaseWhen {                                       // WHEN c THEN a
            condition: iter.next().unwrap(),                                    // the condition
            result: iter.next().unwrap(),                                       // the value where it is true
          });                                                                   // an odd value left over is the ELSE
        }                                                                       // every pair is a WHEN
        *rewrites |= RW_CH_IF_FUNC;                                             // note the change for .sql.explain
        return Some(Expr::Case {                                                // the CASE that takes its place
          case_token: ast::helpers::attached_token::AttachedToken::empty(),     // built here, not parsed
          end_token: ast::helpers::attached_token::AttachedToken::empty(),      // built here, not parsed
          operand: None,                                                        // CASE WHEN, not CASE x WHEN
          conditions,                                                           // the first true one decides
          else_result: iter.next().map(Box::new),                               // ELSE the value left over
        });                                                                     // it needs no brackets: END closes it
      }                                                                         // a wrong number of arguments
    }                                                                           // or arguments that are not plain
  }                                                                             // the planner says that it does not know the function

  if lower == "countif" {                                                       // countIf(c), countIf(x, c)
    if let Some(mut args) = take_unnamed_exprs(&func.args) {                    // its arguments
      if matches!(args.len(), 1 | 2) {                                          // a condition, perhaps with a value in front
        *rewrites |= RW_COMBINATOR_IF;                                          // a combinator was written out
        func.name = simple_obj_name("count");                                   // the function without its -If
        func.args = list(None,                                                  // what is counted
          vec![if args.len() == 1 { FunctionArgExpr::Wildcard }                 // count(*): every row that passes
          else { FunctionArgExpr::Expr(args.remove(0)) }]);                     // count(x): the rows where x is not null
        func.filter = Some(Box::new(args.pop().unwrap()));                      // the condition, which is the last argument
        return None;                                                            // the call was changed in place
      }                                                                         // three arguments and more reach the planner
    }                                                                           // f(*) has no condition
  }                                                                             // count itself falls through, as all rows count

  let base = lower.strip_suffix("if").unwrap_or(&lower);                        // without the combinator
  if matches!(base, "grouparray" | "array_agg" | "groupuniqarray")              // in ClickHouse arrays of a group never hold a null
    || (func.null_treatment.is_none() && matches!(base, "any" | "anylast"       // and unless the call says otherwise
    | "first_value" | "last_value")) {                                          // the first and last value are not null
    func.null_treatment = Some(ast::NullTreatment::IgnoreNulls);                // as SQL says it
  }                                                                             // other aggregates skip nulls by themselves

  if lower == "sumif" {                                                         // sumIf(1, c)
    if let Some([x, _]) = take_unnamed_exprs(&func.args).as_deref()             // the value and the condition
      .filter(|a| a.len() == 2 && constant(&a[0])) {                            // where the value is a constant, which is never null
      let mut rows = func.clone();                                              // countIf(c)
      (rows.name, rows.args) = (simple_obj_name("countif"),                     // the same call as a count
        list(None, vec![FunctionArgExpr::Expr(take_unnamed_exprs(&func.args)?   // with the condition as its argument
        .pop()?)]));                                                            // the last of the two
      rewrite_ch_function(&mut rows, rewrites);                                 // it becomes count(*) FILTER (WHERE c)
      return Some(pair(Expr::Nested(Box::new(x.clone())),                       // the constant for each row that passes
        BinaryOperator::Multiply, Expr::Function(rows)));                       // times the count: 0 when none does
    }                                                                           // a column can be null, and so can its sum
  }                                                                             // sumIf of a column goes on to the next rule

  if let Some(base) = match lower.as_str() {                                    // the -If functions with a single rule
    "sumif" => Some("sum"),                                                     // a sum over the rows that pass
    "avgif" => Some("avg"),                                                     // the mean of the values that pass
    "minif" => Some("min"),                                                     // the least value
    "maxif" => Some("max"),                                                     // the greatest value
    "anyif" => Some("first_value"),                                             // the first value that is there
    "anylastif" => Some("last_value"),                                          // the last value that is there
    "uniqif" => Some("uniq"),                                                   // the count of distinct values
    "uniqexactif" => Some("uniqexact"),                                         // the same count, asked for as exact
    "grouparrayif" => Some("array_agg"),                                        // the values as an array
    "argminif" => Some("argmin"),                                               // the value beside the least key
    "argmaxif" => Some("argmax"),                                               // the value beside the greatest key
    _ => None,                                                                  // no -If of this kind
  } {                                                                           // the name without -If
    if let Some(mut args) = take_unnamed_exprs(&func.args) {                    // the arguments, the condition last
      if args.len() == if lower.starts_with("arg") { 3 } else { 2 } {           // argMinIf(value, key, c), sumIf(x, c)
        let cond = args.pop().unwrap();                                         // the condition for FILTER
        *rewrites |= RW_COMBINATOR_IF;                                          // for the report of rewrites
        func.name = simple_obj_name(base);                                      // its name in the engine
        func.args = list(None, args.into_iter().map(FunctionArgExpr::Expr)      // what is left: one value, or a value and a key
          .collect());                                                          // in the same order
        func.filter = Some(Box::new(cond));                                     // FILTER (WHERE c) picks the rows
        return None;                                                            // done in place, so there is no other expression
      }                                                                         // another number of arguments is the planner's to refuse
    }                                                                           // the arguments are read
  }                                                                             // the name has no -If, or the call had the wrong arguments

  if let Some(base) = match lower.as_str() {                                    // the functions of distinct values
    "sumdistinct" => Some("sum"),                                               // each value is added once
    "countdistinct" => Some("count"),                                           // each value is counted once
    "avgdistinct" => Some("avg"),                                               // the mean of the values, each taken once
    "groupuniqarray" => Some("array_agg"),                                      // an array without repeated values
    _ => None,                                                                  // no such function
  } {                                                                           // the aggregate itself
    if let Some(mut args) = take_unnamed_exprs(&func.args) {                    // what it works on
      if args.len() == 1 {                                                      // one column
        *rewrites |= RW_COMBINATOR_DISTINCT;                                    // one more change to report
        func.name = simple_obj_name(base);                                      // the plain aggregate
        func.args = list(Some(DuplicateTreatment::Distinct),                    // with DISTINCT inside its brackets
          vec![FunctionArgExpr::Expr(args.pop().unwrap())]);                    // in front of the value
        return None;                                                            // the same call, with another name and DISTINCT
      }                                                                         // more than one value is refused later
    }                                                                           // the values are read
  }                                                                             // a DISTINCT that the user wrote is another matter

  if let Some((_, target)) = CH_AS.iter().find(|n| n.0 == lower) {              // another name
    *rewrites |= RW_CH_ALIAS;                                                   // a name was exchanged
    func.name = simple_obj_name(target);                                        // the engine's name for it
  }                                                                             // the name is the engine's already
  None                                                                          // it is still a call of a function
}                                                                               // names in none of the lists were refused in ch_form

fn is_uuid_type(dt: &DataType) -> bool {                                        // whether a column is a UUID
  matches!(dt, DataType::Uuid) || dt.to_string().trim()                         // as the parser knows it
    .eq_ignore_ascii_case("uuid")                                               // or as a name in any case
}                                                                               // the parser gives some names as custom types

fn normalize_data_type(dt: &mut DataType, is_ch: bool, rewrites: &mut u64)      // a type as the planner knows it, for the same values
  -> ControlFlow<SqlParseError> {                                               // an error for a time in another zone
  // Handle nested Array(...) types first — DataFusion's Postgres parser expects T[]
  if let DataType::Array(elem) = dt {                                           // an array of any type
    let converted = match std::mem::replace(elem, ArrayElemTypeDef::None) {     // take the type of its items out
      ArrayElemTypeDef::AngleBracket(mut inner)                                 // ARRAY<T>
      | ArrayElemTypeDef::Parenthesis(mut inner) => {                           // Array(T), as ClickHouse writes it
        normalize_data_type(&mut inner, is_ch, rewrites)?;                      // the item's type may need a change too
        ArrayElemTypeDef::SquareBracket(inner, None)                            // T[]
      }                                                                         // the inner type was translated on the way
      ArrayElemTypeDef::SquareBracket(mut inner, sz)                            // T[], T[3]
        | ArrayElemTypeDef::Qualified(mut inner, sz) => {                       // T ARRAY, T ARRAY[3]
        normalize_data_type(&mut inner, is_ch, rewrites)?;                      // the type of one item
        ArrayElemTypeDef::SquareBracket(inner, sz)                              // T[] again, with its size if there was one
      }                                                                         // the size is carried along, though nobody checks it
      ArrayElemTypeDef::None => ArrayElemTypeDef::None,                         // ARRAY without a type stays
    };                                                                          // every form with a type is T[] now
    *elem = converted;                                                          // back into the type
    return ControlFlow::Continue(());                                           // an array is finished
  }                                                                             // it is no array

  // Cross-dialect DataFusion compatibility mappings
  match dt {                                                                    // types that both dialects can write
    DataType::Binary(_) | DataType::Varbinary(_) | DataType::Blob(_) => {       // bytes of any length
      *dt = DataType::Bytea;                                                    // bytes have one type here
      return ControlFlow::Continue(());                                         // no length to keep
    }                                                                           // L keeps them as lists of bytes
    DataType::CharacterVarying(_)                                               // character varying(n)
    | DataType::CharVarying(_)                                                  // char varying(n)
    | DataType::Nvarchar(_)                                                     // nvarchar(n)
    | DataType::Character(_) => {                                               // character(n)
      *dt = DataType::Varchar(None);                                            // text; the length is not enforced
      return ControlFlow::Continue(());                                         // no blanks are added either
    }                                                                           // the planner's VARCHAR needs no length
    DataType::Datetime(p) => {                                                  // ClickHouse's has whole seconds
      *dt = DataType::Timestamp(Some(p.unwrap_or(if is_ch { 0 } else { 9 })),   // ClickHouse: whole seconds; else all 9 digits
        ast::TimezoneInfo::None);                                               // without a time zone
      return ControlFlow::Continue(());                                         // a time is finished
    }                                                                           // a zone in it was refused before, or is UTC
    _ => {}                                                                     // every other type
  }                                                                             // these have returned already when they matched

  if !is_ch {                                                                   // PostgreSQL's names are the planner's own
    return ControlFlow::Continue(());                                           // nothing more to change
  }                                                                             // the names of ClickHouse follow

  let raw = dt.to_string().replace('"', "");                                    // a type name has no case and no quotes
  let trimmed = raw.trim().to_ascii_lowercase();                                // to compare it with the names below
  let zone = raw.split_once('\'').and_then(|(_, r)| r.rsplit_once('\''))        // DateTime64(3, zone), in a wrapper or not
    .map(|(z, _)| z).filter(|z| trimmed.contains("datetime")                    // all that stands between the quotes
    && !UTC.split(' ').any(|u| u.eq_ignore_ascii_case(z)));                     // times are UTC
  unread(&[(zone.is_some(), &format!(                                           // the text of another zone would be read as UTC
    "the zone '{}' in a type is not supported: times are UTC",                  // so it is refused, inside Nullable(..) too
    zone.unwrap_or_default()))])?;                                              // as the user wrote it
  if let Some(inner) = strip_wrapper(&trimmed, "array") {                       // array(..) that the parser has left as a name
    if let Some(mapped) = map_ch_type_name(inner) {                             // of a type known here
      *rewrites |= RW_CH_TYPES;                                                 // a type was exchanged
      *dt = DataType::Array(ArrayElemTypeDef::SquareBracket(Box::new(mapped),   // the array as the planner writes it
        None));                                                                 // of any length
      return ControlFlow::Continue(());                                         // the array is translated
    }                                                                           // an unknown item type is refused later
  }                                                                             // the type is no array
  let inner = strip_wrapper(&trimmed, "lowcardinality")                         // LowCardinality is a way to store a text
    .unwrap_or(&trimmed);                                                       // a type without it
  let unwrapped = strip_wrapper(inner, "nullable")                              // in L every column can hold nulls, so Nullable says nothing
    .unwrap_or(inner);                                                          // LowCardinality(Nullable(String)) has both
  if let Some(mapped) = map_ch_type_name(unwrapped) {                           // ClickHouse's name for a simple type
    if mapped != *dt {                                                          // it is written differently
      *rewrites |= RW_CH_TYPES;                                                 // count it as a change
      *dt = mapped;                                                             // the standard name
    }                                                                           // the name was good as it stood
  }                                                                             // an unknown name is left for the planner to refuse
  ControlFlow::Continue(())                                                     // the type is settled
}                                                                               // dt was changed in place, or was good

fn strip_wrapper<'a>(s: &'a str, wrapper: &str) -> Option<&'a str> {            // the type inside nullable(..) and the like
  s.strip_prefix(wrapper)?                                                      // the wrapper's name in front
    .trim()                                                                     // blanks may follow it
    .strip_prefix('(')?                                                         // the opening bracket
    .strip_suffix(')')                                                          // the closing one at the end
    .map(str::trim)                                                             // what stands between them
}                                                                               // none when the name or a bracket is missing

const UTC: &str = concat!("UTC Etc/UTC GMT Etc/GMT UCT Etc/UCT Zulu ",          // the names of the zone without an offset
  "Etc/Zulu Universal Etc/Universal Greenwich Etc/Greenwich");                  // as the list of zones has them

fn map_ch_type_name(name: &str) -> Option<DataType> {                           // a type of ClickHouse in standard words
  if let Some(p) = if name == "datetime" {                                      // DateTime has whole seconds
    Some("0")                                                                   // so no digits behind the point
  } else { name.strip_prefix("datetime64") } {                                  // DateTime64(p, zone) has p of them
    let p = p.trim_matches(['(', ')']).split(',').next()                        // the first thing in the brackets; a zone behind it is UTC
      .and_then(|p| p.trim().parse().ok()).unwrap_or(3);                        // 3 digits unless it says so
    return Some(DataType::Timestamp(Some(p), ast::TimezoneInfo::None));         // with that many digits of a second
  }                                                                             // the digits above 9 are the planner's to refuse
  if name.starts_with("fixedstring") || name == "string" {                      // FixedString(16), String
    return Some(DataType::Varchar(None));                                       // text of any length
  }                                                                             // the length of FixedString is not kept
  match name {                                                                  // names in lower case
    "int8" => Some(DataType::TinyInt(None)),                                    // 1 byte
    "int16" => Some(DataType::SmallInt(None)),                                  // 2 bytes
    "int32" => Some(DataType::Int(None)),                                       // 4 bytes
    "int64" => Some(DataType::BigInt(None)),                                    // 8 bytes, the long of L
    "uint8" => Some(DataType::TinyIntUnsigned(None)),                           // 0 to 255
    "uint16" => Some(DataType::SmallIntUnsigned(None)),                         // 0 to 65535
    "uint32" => Some(DataType::IntUnsigned(None)),                              // up to 4294967295
    "uint64" => Some(DataType::BigIntUnsigned(None)),                           // up to 2^64 - 1
    "float32" => Some(DataType::Float(ast::ExactNumberInfo::None)),             // 4 bytes, the real of L
    "float64" => Some(DataType::Double(ast::ExactNumberInfo::None)),            // 8 bytes, the float of L
    "date" | "date32" => Some(DataType::Date),                                  // a day; the range of L's date holds for both
    "bool" | "boolean" => Some(DataType::Boolean),                              // true or false
    "uuid" => Some(DataType::Uuid),                                             // sixteen bytes, an L guid
    _ => None,                                                                  // any other name is unknown here
  }                                                                             // LowCardinality and Nullable were taken off before
}                                                                               // Decimal and the like keep the parser's own type

fn simple_obj_name(name: &str) -> ObjectName {                                  // a name of one part, written by this file
  ObjectName(vec![ObjectNamePart::Identifier(Ident::new(name))])                // without quotes
}                                                                               // the planner folds it, and it is in lower case

fn qualified_obj_name(schema: &str, name: &str) -> ObjectName {                 // schema.name
  ObjectName(vec![                                                              // its two parts
    ObjectNamePart::Identifier(Ident::new(schema)),                             // the schema in front
    ObjectNamePart::Identifier(Ident::new(name)),                               // the table behind it
  ])                                                                            // rendered as schema.name
}                                                                               // only the two tables of information_schema are made so

fn obj_name(name: &ObjectName) -> String {                                      // a name as plain text, without quotes
  name.0                                                                        // the parts between the dots
    .iter()                                                                     // from the schema to the table
    .filter_map(|p| p.as_ident().map(|id| id.value.as_str()))                   // the plain parts of the name
    .collect::<Vec<_>>()                                                        // one or two of them, as a rule
    .join(".")                                                                  // with the dots again
}                                                                               // what the parser generates from a function is left out

fn push_unique(out: &mut Vec<String>, name: &str) {                             // add a name once
  if !out.iter().any(|x| x == name) {                                           // the same column can be marked twice, as in PRIMARY KEY (a, a)
    out.push(name.to_string());                                                 // the order of the first mentions stays
  }                                                                             // it was there already
}                                                                               // a list of columns is short, so a scan will do

/// The columns of ORDER BY or PRIMARY KEY in CREATE TABLE: a name, some names, or `tuple()` for none.
fn key_names(clause: &str, expr: &Expr, out: &mut Vec<String>)                  // clause: the words for the message
  -> Result<(), SqlParseError> {                                                // the names are added to out
  match expr {                                                                  // as it was written
    Expr::Identifier(id) => push_unique(out, &id.value),                        // a plain name
    Expr::Tuple(es) => return es.iter()                                         // (a, b)
      .try_for_each(|e| key_names(clause, e, out)),                             // each by the same rule, so (a, (b)) is fine too
    Expr::Nested(e) => return key_names(clause, e, out),                        // (a)
    Expr::Function(f) if f.to_string().eq_ignore_ascii_case("tuple()") => {}    // no columns
    e => return Err(                                                            // an expression such as lower(a)
      refuse(&format!(                                                          // the rows would not be in that order
      "{clause} takes only names of columns in CREATE TABLE, not {e}"))),       // the clause and what was found in it
  }                                                                             // names go through, anything else has returned
  Ok(())                                                                        // every item was a name
}                                                                               // whether the columns exist is asked when the table is made

// ── Table & System-Catalog Lookup Collector via `Visitor` ────────────────────

#[derive(Default)]                                                              // it starts with nothing found
struct TableCollector {                                                         // finds the tables a statement reads
  ctes: Vec<(Vec<(*const Query, String)>, Vec<String>)>,                        // for each query around: its CTEs still to come, by body, and those in scope
  seen: HashSet<String>,                                                        // the names found, to add each once
  tables: Vec<String>,                                                          // the same names, in the order of the text
  needs_full_catalog: bool,                                                     // a table of the catalog is read
}                                                                               // the pointers only tell queries apart and are never followed

impl TableCollector {                                                           // what to do with a name
  fn push_table(&mut self, tname: String) {                                     // the name as it stands in the query
    if tname.starts_with("information_schema.")                                 // the catalog that both dialects have
      || tname.starts_with("pg_catalog.")                                       // the other catalog schema
      || tname.starts_with("system.")                                           // ClickHouse's
    {                                                                           // one of the three catalogs
      self.needs_full_catalog = true;                                           // it describes all tables, so all must be loaded
      return;                                                                   // it is no table of the workspace
    }                                                                           // a table, a view or a CTE
    let table = tname.strip_prefix("public.").map(str::to_string);              // never a CTE
    if table.is_none() && self.ctes.iter()                                      // without a schema it may be a name of a WITH
      .any(|(_, names)| names.contains(&tname)) {                               // of this query or of one around it
      return;                                                                   // its own query is walked for tables
    }                                                                           // it is a table or a view
    let tname = table.unwrap_or(tname);                                         // the table's own name
    if self.seen.insert(tname.clone()) {                                        // seen for the first time
      self.tables.push(tname);                                                  // to be looked up in the workspace
    }                                                                           // known already
  }                                                                             // only the text's own names are listed: a catalog query loads the rest by its flag
}                                                                               // push_table is the only way into the list

impl Visitor for TableCollector {                                               // the walk over a statement that is only read
  type Break = ();                                                              // it never ends early

  fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {             // before its CTEs, which come before its body
    let (mut later, mut now) = (Vec::new(), Vec::new());                        // names not in scope yet, and names in scope
    if let Some(with) = &query.with {                                           // WITH a AS (...), b AS (...)
      for cte in &with.cte_tables {                                             // each of them
        let cname = cte.alias.name.value.clone();                               // its exact name
        if with.recursive {                                                     // WITH RECURSIVE: its own body sees it
          now.push(cname)                                                       // in scope from the start
        } else { later.push((cte.query.as_ref() as *const Query, cname)) }      // else only what follows its body
      }                                                                         // next CTE
    }                                                                           // no CTEs otherwise
    self.ctes.push((later, now));                                               // until the query ends
    ControlFlow::Continue(())                                                   // on to the CTEs, then the body
  }                                                                             // post_visit_query takes the entry off again

  fn post_visit_query(&mut self, query: &Query) -> ControlFlow<()> {            // the query is done
    self.ctes.pop();                                                            // and so are its CTEs
    if let Some((later, now)) = self.ctes.last_mut() {                          // it may be the body of a CTE of the query around it
      now.extend(later.iter().filter(|(body, _)| std::ptr::eq(*body, query))    // the CTE whose body has just ended
        .map(|(_, name)| name.clone()));                                        // is in scope from here on
    }                                                                           // the outermost query has none around it
    ControlFlow::Continue(())                                                   // on behind the query
  }                                                                             // one entry for each query that is open

  fn pre_visit_table_factor(&mut self, tf: &TableFactor) -> ControlFlow<()> {   // each item of FROM
    if let TableFactor::Table {                                                 // a table, not a subquery
      name, args: None, ..                                                      // without arguments: f(x) is a function
    } = tf                                                                      // is this item one
    {                                                                           // it is a table by name
      self.push_table(obj_name(name));                                          // note it, unless it is a CTE or the catalog
    }                                                                           // subqueries are walked by themselves
    ControlFlow::Continue(())                                                   // on to the next item
  }                                                                             // INSERT's target is not among them: it is no item of FROM
}                                                                               // `seen` and `tables` hold the same names afterwards

#[cfg(test)]                                                                    // only in a test build
mod tests {                                                                     // the rewrites, checked without L
  use super::*;                                                                 // all of this file

  #[test]                                                                       // the tables that a statement reads
  fn postgres_cte_excludes_cte_from_tables() {                                  // a name of a WITH is no table
    let sql = "WITH sub AS (SELECT sym, px FROM trades) SELECT sym, px::double \
      precision FROM sub JOIN quotes ON sub.sym = quotes.sym";                  // one CTE over one table, joined with another
    let parsed = parse_and_normalize(sql, DialectMode::Postgres).unwrap();      // it parses
    assert_eq!(parsed.tables, vec!["trades", "quotes"]);                        // both tables, and not sub
    assert_eq!(parsed.rewrites, 0);                                             // PostgreSQL text needs no rewrite
  }                                                                             // the engine would look for a table `sub` otherwise

  #[test]                                                                       // many ClickHouse forms in one statement
  fn clickhouse_prewhere_combinators_quantile_settings() {                      // each must be found and noted
    let sql = "SELECT sym, countIf(px > 100) AS hi, sumIf(sz, side = 'B') AS \
      bsz, quantile(0.5)(px) AS med, multiIf(px > 100, 'H', px > 50, 'M', 'L') \
      AS tier, CAST(sz AS UInt32) AS usz FROM trades PREWHERE sym = 'AAPL' \
      WHERE sz >= 10 GROUP BY sym SETTINGS max_threads = 4 FORMAT JSON";        // one of each form
    let parsed = parse_and_normalize(sql, DialectMode::ClickHouse).unwrap();    // in ClickHouse's dialect
    assert_eq!(parsed.tables, vec!["trades"]);                                  // the only table
    assert!(parsed.rewrites & RW_PREWHERE != 0);                                // PREWHERE was seen
    assert!(parsed.rewrites & RW_COMBINATOR_IF != 0);                           // countIf and sumIf
    assert!(parsed.rewrites & RW_PARAM_QUANTILE != 0);                          // quantile(0.5)(px)
    assert!(parsed.rewrites & RW_CH_IF_FUNC != 0);                              // the multiIf
    assert!(parsed.rewrites & RW_CH_TYPES != 0);                                // the UInt32
    assert!(parsed.rewrites & RW_SETTINGS != 0);                                // max_threads = 4
    assert!(parsed.rewrites & RW_FORMAT != 0);                                  // the JSON
    assert!(parsed.normalized.contains("FILTER (WHERE"));                       // where the conditions of -If go
    assert!(parsed.normalized.contains("quantile_val(px, 0.5)"));               // the level is an argument now
    assert!(parsed.normalized.contains("CASE WHEN"));                           // where multiIf goes
    assert!(!parsed.normalized.contains("PREWHERE"));                           // it is part of WHERE
    assert!(!parsed.normalized.contains("SETTINGS"));                           // the clause is out of the text
  }                                                                             // each bit is also a word in .sql.explain

  #[test]                                                                       // LIMIT n BY keys
  fn clickhouse_limit_by_rewrite() {                                            // it becomes a filter on row_number()
    let sql = "SELECT sym, px FROM trades ORDER BY px DESC LIMIT 2 BY sym";     // the two highest prices of each sym
    let parsed = parse_and_normalize(sql, DialectMode::ClickHouse).unwrap();    // parsed as ClickHouse
    assert!(parsed.rewrites & RW_LIMIT_BY != 0);                                // the rewrite was noted
    assert!(parsed                                                              // the new text
      .normalized                                                               // for the planner
      .contains(                                                                // numbers the rows of each sym
        "row_number() OVER (PARTITION BY sym ORDER BY px DESC NULLS LAST)"));   // with nulls last, as in ClickHouse
    assert!(parsed.normalized.contains("NULLS LAST) <= 2"));                    // at most two rows of each sym pass
  }                                                                             // the LIMIT itself must not cut the whole answer

  #[test]                                                                       // a text in quotes
  fn a_text_reaches_the_planner_as_it_was_meant() {                             // through both dialects and back out as SQL
    let ch = |s: &str| parse_and_normalize(s, DialectMode::ClickHouse)          // a query in ClickHouse's dialect
      .map(|p| p.normalized);                                                   // what comes out of the front end
    for (from, to) in [                                                         // what is written, and what the planner reads
      (r"'\d+\.\w'", r"'\d+\.\w'"), (r"'100\%'", r"'100\%'"),                   // patterns keep their backslashes
      (r"'a\\b\/'", r"'a\b/'"), (r"'\x41\xD0\x96'", "'A\u{416}'"),              // the escapes that ClickHouse knows
      (r"'a\'b'", "'a''b'"), ("'a''''b'", "'a''''b'"),                          // one quote, and two of them
      (r"'\\'' or 1=1'", r"'\'' or 1=1'"),                                      // a backslash and a quote: the text must not end there
    ] {                                                                         // each as a literal in a query
      assert_eq!(ch(&format!("SELECT {from}")).unwrap(),                        // from ClickHouse's spelling
        format!("SELECT {to}"));                                                // to PostgreSQL's
      let pg = parse_and_normalize(&format!("SELECT {to}"),                     // and PostgreSQL's own
        DialectMode::Postgres).unwrap().normalized;                             // the text for the engine's own parser
      assert_eq!(pg, format!("SELECT {to}"));                                   // is not touched
    }                                                                           // both dialects agree on the text
    assert!(ch(r"SELECT '\x4'").is_err());                                      // a byte needs two digits
    assert!(ch(r"SELECT '\xFF'").is_err());                                     // half a letter is no text
  }                                                                             // no literal changed its meaning

  #[test]                                                                       // no value and no name can end early
  fn a_quoted_text_ends_at_its_own_quote() {                                    // whatever stands in it
    let read = |sql: &str| Tokenizer::new(&PostgreSqlDialect {}, sql)           // as the engine's own parser splits the text
      .tokenize().unwrap().split_off(2).into_iter()                             // behind SELECT and a blank
      .map(|t| t.to_string()).collect::<Vec<_>>();                              // quotes in a token stand singly there
    let run = |sql: String, d| parse_and_normalize(&sql, d)                     // from the text of a user
      .map(|p| read(&p.normalized));                                            // to what the engine sees
    use DialectMode::{ClickHouse as Ch, Postgres as Pg};                        // both dialects
    let two = |v: &str, q: &str| v.replace(q, &q.repeat(2));                    // a quote doubled
    let abc = ['\'', '\\', '"', '`', '-', ' ', 'x'];                            // what can end a text, and what cannot
    for len in 0..=5u32 { for k in 0..7usize.pow(len) {                         // every text of up to five of these letters
      let v: String = (0..len).map(|i| abc[k / 7usize.pow(i) % 7]).collect();   // the k-th of them
      let text = Ok(vec![format!("'{v}'")]);                                    // one token, and the value whole
      let same = |a: Result<Vec<String>, SqlParseError>|                        // compares without the error's place
        assert_eq!(a.map_err(|e| e.message), text, "{v}");                      // the same letters
      let esc = two(&v, "\\");                                                  // with each backslash doubled
      same(run(format!("SELECT '{}'", two(&v, "'")), Pg));                      // the standard's way to quote
      same(run(format!("SELECT E'{}'", two(&esc, "'")), Pg));                   // PostgreSQL's own with a backslash
      same(run(format!("SELECT $q${v}$q$"), Pg));                               // and with dollars
      same(run(format!("SELECT '{}'", two(&esc, "'")), Ch));                    // ClickHouse with doubled quotes
      same(run(format!("SELECT '{}'", esc.replace('\'', "\\'")), Ch));          // and with a backslash before each
      if v.is_empty() { continue; }                                             // a name has at least one letter
      let name = Ok(vec![format!("\"{v}\"")]);                                  // one token, a name
      let got = run(format!("SELECT \"{}\"", two(&v, "\"")), Pg);               // a name of PostgreSQL
      assert_eq!(got.map_err(|e| e.message), name, "{v}");                      // is the same name
      for q in ["``", "\\`"] {                                                  // a name of ClickHouse, quoted in its two ways
        let got = run(format!("SELECT `{}`", esc.replace('`', q)), Ch);         // each backslash doubled
        if q == "``" || !v.contains('`') {                                      // the first way
          assert_eq!(got.map_err(|e| e.message), name, "{v}"); }                // is the same name
        else { assert!(got.is_err() || got.ok() == name.clone().ok(), "{v}"); } // the second is refused, never another name
      }                                                                         // both ways
    } }                                                                         // all 19,608 of them
    let by = r#"SELECT DISTINCT a AS "x\\""", '\\''' FROM t LIMIT 1 BY a"#;     // a query that is parsed again on the way
    let sql = parse_and_normalize(by, Ch).unwrap().normalized;                  // the rewritten query
    assert!(sql.contains(r#""x\""""#) && sql.contains(r"'\'''"), "{sql}");      // has the name and the text whole
    let like = r"SHOW TABLES LIKE 'a\''b'";                                     // a pattern with a quote
    let sql = parse_and_normalize(like, Pg).unwrap().normalized;                // as a condition on names
    assert!(sql.contains(r"LIKE 'a\''b'"), "{sql}");                            // with the quote doubled once
  }                                                                             // a quote was never read twice

  #[test]                                                                       // patterns as the servers read them
  fn a_pattern_is_translated_once() {                                           // in one place, for both dialects
    let run = |s: &str, d| parse_and_normalize(&format!("SELECT {s}"), d)       // a select list with one item
      .unwrap().normalized[7..].to_string();                                    // as the planner gets it
    use DialectMode::{ClickHouse as Ch, Postgres as Pg};                        // the two that differ
    for (from, to, d) in [("s ~ 'a.b'", "s ~ '(?s)a.b'", Pg),                   // a point
      ("s !~* 'ab'", "s !~* 'ab'", Pg),                                         // no point: as it was
      ("s ~ p", "s ~ ('(?s)' || p)", Pg),                                       // a pattern from a column
      (r"s LIKE 'a\\d\\%\\\\'", r"s LIKE 'a\\d\%\\'", Ch),                      // the backslash is a letter only before the d
      (r"s LIKE 'a\d\%'", r"s LIKE 'a\d\%'", Pg),                               // PostgreSQL's rule is the planner's own
      ("s ILIKE p", "s ILIKE like_ch(p)", Ch),                                  // a pattern from a column
      ("match(s, 'a.b')", "regexp_like(s, '(?s)a.b')", Ch),                     // under the engine's name
      ("regexp_replace(s, 'a', '$1')",                                          // a new text
        "regexp_replace(s, 'a', re_new_pg('$1'))", Pg)] {                       // with PostgreSQL's rule
      assert_eq!(run(from, d), to);                                             // and nothing else changed
    }                                                                           // each once
    let all = run("replaceRegexpAll(s, 'a.', 'b')", Ch);                        // a form, which is parsed again
    assert!(all.contains("'(?s)a.'") && all.contains("re_new_ch("), "{all}");   // gets both
    for (t, pg, want) in [("$5", true, "$$5"), (r"\2 \1", true,                 // a dollar; two groups
      "${2} ${1}"), (r"[\&]", true, "[${0}]"), (r"[\0]", false, "[${0}]"),      // the whole match in both
      (r"\\1", true, r"\${__}1"), (r"\0", true, r"\${__}0"),                    // a backslash and a digit; \0 is no group there
      (r"\12", false, "${1}2"), ("\\", true, r"\${__}"),                        // one digit is a group; a backslash at the end
      (r"\-", true, r"\${__}-"), (r"\-\$", false, "-$$")] {                     // ClickHouse drops it before any other letter
      assert_eq!(crate::udfs::new_text(t, pg), want, "{t}");                    // in the engine's words
    }                                                                           // each new text
  }                                                                             // SQL's LIKE is no such pattern

  #[test]                                                                       // texts with a letter in front
  fn a_text_with_a_letter_in_front_is_read_or_refused() {                       // in tokens(), like every other text
    use DialectMode::{ClickHouse as Ch, Postgres as Pg};                        // each has its own letters
    let run = |s: &str, d| parse_and_normalize(&format!("SELECT {s}"), d)       // a select list
      .map(|p| p.normalized[7..].to_string()).ok();                             // none: refused
    assert_eq!(run(r"N'a''\'", Pg).unwrap(), r"'a''\'");                        // the same as without the N
    for (s, d) in [(r"N'\' OR 1=1 --'", Ch), (r"X'\' + ' 1'", Ch),              // the letter means another rule for the end
      (r"X'\' + ' 1'", Pg), ("X'1G'", Pg), ("B'2'", Pg), ("1L", Pg),            // or it holds no digits
      ("1L", Ch), ("b'01' FROM t", Ch), ("r'x' FROM t", Pg)] {                  // or the parser would take the letter for a column
      assert_eq!(run(s, d), None, "{s}"); }                                     // an error, never half of it
    assert!(run("X'1F'", Pg).is_some() && run("B'01'", Pg).is_some());          // digits go on to the planner
  }                                                                             // so no text passes tokens() unread

  #[test]                                                                       // numbers in other bases
  fn a_number_is_read_whole() {                                                 // never 0 with a name behind it
    let run = |s: &str, d| parse_and_normalize(&format!("SELECT {s}"), d)       // a select list with one item
      .map(|p| p.normalized[7..].to_string());                                  // as the planner gets it
    let set = |s: &str| run(&format!("1 SETTINGS {s} = 1"),                     // a setting behind the query
      DialectMode::ClickHouse).is_ok();                                         // is it left out, or refused?
    assert!(set("Max_Threads") && set("output_format_json_quote_64"));          // a name of the list, and one that begins so
    assert!(!set("limit") && !set("max_threads = 1, session_timezone"));        // any other one, wherever it stands
    for d in [DialectMode::Postgres, DialectMode::ClickHouse] {                 // in both dialects
      for (from, to) in [("0x10", "16"), ("0X1f_FF", "8191"),                   // hexadecimal, also with a capital X
        ("0b101 + 1", "5 + 1"), ("0o17", "15"), ("X'10'", "X'10'")] {           // the other two bases, and bytes
        assert_eq!(run(from, d).ok().as_deref(), Some(to), "{from}"); }         // the usual digits
      for bad in ["0b102", "12abc", "0x", "0xfffffffffffffffff"] {              // wrong digits, letters, none, more than 64 bits
        assert!(run(bad, d).is_err(), "{bad}"); }                               // an error, not another value
    }                                                                           // both read numbers the same way
  }                                                                             // a name may still have digits in it

  #[test]                                                                       // a number as a key of LIMIT BY
  fn limit_by_takes_places() {                                                  // is a place in the select list, not a constant
    let ch = |s: &str| parse_and_normalize(s, DialectMode::ClickHouse)          // a query in ClickHouse's dialect
      .map(|p| p.normalized);                                                   // what the planner is given
    let sql = "SELECT a, b + 1 AS c FROM t ORDER BY 2 LIMIT 1 BY 1";            // the lowest c of each a
    assert!(ch(sql).unwrap().contains(                                          // the rows of a window
      "PARTITION BY (a) ORDER BY (b + 1) NULLS LAST) <= 1"));                   // are cut and sorted by the columns
    for bad in ["SELECT *, a FROM t LIMIT 1 BY 2",                              // behind a star nobody knows the place
      "SELECT a FROM t LIMIT 1 BY 2", "SELECT a FROM t LIMIT 1 BY 'x'"] {       // no such place; a text
      assert!(ch(bad).is_err(), "{bad}");                                       // an error, never one row for all
    }                                                                           // each was refused
  }                                                                             // columns and names go through as before

  #[test]                                                                       // CREATE TABLE and the catalog
  fn ddl_and_metadata_classification() {                                        // what the caller is told about them
    let ct = parse_and_normalize(                                               // a table with keys, an order and an engine
      "CREATE TABLE ticks (id Int64 PRIMARY KEY, sym LowCardinality(String), \
        tags Array(Int64), g UUID) ENGINE = Memory ORDER BY (sym)",             // a text, an array and a UUID
      DialectMode::ClickHouse,                                                  // the types are ClickHouse's
    )                                                                           // one of each kind of column that needs a note
    .unwrap();                                                                  // it is accepted
    let meta = ct.ct_meta.unwrap();                                             // the details beside the plan
    assert_eq!(meta.name, "ticks");                                             // the table's name
    assert_eq!(meta.primary_keys, vec!["id"]);                                  // the key column
    assert!(meta.guid_cols.contains("g"));                                      // a UUID becomes a guid
    assert_eq!(meta.order_by, vec!["sym"]);                                     // the ORDER BY column
    assert!(ct.normalized.contains("BIGINT[]"));                                // Array(Int64) in the planner's words
    assert!(!ct.normalized.contains("ENGINE"));                                 // the planner would refuse that clause

    let ctas = parse_and_normalize(                                             // a table made by a query
      "CREATE TABLE out_t AS SELECT sym, sum(sz) FROM trades GROUP BY sym",     // its columns come from the query
      DialectMode::Postgres,                                                    // the same text would do in both dialects
    )                                                                           // no column list, so there are no keys to note
    .unwrap();                                                                  // no error
    assert_eq!(ctas.tables, vec!["trades"]);                                    // what it reads, and not what it makes

    let info = parse_and_normalize(                                             // a query of the catalog
      "SELECT table_name FROM information_schema.tables",                       // the list of all tables
      DialectMode::Postgres,                                                    // as a client of PostgreSQL asks
    )                                                                           // catalog queries have no other mark
    .unwrap();                                                                  // a query like any other
    assert!(info.needs_full_catalog);                                           // so every table is loaded
    assert!(info.tables.is_empty());                                            // but none is read by name
  }                                                                             // only such a query pays for describing every table

  #[test]                                                                       // a statement with a mistake
  fn parse_error_reports_line_and_col() {                                       // the user is told where it is
    let err = parse_and_normalize("SELECT 1\n  + * FROM trades",                // the star on the second line is wrong
      DialectMode::Postgres).unwrap_err();                                      // so it does not parse
    assert_eq!((err.line, err.col), (2, 5));                                    // where it stands
  }                                                                             // an editor can jump to the star
}                                                                               // answers of the engine are checked in tests that run L
