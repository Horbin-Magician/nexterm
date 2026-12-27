fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../packaging/Nexterm.ico");
        winresource::WindowsResource::new()
            .set_icon("../../packaging/Nexterm.ico")
            .set("ProductName", "Nexterm")
            .set("FileDescription", "Nexterm")
            .set("OriginalFilename", "nexterm.exe")
            .set(
                "LegalCopyright",
                "Copyright (c) 2026 Horbin and Nexterm contributors",
            )
            .compile()
            .expect("failed to compile Windows application resources");
    }
}
