//! On Windows, puts the icon and version information into hutaca.exe.

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/icon.ico");
        res.set("ProductName", "Hutaca IDE");
        res.set("FileDescription", "Hutaca IDE");
        res.compile().expect("Windows resources");
    }
}
