//! Android: link the C++ runtime that oboe (cpal's audio output, in C++) needs
//! into the library, and fail the build, not the start on the phone, when a
//! symbol is still missing.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        for arg in ["-lc++_static", "-lc++abi", "-Wl,--no-undefined"] {
            println!("cargo:rustc-cdylib-link-arg={arg}");
        }
    }
}
