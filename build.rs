use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo supplies CARGO_MANIFEST_DIR"),
    );
    let mut include = vec![manifest.join("core"), manifest.join("ml")];
    if let Some(extra) = std::env::var_os("DEP_PLANTBENCH_INCLUDE") {
        include.push(PathBuf::from(extra));
    }

    let mut core = cc::Build::new();
    core.file("core/stepdrift_core.c")
        .warnings(true)
        .extra_warnings(true)
        .flag_if_supported("-std=c99");
    for dir in &include {
        core.include(dir);
    }
    core.compile("stepdrift_core");

    let mut ml = cc::Build::new();
    ml.cpp(true)
        .file("ml/stepdrift_ml.cpp")
        .warnings(true)
        .extra_warnings(true)
        .std("c++17");
    for dir in &include {
        ml.include(dir);
    }
    ml.compile("stepdrift_ml");

    println!("cargo:rerun-if-changed=core/stepdrift_core.c");
    println!("cargo:rerun-if-changed=core/stepdrift_core.h");
    println!("cargo:rerun-if-changed=ml/stepdrift_ml.cpp");
    println!("cargo:rerun-if-changed=ml/stepdrift_ml.h");
}
