fn main() {
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "suba");
        res.set("FileDescription", "suba - local-first feed reader");
        res.set("CompanyName", "juncaifeng");
        res.set("LegalCopyright", "MIT");
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        // Missing rc.exe should not fail a release: ship without the icon instead.
        if let Err(err) = res.compile() {
            println!("cargo:warning=windows resources skipped: {err}");
        }
    }
}
