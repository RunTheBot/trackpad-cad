// Inventor's registry-free activation reads a side-by-side manifest embedded as resource 2.
fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=trackpad_cad_inventor.manifest");
        let mut resource = winresource::WindowsResource::new();
        resource.append_rc_content("2 24 \"trackpad_cad_inventor.manifest\"");
        resource.compile().expect("embed the COM manifest");
    }
}
