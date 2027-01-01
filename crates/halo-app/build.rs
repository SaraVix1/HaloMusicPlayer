//! Embeds the app icon and name into the Windows executable (taskbar,
//! Explorer, Task Manager, "Open with").

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/icon.ico");
        // Otherwise both are the package's name, "halo". Keep in sync with
        // halo_backend::APP_NAME (not a build dependency).
        res.set("FileDescription", "Halo Music Player");
        res.set("ProductName", "Halo Music Player");
        if let Err(e) = res.compile() {
            println!("cargo:warning=failed to embed icon: {e}");
        }
    }
}
