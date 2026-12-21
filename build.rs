use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/resources.rc");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let res_path = out_dir.join("resources.res");

    let status = Command::new("rc.exe")
        .args([
            "/nologo",
            "/fo",
            res_path.to_str().expect("valid UTF-8 path"),
            "assets/resources.rc",
        ])
        .status()
        .expect("Failed to run rc.exe");

    assert!(status.success(), "rc.exe failed to compile assets/resources.rc");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
