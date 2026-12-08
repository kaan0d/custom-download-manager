// The exe's version info: code signing requires the product name and version on every signed
// program (docs/CODE-SIGNING.md). winresource takes the version from Cargo.toml.
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "Custom Download Manager")
            .set("FileDescription", "Custom Download Manager browser host")
            .set("CompanyName", "Kaan Dinç")
            .set(
                "LegalCopyright",
                "Copyright (C) 2026 Ahmed Nefzaoui; modifications (C) 2026 Kaan Dinç. GPL-3.0-or-later.",
            );
        if let Err(e) = res.compile() {
            println!("cargo:warning=version info not embedded: {e}");
        }
    }
}
