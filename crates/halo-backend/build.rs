//! Compile in Halo's Last.fm app credentials from `lastfm.keys` at the
//! workspace root (gitignored — the key and secret must never be committed):
//!
//! ```text
//! HALO_LASTFM_API_KEY=your_key
//! HALO_LASTFM_API_SECRET=your_secret
//! ```
//!
//! Environment variables of the same names win over the file (CI uses repo
//! secrets). Without either, Halo builds fine with Last.fm switched off.

use std::path::PathBuf;

const KEYS: [&str; 2] = ["HALO_LASTFM_API_KEY", "HALO_LASTFM_API_SECRET"];

fn main() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lastfm.keys");
    // Cargo treats a missing rerun-if-changed path as always changed, which
    // would rebuild halo-backend on every build without the file (CI,
    // contributors). So watch it only when it exists; after creating it the
    // first time, `touch crates/halo-backend/build.rs` (HAZARDS).
    if file.exists() {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    println!("cargo:rerun-if-changed=build.rs");
    for k in KEYS {
        println!("cargo:rerun-if-env-changed={k}");
    }

    let text = std::fs::read_to_string(&file).unwrap_or_default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if KEYS.contains(&k) && !v.is_empty() && std::env::var(k).is_err() {
            println!("cargo:rustc-env={k}={v}");
        }
    }
}
