// Puts the icon into xtemir.exe (Explorer, taskbar, shortcuts, tray).
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=XTEMIR_NO_RC");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var_os("XTEMIR_NO_RC").is_none()
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "xTemir");
        res.set(
            "FileDescription",
            "xTemir - terminal and sessions in one place",
        );
        if let Err(e) = res.compile() {
            println!("cargo:warning=the icon could not be embedded: {e}");
        }
    }
}
