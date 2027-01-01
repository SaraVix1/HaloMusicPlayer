//! Halo backend: library database, scanner, audio engine, playback queue,
//! playlists, EQ, lyrics, Last.fm and OS integrations — everything except the
//! UI. The UI crate (`halo-app`) owns a [`Backend`] and calls the command
//! functions in [`commands`] directly; background threads report back through
//! [`BackendEvent`]s.

pub mod audio;
pub mod backend;
pub mod busy;
pub mod commands;
pub mod db;
pub mod folder_tree;
pub mod library_sort;
pub mod looks;
pub mod mem;
pub mod open_files;
pub mod phone;
pub mod platform;
pub mod profile;
pub mod scanner;
pub mod smart_rules;
pub mod watcher;

pub use backend::{AppPaths, Backend, BackendEvent, APP_IDENTIFIER};

/// The desktop app's name wherever it stands as a name (window, tray, media
/// controls, Start menu); inside sentences it is just "Halo". The same as
/// `productName` in halo-app's Cargo.toml and `Name` in the .desktop files.
/// The command stays `halo`.
pub const APP_NAME: &str = "Halo Music Player";
