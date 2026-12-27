#[path = "tools/ui-bundle/mod.rs"]
mod bundle;

use std::{env, path::PathBuf};

fn main() {
    assert_eq!(
        env::var("TARGET").unwrap(),
        "x86_64-pc-windows-msvc",
        "CodexUsage requires Windows x64 with MSVC"
    );
    for path in [
        "ui",
        "shell-windows",
        "third_party/webview2",
        "tools/ui-bundle",
        "build.rs",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    bundle::build(&out);
    let sdk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("third_party/webview2");
    cc::Build::new()
        .cpp(true)
        .file("shell-windows/shell.cpp")
        .include(&sdk)
        .flag("/std:c++17")
        .flag("/EHsc")
        .flag("/utf-8")
        .flag("/W4")
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .static_crt(true)
        .compile("cu_shell");
    println!("cargo:rustc-link-search=native={}", sdk.display());
    println!("cargo:rustc-link-lib=static=WebView2LoaderStatic");
    for lib in [
        "user32", "gdi32", "ole32", "oleaut32", "shell32", "advapi32", "shlwapi", "oleacc",
        "version", "uuid",
    ] {
        println!("cargo:rustc-link-lib={lib}");
    }
    winres::WindowsResource::new()
        .set("ProductName", "CodexUsage")
        .set("OriginalFilename", "CodexUsage.exe")
        .set_icon(out.join("app.ico").to_str().unwrap())
        .set_manifest_file("shell-windows/app.manifest")
        .compile()
        .expect("Windows SDK rc.exe");
}
