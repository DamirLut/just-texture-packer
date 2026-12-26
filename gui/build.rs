//! Tells what is missing before the linker does: the Raven library comes from
//! `scripts/fetch-raven.sh`, not from a crate.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    check_raven();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_clang_runtime();
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // The prebuilt Raven downloads over WinHTTP, reads the registry of the
        // installed WebView2 and talks COM.
        for lib in ["winhttp", "advapi32", "oleaut32", "uuid"] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}

fn check_raven() {
    let lib_dir = std::env::var("RAVEN_LIB_DIR").unwrap_or_default();
    let lib = ["libraven.a", "raven.lib"]
        .map(|name| Path::new(&lib_dir).join(name))
        .into_iter()
        .find(|path| path.is_file());
    if lib.is_none() {
        panic!(
            "Raven library not found in \"{lib_dir}\".\n\
             Run scripts/fetch-raven.sh, or set RAVEN_LIB_DIR to the lib folder of a Raven build."
        );
    }
}

/// Raven's Cocoa code calls `__isPlatformVersionAtLeast`, which lives in clang's runtime:
/// a C build links it by itself, rustc has to be told.
fn link_clang_runtime() {
    let resource = std::process::Command::new("clang")
        .arg("-print-resource-dir")
        .output()
        .expect("clang is required to link the GUI on macOS");
    let resource = String::from_utf8(resource.stdout).expect("clang output is UTF-8");
    let resource = resource.trim();
    assert!(
        !resource.is_empty(),
        "clang -print-resource-dir printed nothing"
    );
    println!("cargo:rustc-link-search=native={resource}/lib/darwin");
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
