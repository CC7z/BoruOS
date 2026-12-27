fn main() {
    cc::Build::new()
        .file("c/v4l2_cam.c")
        .include("c")
        .flag("-std=c11")
        .flag("-Wall")
        .flag("-Wextra")
        .define("_GNU_SOURCE", None)
        .compile("boru_desktop_v4l2");

    println!("cargo:rerun-if-changed=c/v4l2_cam.c");
    println!("cargo:rerun-if-changed=c/v4l2_cam.h");
}
