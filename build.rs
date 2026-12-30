fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/kivo.ico");
        res.set("ProductName", "KIVO");
        res.set(
            "FileDescription",
            "KIVO — Lightweight Read-Only Disk Space Analyzer",
        );
        res.set("CompanyName", "ch1ku-dev");
        res.set("LegalCopyright", "Copyright (c) 2026 ch1ku-dev");
        res.set("OriginalFilename", "kivo.exe");
        res.set("InternalName", "kivo");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Failed to embed Windows resources: {err}");
        }
    }
    println!("cargo:rerun-if-changed=assets/kivo.ico");
}
