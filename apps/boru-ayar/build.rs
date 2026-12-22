fn main() {
    let pulse = pkg_config::Config::new()
        .probe("libpulse")
        .expect("libpulse pkg-config kütüphanesi bulunamadı (libpulse-dev / libpulse gerekli)");

    let mut build = cc::Build::new();
    build
        .file("c/hw_bridge.c")
        .flag("-std=c11")
        .flag("-Wall")
        .flag("-Wextra")
        .define("_GNU_SOURCE", None);

    for inc in &pulse.include_paths {
        build.include(inc);
    }

    build.compile("boru_ayar_hw_bridge");
    println!("cargo:rustc-link-lib=m");
    println!("cargo:rerun-if-changed=c/hw_bridge.c");
    println!("cargo:rerun-if-changed=c/hw_bridge.h");
}
