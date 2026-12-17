mod migration;
mod store;

pub use migration::{MigrationResult, Snapshot, backup, dry_run, migrate, restore, verify_backup};
pub use store::{Memory, MemoryStore, Reminder, format_wib_datetime, parse_wib_datetime};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Database(rusqlite::Error),
    Invalid(&'static str),
    Conflict,
}

impl std::fmt::Display for Error {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(output, "Penyimpanan SQLite gagal ({:?}).", error.kind()),
            Self::Database(rusqlite::Error::SqliteFailure(error, _)) => {
                write!(output, "SQLite gagal (kode {}).", error.extended_code)
            }
            Self::Database(_) => output.write_str("Operasi SQLite gagal."),
            Self::Invalid(message) => output.write_str(message),
            Self::Conflict => {
                output.write_str("Tujuan sudah ada dan tidak cocok dengan impor ini.")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}
