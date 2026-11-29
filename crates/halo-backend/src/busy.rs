//! "Halo is writing to the library": library scans and tag-editor saves /
//! undos hold a [`Guard`]; background jobs that also touch music files (the
//! cover optimiser) wait while any is held.

use std::sync::atomic::{AtomicUsize, Ordering};

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Marks the library busy until dropped.
pub struct Guard;

impl Guard {
    pub fn new() -> Self {
        ACTIVE.fetch_add(1, Ordering::SeqCst);
        Guard
    }
}

impl Default for Guard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn is_busy() -> bool {
    ACTIVE.load(Ordering::SeqCst) > 0
}
