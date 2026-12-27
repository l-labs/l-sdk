// build.rs — leave the L host symbols unresolved at link time.
// The library never links against L: it is dlopen'd INTO the L binary via
// `2:`, so the SDK symbols stay unresolved until dyld/ld.so binds them
// against the already-loaded host process.  macOS ld64 rejects undefined
// symbols in a dylib by default, hence -undefined dynamic_lookup; ELF
// (Linux) shared objects allow undefined symbols with no flag at all.
fn main() {                                                                     // cargo runs this before it links the plugin
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {           // the target's system, not the builder's
    println!("cargo:rustc-cdylib-link-arg=-Wl,-undefined,dynamic_lookup");      // let dyld find L symbols in the host
  }                                                                             // on other systems the linker needs no option
}                                                                               // no file is watched: any change runs it again
