//! Puts the icon, the version and the manifest in the program, with the resource compiler of LLVM-MinGW.
use std::{env, process::Command};

fn main() {
    println!("cargo::rerun-if-changed=assets");
    let out = format!("{}/app.o", env::var("OUT_DIR").unwrap());
    // The version Windows shows is the one in Cargo.toml.
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = format!("VER_NUM={},0", version.split('-').next().unwrap().replace('.', ","));
    let text = format!("VER_STR=\\\"{version}\\\"");
    let windres = format!("{}-w64-mingw32-windres", env::var("CARGO_CFG_TARGET_ARCH").unwrap());
    let done = Command::new(windres).args(["-c", "65001", "-I", "assets", "-D", &numbers, "-D", &text, "assets/app.rc", "-O", "coff", "-o", &out]).status();
    assert!(done.is_ok_and(|s| s.success()), "windres failed: run `. ./env.sh` first (see README)");
    println!("cargo::rustc-link-arg={out}");
}
