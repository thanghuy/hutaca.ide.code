//! On Windows, puts the icon, the version information and an application
//! manifest into hutaca.exe.
//!
//! Antivirus heuristics score an executable lower when it says who made it
//! and what it is: full version information (company, copyright, original
//! file name) and a manifest that asks for no elevation (`asInvoker`).

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icon.ico");
    println!("cargo:rerun-if-changed=../../packaging/windows/hutaca.exe.manifest");
    // `cfg(windows)` here would be the build machine; the exe's target is in the environment.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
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
    match res.compile() {
        Ok(()) => {}
        // A release is built on Windows: there, an exe without its resources must not ship.
        Err(e) if cfg!(windows) => panic!("Windows resources: {e}"),
        // Cross-compiling without a resource compiler (windres, llvm-rc): build, but say so.
        Err(e) => println!("cargo:warning=hutaca.exe built without icon, version info and manifest: {e}"),
    }
}
