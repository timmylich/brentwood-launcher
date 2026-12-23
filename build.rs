use std::{env, path::PathBuf, process::Command};
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=launcher.rc");
    println!("cargo:rerun-if-changed=assets/sfrp.ico");
    let obj = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("launcher.o");
    let local = "work/llvm-mingw-20261202-ucrt-x86_64/bin/windres.exe";
    let tool = if std::path::Path::new(local).exists() {
        local
    } else {
        "windres"
    };
    assert!(Command::new(tool)
        .args(["-i", "launcher.rc", "-O", "coff", "-o"])
        .arg(&obj)
        .status()
        .expect("Install MinGW windres")
        .success());
    println!("cargo:rustc-link-arg={}", obj.display());
}
