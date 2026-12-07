fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!("cargo:rustc-link-search=native={}/lib", manifest_dir);
        println!("cargo:rustc-link-lib=static=WebView2LoaderStatic");
        println!("cargo:rustc-link-lib=advapi32");
        println!("cargo:rustc-link-lib=shell32");
        println!("cargo:rustc-link-lib=user32");
        println!("cargo:rustc-link-lib=ole32");
        println!("cargo:rustc-link-lib=powrprof");
        println!("cargo:rustc-link-lib=version");
        println!("cargo:rustc-link-lib=winhttp");

        if std::path::Path::new("../assets/icon.ico").exists() {
            let pkg_ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "2.0.0".into());
            let file_ver = format!("{}.0", pkg_ver);
            let mut res = winresource::WindowsResource::new();
            res.set_icon("../assets/icon.ico");
            res.set("ProductName", "OneGlass");
            res.set("FileDescription", "OneGlass LAN Extended Display & Remote Control");
            res.set("CompanyName", "OneGlass");
            res.set("FileVersion", &file_ver);
            res.set("ProductVersion", &file_ver);
            if let Err(err) = res.compile() {
                println!("cargo:warning=Optional icon resource skipped: {}", err);
            }
        }
    }
}
