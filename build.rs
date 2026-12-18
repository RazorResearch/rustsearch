//! Embeds the app icon and version information in the Windows executable, so that Explorer,
//! the taskbar and the installer's shortcuts show the rustsearch icon.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("FileDescription", "rustsearch");
        resource.set("ProductName", "rustsearch");
        resource
            .compile()
            .expect("could not embed the Windows icon (is the Windows SDK installed?)");
    }
}
