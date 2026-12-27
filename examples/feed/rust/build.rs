fn main() {                                                                     // runs before the program is compiled
    println!("cargo:rerun-if-env-changed=L_LIB_DIR");                           // link again for another folder
    if let Ok(dir) = std::env::var("L_LIB_DIR") {                               // the folder that holds libl
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{dir}");                 // the program finds it there when it starts
    }                                                                           // without it libl must be where the system looks
}                                                                               // the crate l-native names the library itself
