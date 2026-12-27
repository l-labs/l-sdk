//! ffi — what every plugin has (fdi/shared/ffi.rs), and the clock units that
//! only Parquet needs: its TIME is in milliseconds, L's minute and second not.
#[path = "../../shared/ffi.rs"]                                                 // shared by the plugins that come with L
mod shared;                                                                     // columns, names and lanes
pub use shared::*;                                                              // the modules here see one ffi
pub const MILLIS_PER_DAY: i32 = 86_400_000;                                     // exclusive upper bound for clock values
pub fn clock_unit_millis(ty: i16) -> i32 {                                      // select the clock scale
  match ty {                                                                    // dispatch on column type
    KU => 60_000,                                                               // KU counts minutes
    KV => 1_000,                                                                // KV counts seconds
    _ => unreachable!("unsupported clock unit"),                                // the caller asks for these two only
  }                                                                             // L's time is in milliseconds already and needs no scale
}                                                                               // the same factor serves the reader and the writer
pub fn clock_from_millis(value: i32, scale: i32) -> Option<i32> {               // restore the L clock unit
  ((0..MILLIS_PER_DAY).contains(&value) && value % scale == 0).then(|| value    // accept only exact units within one day
    / scale)                                                                    // Parquet has nothing coarser than ms
}                                                                               // None: the file's time is finer than L's type can hold
