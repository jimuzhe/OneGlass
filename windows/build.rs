fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" && std::path::Path::new("../assets/icon.ico").exists() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/icon.ico");
        res.set("ProductName", "OneGlass");
        res.set("FileDescription", "OneGlass LAN Extended Display & Remote Control");
        res.set("CompanyName", "OneGlass");
        res.set("FileVersion", "2.0.0.0");
        res.set("ProductVersion", "2.0.0.0");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Optional icon resource skipped: {}", err);
        }
    }
}
