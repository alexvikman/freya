//! Freya's server: the library, its pictures, and the scans that keep them in line with the
//! music's folders, for clients to show and play.

pub mod accounts;
mod answers;
pub mod autostart;
pub mod backup;
pub mod discovery;
mod folder_watch;
mod folders;
#[cfg(test)]
mod hostile;
pub use freya_http as http;
mod lastfm;
mod log_lines;
#[cfg(any(target_os = "macos", windows))]
pub mod menu;
mod pages;
mod playlists;
mod radio;
pub mod scans;
mod scrobbler;
mod serve;
mod service;
pub mod settings;
pub mod smaller;
mod stations;
#[cfg(windows)]
pub mod stop;
pub mod tls;
pub mod transfer;
pub mod updates;

pub use lastfm::lastfm;
pub use log_lines::FILTER as LOG_FILTER;
pub use log_lines::entry as log_entry;
pub use serve::{Served, Updating, admit, found, handler};
pub use service::{LocalLibrary, Service, ServiceConfig};

pub use freya_protocol::LOCAL_ADDRESS;
