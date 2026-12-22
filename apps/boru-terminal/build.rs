fn main() {
    let vte = pkg_config::Config::new()
        .probe("vte-2.91-gtk4")
        .expect("vte-2.91-gtk4 pkg-config kütüphanesi bulunamadı (libvte-2.91-gtk4-dev / vte4 gerekli)");

    let mut build = cc::Build::new();
    build
        .file("c/vte_bridge.c")
        .flag("-std=c11")
        .flag("-Wall")
        .flag("-Wextra");

    for inc in &vte.include_paths {
        build.include(inc);
    }

    build.compile("boru_vte_bridge");
    println!("cargo:rerun-if-changed=c/vte_bridge.c");
}
