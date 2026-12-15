fn main() {
    println!("cargo:rerun-if-changed=assets/octerm.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/octerm.ico");
        res.set("ProductName", "Octerm");
        res.set("FileDescription", "Octerm SSH client");
        res.set("CompanyName", "mastomii");
        res.set("LegalCopyright", "Copyright (c) 2026 mastomii. MIT License.");
        res.set("OriginalFilename", "octerm.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=could not embed the icon: {}", e);
        }
    }
}
