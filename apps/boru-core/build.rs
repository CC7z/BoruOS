fn main() {
    println!("cargo:rerun-if-changed=c/boru_core_ffi.c");
    println!("cargo:rerun-if-changed=c/boru_core_ffi.h");

    cc::Build::new()
        .file("c/boru_core_ffi.c")
        .include("c")
        .std("c11")
        .warnings(true)
        .extra_warnings(true)
        .compile("boru_core_ffi");

    println!("cargo:rustc-link-lib=dl");
}
