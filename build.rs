use std::path::Path;

fn main() {
    // The resource compiler for this comes with Windows.
    if cfg!(windows) && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/app/goats.ico");
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/app/goats.ico");
        resource.compile().expect("the icon of the program");
    }

    let cubiomes = Path::new("submodules/cubiomes");
    if !cubiomes.join("finders.c").exists() {
        panic!("submodules/cubiomes is missing; run: git submodule update --init");
    }
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=submodules/cubiomes");

    let mut build = cc::Build::new();
    build.opt_level(3).flag_if_supported("-fwrapv").warnings(false);
    // The Microsoft compiler only accepts _Static_assert in C11 mode.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build.flag("/std:c11");
    }
    for name in [
        "biomenoise",
        "biomes",
        "finders",
        "generator",
        "layers",
        "noise",
        "quadbase",
        "util",
    ] {
        build.file(cubiomes.join(format!("{name}.c")));
    }
    build.file("native/shim.c");

    if std::env::var_os("CARGO_FEATURE_C_ORACLE").is_some() {
        for dir in ["filters", "logic", "util"] {
            println!("cargo:rerun-if-changed={dir}");
        }
        for entry in std::fs::read_dir("filters").unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "c") {
                build.file(path);
            }
        }
        build
            .file("logic/logic.c")
            .file("util/filter.c")
            .file("util/mathutils.c")
            .file("native/oracle.c");
    }
    build.compile("goats_native");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        println!("cargo:rustc-link-lib=m");
    }
}
