//! Gives the Windows program its SketchEvacuation icon (Explorer, taskbar, shortcuts).
fn main() {
    println!("cargo:rerun-if-changed=../../assets/sketchevacuation.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/sketchevacuation.ico");
        res.set("ProductName", "SketchEvacuation");
        res.set("FileDescription", "SketchEvacuation");
        res.set("CompanyName", "AES (Artificial Engineering Solution)");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Windows icon not embedded: {e}");
        }
    }
}
