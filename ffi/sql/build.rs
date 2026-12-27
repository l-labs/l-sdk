// build.rs — compile hidden USDT probe unit and leave L SDK symbols
// unresolved until L binds them via `2:`.
use std::env;                                                                   // the settings that cargo and the caller pass
use std::path::PathBuf;                                                         // where the results of the build go
use std::process::Command;                                                      // starts the C compiler and the archiver

fn main() {                                                                     // cargo runs this before it compiles the plugin
  println!("cargo:rerun-if-changed=c/probes.c");                                // build the probes again when their source changes
  println!("cargo:rerun-if-changed=c/probes.h");                                // or the header that defines a probe
  println!("cargo:rerun-if-changed=exports.lin");                               // or the list of names that Linux exports
  for name in ["CC", "CFLAGS", "AR", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"] {   // or a setting that is read below
    println!("cargo:rerun-if-env-changed={name}");                              // another compiler builds them again
  }                                                                             // any other variable leaves the built probes as they are

  let out_dir =                                                                 // cargo's folder for generated files
    PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));                       // cargo always sets it
  let cc = env::var("CC")                                                       // the C compiler that the caller chose
    .unwrap_or_else(|_| "clang".to_string());                                   // clang if none is named
  let ver = Command::new(&cc).arg("--version").output();                        // ask it who it is
  assert!(ver.is_ok_and(|v|                                                     // no such program, or another compiler
    String::from_utf8_lossy(&v.stdout).contains("clang")),                      // Apple's and the distributions' name it too
    "The SQL plugin needs clang. Install clang, or set CC to one.");            // what to do about it
  let obj = out_dir.join("probes.o");                                           // the compiled probes
  let lib = out_dir.join("liblsql_probes.a");                                   // the archive that the linker takes them from

  let mut cmd = Command::new(&cc);                                              // the command line, built up below
  cmd.args(["-O3", "-fPIC", "-std=c99",                                         // optimized, and loadable at any address
    "-Wall", "-Wextra", "-Werror", "-c"]);                                      // a warning stops the build; -c: compile, do not link
  if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {                // the system the plugin is for, not the one that builds
    if let Ok(sdk) = env::var("SDKROOT") {                                      // the macOS SDK, if one is chosen
      if !sdk.is_empty() {                                                      // set but empty means no choice
        cmd.args(["-isysroot", &sdk]);                                          // headers come from that SDK
      }                                                                         // otherwise the compiler finds its own SDK
    }                                                                           // not set at all: the same
    if let Ok(min_ver) = env::var("MACOSX_DEPLOYMENT_TARGET") {                 // the oldest macOS that must load the plugin
      if !min_ver.is_empty() {                                                  // an empty one is ignored too
        cmd.arg(format!("-mmacosx-version-min={min_ver}"));                     // the C part must not ask for a newer one
      }                                                                         // otherwise the compiler's default holds
    }                                                                           // a newer minimum than the machine's own is the caller's affair
  } else if let Ok(cflags) = env::var("CFLAGS") {                               // other systems: the caller's own compiler options
    for flag in cflags.split_whitespace() {                                     // split at blanks; quotes have no meaning here
      cmd.arg(flag);                                                            // after ours, so the caller's option wins
    }                                                                           // CFLAGS never reach this branch on macOS
  }                                                                             // the source and the output come last, in every case
  cmd.arg("c/probes.c").arg("-o").arg(&obj);                                    // from the source to the object file

  let status = cmd.status()                                                     // compile, and wait for it
    .expect("spawn C compiler for probes.c");                                   // there is no such compiler
  assert!(status.success(), "C compiler failed on c/probes.c");                 // its messages are in cargo's output

  let ar = env::var("AR")                                                       // the archiver that the caller chose
    .unwrap_or_else(|_| "ar".to_string());                                      // the system's if none is named
  let status = Command::new(&ar)                                                // a static library is an archive of objects
    .arg("crs")                                                                 // create it, replace old members, write an index
    .arg(&lib)                                                                  // the archive
    .arg(&obj)                                                                  // its only member
    .status()                                                                   // run it to the end
    .expect("spawn ar for liblsql_probes.a");                                   // there is no such archiver
  assert!(status.success(), "ar failed on liblsql_probes.a");                   // no plugin without its probes

  println!("cargo:rustc-link-search=native={}", out_dir.display());             // where the linker looks for the archive
  println!("cargo:rustc-link-lib=static=lsql_probes");                          // the probes become part of the plugin

  let manifest_dir = PathBuf::from(                                             // the folder of Cargo.toml
    env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));               // set by cargo as well
  if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {                // the macOS linker refuses unknown names by default
    println!("cargo:rustc-cdylib-link-arg=\
      -Wl,-undefined,dynamic_lookup");                                          // L's functions are found when L loads the plugin
  } else if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {         // the Linux linker leaves them open without being told
    let exp = manifest_dir.join("exports.lin");                                 // the entry points that L calls
    println!(                                                                   // every other name stays private to the plugin
      "cargo:rustc-cdylib-link-arg=-Wl,--version-script={}",                    // the linker reads the list from a file
      exp.display()                                                             // its full path
    );                                                                          // only there: the macOS linker takes no such script
    println!("cargo:rustc-link-lib=dylib=m");                                   // first, so cbrt is the system's: compiler_builtins' fma holds FMA4 code
  }                                                                             // another system gets neither option
}                                                                               // cargo now compiles the Rust part and links both
