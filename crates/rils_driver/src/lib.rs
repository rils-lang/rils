//! Backend-independent project discovery, source loading, and analysis preparation.

mod error;
mod incremental;
mod loading;
mod mod_tree;
mod sources;

pub use error::DriverError;
pub use incremental::{SyncReport, sync_file_modules};
pub use loading::{discover_entry_project, load_file_modules};
pub use sources::ProjectSources;
