fn main() {
    // Setting up the listening modes runs this program with administrator rights. Then it must not load a DLL that
    // someone put next to it, only the ones from System32.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    println!("cargo:rerun-if-changed=Assets/PodPeek.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    winresource::WindowsResource::new()
        .set_icon("Assets/PodPeek.ico")
        .set_manifest_file("app.manifest")
        .set("ProductName", "PodPeek")
        .set("FileDescription", "PodPeek")
        .set("LegalCopyright", "Copyright (c) 2026 thanhbc")
        .compile()
        .expect("could not compile the Windows resources (is the Windows SDK installed?)");
}
