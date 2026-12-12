fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    // Debug shader translation can exceed Windows' 1 MiB default main stack.
    // Reserve address space for 16 MiB; pages are committed only as used.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "TrackPad CAD")
            .set(
                "FileDescription",
                "TrackPad CAD — native Onshape navigation",
            )
            .compile()
            .expect("compile Windows icon resource");
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo::rustc-link-arg-bin=trackpad-cad=/STACK:16777216");
        } else {
            println!("cargo::rustc-link-arg-bin=trackpad-cad=-Wl,--stack,16777216");
        }
    }
}
