use std::{env, path::PathBuf};                                                  // read link options and native paths
fn main() {                                                                     // configure the optional shared provider
  println!("cargo:rerun-if-changed=build.rs");                                  // rerun when link policy changes
  if env::var_os("CARGO_FEATURE_LINK").is_none() { return; }                    // consumers can supply their own symbols
  println!("cargo:rerun-if-env-changed=L_PROVIDER");                            // relink on provider changes
  let provider = match env::var("L_PROVIDER").as_deref() {                      // select the shared object by name
    Ok("embedl") => "embedl",                                                   // request the embedded engine
    Ok("l") | Err(env::VarError::NotPresent) => "l",                            // default to the IPC library
    _ => panic!("L_PROVIDER must be l or embedl"),                              // refuse other names and invalid text
  };                                                                            // the name goes into the link line below as it is
  println!("cargo:rerun-if-env-changed=L_LIB_DIR");                             // track library relocation
  let beside = || {                                                             // the SDK archive and an installed L
    let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);               // hold the crate
    Some(here.join("../lib")).filter(|d| d.is_dir())                            // next to its libraries
  };                                                                            // a checkout has no such folder
  let named = env::var_os("L_LIB_DIR").map(PathBuf::from);                      // keep the native spelling
  if let Some(dir) = named.or_else(beside) {                                    // an explicit directory goes first
    for end in ["so", "dylib"] {                                                // Linux and macOS
      let lib = dir.join(format!("lib{provider}.{end}"));                       // the one library that is linked
      if lib.exists() { println!("cargo:rerun-if-changed={}", lib.display()) }  // link again when a newer one has replaced it
    }                                                                           // a name that isn't there would make Cargo build the crate every time
    println!("cargo:rustc-link-search=native={}", dir.display());               // find the provider at link time
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", dir.display());              // and at run time, for this crate's own tests and examples
  }                                                                             // otherwise use the linker search path
  println!("cargo:rustc-link-lib=dylib={provider}");                            // link the selected library dynamically
}                                                                               // the crate has no C code to compile
