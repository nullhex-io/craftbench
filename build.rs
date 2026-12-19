//! Embeds assets/icon.ico (tools/make_icon.py renders it from assets/logo/mark.svg) as the Windows exe icon. When
//! cross-compiling, winresource runs x86_64-w64-mingw32-windres.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon.to_str().expect("utf-8 path"));
        res.compile().expect("embed the Windows icon (needs windres)");
    }
}
