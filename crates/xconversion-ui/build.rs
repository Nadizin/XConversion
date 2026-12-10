fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/assets/xconversion.ico");
        res.set("ProductName", "XConversion");
        res.set("FileDescription", "XConversion — Conversor Universal");
        res.set("OriginalFilename", "xconversion.exe");
        res.set("LegalCopyright", "MIT License");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Nao foi possivel embutir icone Windows: {e}");
        }
    }
}
