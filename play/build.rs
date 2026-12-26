fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_manifest_file("res/app.manifest").set_icon("res/app.ico").set("ProductName", "Smooth Play").set("FileDescription", "Smooth Play");
    if let Err(e) = r.compile() {
        println!("cargo:warning=sem recursos: {e}");
    }
}
