//! Compile in build-time values from `build.env` at the workspace root
//! (gitignored — never commit it):
//!
//! ```text
//! HALO_LASTFM_API_KEY=your_key
//! HALO_LASTFM_API_SECRET=your_secret
//! HALO_LYRICS_CONTACT=project-alias@example.com
//! ```
//!
//! `HALO_LYRICS_CONTACT` is the contact address lrc.red asks for in the
//! User-Agent (`commands/lyrics.rs`). The old name `lastfm.keys` is still
//! read, for builds set up before the rename.
//!
//! Environment variables of the same names win over the files (CI uses repo
//! secrets), and `build.env` wins over `lastfm.keys`. Without them, Halo
//! builds fine with Last.fm and lrc.red switched off.

use std::path::PathBuf;

const KEYS: [&str; 3] = ["HALO_LASTFM_API_KEY", "HALO_LASTFM_API_SECRET", "HALO_LYRICS_CONTACT"];

/// Read in this order; the first file that sets a key wins.
const FILES: [&str; 2] = ["build.env", "lastfm.keys"];

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    println!("cargo:rerun-if-changed=build.rs");
    for k in KEYS {
        println!("cargo:rerun-if-env-changed={k}");
    }

    let mut set: Vec<&str> = Vec::new();
    for name in FILES {
        let file = root.join(name);
        // Cargo treats a missing rerun-if-changed path as always changed, which
        // would rebuild halo-backend on every build without the file (CI,
        // contributors). So watch it only when it exists; after creating it the
        // first time, `touch crates/halo-backend/build.rs` (HAZARDS).
        if file.exists() {
            println!("cargo:rerun-if-changed={}", file.display());
        }
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            if let Some(key) = KEYS.iter().find(|x| **x == k) {
                if !v.is_empty() && !set.contains(key) && std::env::var(k).is_err() {
                    println!("cargo:rustc-env={k}={v}");
                    set.push(key);
                }
            }
        }
    }
}
