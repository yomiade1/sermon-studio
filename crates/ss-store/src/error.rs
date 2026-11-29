//! Store errors. Messages are written for volunteers and leave out paths;
//! the path, where there is one, is a field for logs that opt in.

use std::path::PathBuf;

/// Anything that can go wrong opening, writing or importing a library.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// `user_version` is above [`crate::SCHEMA_VERSION`].
    #[error(
        "This library was made by a newer version of Sermon Studio (library version {found}). Update Sermon Studio to open it. The library has not been changed."
    )]
    NewerSchema { found: i64 },
    /// A 1.1.1 library was opened as a store.
    #[error(
        "This is a Sermon Studio 1.1.1 library. Import it instead: the import makes a copy and leaves this file as it is."
    )]
    LegacyLibrary,
    /// A 1.1.1 library newer than version 2.
    #[error(
        "This old library was made by a newer version of Sermon Studio 1 (library version {found}), so it cannot be imported. Nothing was changed."
    )]
    NewerLegacySchema { found: i64 },
    /// The file is SQLite but not a library this app knows.
    #[error("This file is not a Sermon Studio library. It has not been changed.")]
    UnknownDatabase,
    /// Our own older schema with no migration step (cannot happen for
    /// released versions; kept so a missing step fails loudly).
    #[error(
        "This library is version {found}, and this version of Sermon Studio cannot update it. A backup was kept."
    )]
    NoMigration { found: i64 },
    /// SQLite reported an error.
    #[error("The library could not be read or saved ({0}).")]
    Sqlite(#[from] rusqlite::Error),
    /// A file could not be read or written.
    #[error("A file could not be read or written ({source}).")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// Stored JSON could not be read.
    #[error(transparent)]
    Json(#[from] ss_core::json::JsonError),
    /// A row or change names something that is not in the library.
    #[error("That {what} is not in the library.")]
    NotFound { what: &'static str },
    /// A change was refused before it reached the database.
    #[error("{0}")]
    Refused(String),
    /// The pipeline would have replaced text a person edited. Nothing was
    /// changed.
    #[error(
        "This sermon has text you edited, so Sermon Studio kept it and did not write new text over it."
    )]
    EditedText,
    /// The writer thread has stopped, so nothing more can be saved.
    #[error(
        "Saving has stopped. Close Sermon Studio and open it again; your last changes are kept."
    )]
    WriterStopped,
    /// A file changed while it was being read for its checksum.
    #[error("A file changed while it was being checked. Try again when it has finished copying.")]
    FileChanged { path: PathBuf },
}

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// A result with [`StoreError`].
pub type Result<T, E = StoreError> = std::result::Result<T, E>;
