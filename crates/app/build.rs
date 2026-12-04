//! On Windows, puts the icon, the version information and an application
//! manifest into hutaca.exe.
//!
//! Antivirus heuristics score an executable lower when it says who made it
//! and what it is: full version information (company, copyright, original
//! file name) and a manifest that asks for no elevation (`asInvoker`).

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icon.ico");
    println!("cargo:rerun-if-changed=../../packaging/windows/hutaca.exe.manifest");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/icon.ico");
        res.set_manifest(include_str!("../../packaging/windows/hutaca.exe.manifest"));
        // FileVersion and ProductVersion come from Cargo.toml.
        res.set("ProductName", "Hutaca IDE");
        res.set("FileDescription", "Hutaca IDE");
        res.set("CompanyName", "Hutaca");
        res.set("LegalCopyright", "Copyright (c) 2026 Hutaca. MIT License.");
        res.set("OriginalFilename", "hutaca.exe");
        res.set("InternalName", "hutaca");
        res.set("Comments", "https://github.com/thanghuy/hutaca.ide.code");
        res.compile().expect("Windows resources");
    }
}
