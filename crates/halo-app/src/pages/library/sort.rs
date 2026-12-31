//! Sorting the library: the rules are in `halo_backend::library_sort`.

pub use halo_backend::library_sort::*;

/// Save one tab's sort (off the UI thread).
pub fn save(backend: &halo_backend::Backend, tab: LibraryTab, s: Sort) -> iced::Task<crate::app::Message> {
    crate::app::fire(backend, move |b| halo_backend::library_sort::save(tab, s, &b))
}
