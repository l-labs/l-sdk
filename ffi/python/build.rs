use std::{env, path::PathBuf};                                                  // read Cargo settings as native paths
fn main() {                                                                     // configure the extension link
  pyo3_build_config::add_extension_module_link_args();                          // use the target Python loader conventions
  println!("cargo:rerun-if-env-changed=L_PROVIDER");                            // relink on provider changes
  // No default: the provider is the library the wheel loads (l or embedl).
  let (provider, kind) = match env::var("L_PROVIDER").as_deref() {              // require an explicit provider for the wheel
    Ok("l") => ("l", "client"),                                                 // IPC only
    Ok("embedl") => ("embedl", "embed"),                                        // enable in process evaluation
    _ => panic!("set L_PROVIDER to l (client) or embedl (embed)"),              // refuse an ambiguous wheel
  };                                                                            // the wheel's name, l-native or l-client, must match this choice
  println!("cargo:rustc-env=L_PROVIDER_KIND={kind}");                           // record the provider kind in the module
  println!("cargo:rerun-if-env-changed=L_LIB_DIR");                             // track library relocation
  let target = env::var("CARGO_CFG_TARGET_OS").expect("missing target OS");     // target OS can differ from the build host
  let suffix = match target.as_str() {                                          // choose the shared library suffix
    "macos" => "dylib",                                                         // Darwin library
    "linux" => "so",                                                            // ELF shared object
    _ => panic!("the L native Python SDK supports macOS and Linux"),            // reject unsupported loaders
  };                                                                            // Windows has no L
  let dir = PathBuf::from(                                                      // resolve the provider directory
    env::var_os("L_LIB_DIR").expect("set L_LIB_DIR to the L library path"),);   // require a native path from the caller
  let dir = dir.canonicalize().expect("L_LIB_DIR is not accessible");           // fail early on inaccessible libraries
  let lib = dir.join(format!("lib{provider}.{suffix}"));                        // look for the exact provider filename
  assert!(lib.is_file(), "L shared provider missing at {}", lib.display());     // do not fall back to another installed SDK
  println!("cargo:rerun-if-changed={}", lib.display());                         // relink if the provider changes
  println!("cargo:rustc-link-search=native={}", dir.display());                 // look here for native dependencies
  println!("cargo:rustc-link-lib=dylib={provider}");                            // retain the shared dependency
  let origin = if target == "macos" { "@loader_path" } else { "$ORIGIN" };      // anchor lookup at the extension at load time
  println!("cargo:rustc-link-arg=-Wl,-rpath,{origin}");                         // find a provider packaged beside the extension
}                                                                               // l/__init__.py preloads the library if it lies elsewhere
