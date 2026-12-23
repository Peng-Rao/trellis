//! Embeds the app icon and version info in the Windows executable.

#![forbid(unsafe_code)]

fn main() {
    println!("cargo::rerun-if-changed=../assets/windows/trellis.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/windows/trellis.ico")
            .set("ProductName", "Trellis")
            .set("FileDescription", "Trellis reference manager");
        res.compile().expect("embed the Windows icon");
    }
}
