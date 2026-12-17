use std::{
    fs::{self, File},
    path::Path,
};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::store::{APP_ID, BACKUP_ID, SCHEMA, SCHEMA_VERSION, check_identity};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub memories: u64,
    pub reminders: u64,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationResult {
    Imported(Snapshot),
    AlreadyApplied(Snapshot),
}

pub fn dry_run(source: &Path) -> Result<Snapshot, Error> {
    let source = Source::open(source)?;
    scan(&source.connection, source.has_provenance, None)
}

/// Verify a FAIRY backup without restoring or modifying it.
pub fn verify_backup(path: &Path) -> Result<Snapshot, Error> {
    let source = Source::open(path)?;
    check_identity(&source.connection, BACKUP_ID)?;
    let check: String = source
        .connection
        .pragma_query_value(None, "quick_check", |row| row.get(0))?;
    if check != "ok" {
        return Err(Error::Invalid("Pemeriksaan integritas backup gagal."));
    }
    scan(&source.connection, source.has_provenance, None)
}

/// Save a consistent, data-only snapshot of memories and reminders.
pub fn backup(source: &Path, destination: &Path) -> Result<Snapshot, Error> {
    let source = Source::open(source)?;
    publish(&source, destination, BACKUP_ID, false)
}

/// Import the stable legacy database or its allowlisted backup into a new Rust database.
pub fn migrate(source: &Path, destination: &Path) -> Result<MigrationResult, Error> {
    let source = Source::open(source)?;
    migrate_from(&source, destination)
}

pub fn restore(backup_path: &Path, destination: &Path) -> Result<MigrationResult, Error> {
    let source = Source::open(backup_path)?;
    check_identity(&source.connection, BACKUP_ID)?;
    migrate_from(&source, destination)
}

fn migrate_from(source: &Source, destination: &Path) -> Result<MigrationResult, Error> {
    if destination.exists() {
        let incoming = scan(&source.connection, source.has_provenance, None)?;
        let existing = Connection::open_with_flags(destination, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        check_identity(&existing, APP_ID).map_err(|_| Error::Conflict)?;
        let present = existing
            .query_row(
                "SELECT 1 FROM migration_journal WHERE source_digest=?1",
                [&incoming.fingerprint],
                |_| Ok(()),
            )
            .optional()?;
        return if present.is_some() {
            Ok(MigrationResult::AlreadyApplied(incoming))
        } else {
            Err(Error::Conflict)
        };
    }
    publish(source, destination, APP_ID, true).map(MigrationResult::Imported)
}

struct Source {
    connection: Connection,
    has_provenance: bool,
    _guard: File,
}

impl Source {
    fn open(path: &Path) -> Result<Self, Error> {
        let path = std::path::absolute(path)?;
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Hold the original read-only and deny writers/deletes throughout the snapshot.
            options.share_mode(1);
        }
        let guard = options.open(&path)?;
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut sidecar = path.as_os_str().to_os_string();
            sidecar.push(suffix);
            if Path::new(&sidecar).try_exists()? {
                return Err(Error::Invalid(
                    "Database sumber memiliki journal aktif. Tutup penulis SQLite terlebih dahulu.",
                ));
            }
        }

        let mut uri = url::Url::from_file_path(path)
            .map_err(|_| Error::Invalid("Lokasi database sumber tidak valid."))?;
        uri.query_pairs_mut().append_pair("mode", "ro");
        // Windows sharing rules guarantee a stable file. Other hosts still use a read transaction.
        if cfg!(windows) {
            uri.query_pairs_mut().append_pair("immutable", "1");
        }
        let connection = Connection::open_with_flags(
            uri.as_str(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?;
        connection.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;")?;
        let id: i64 = connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let has_provenance = match (id, version) {
            (0, 0) => false,
            (APP_ID | BACKUP_ID, SCHEMA_VERSION) => true,
            _ => return Err(Error::Invalid("Versi skema sumber tidak didukung.")),
        };
        Ok(Self {
            connection,
            has_provenance,
            _guard: guard,
        })
    }
}

fn publish(
    source: &Source,
    destination: &Path,
    app_id: i64,
    journal: bool,
) -> Result<Snapshot, Error> {
    if destination.try_exists()? {
        return Err(Error::Conflict);
    }
    let destination = std::path::absolute(destination)?;
    let parent = destination
        .parent()
        .ok_or(Error::Invalid("Lokasi tujuan tidak valid."))?;
    fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".fairy-sqlite-")
        .suffix(".tmp")
        .tempfile_in(parent)?;
    let mut target = Connection::open_with_flags(stage.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    target.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")?;
    let transaction = target.transaction()?;
    transaction.execute_batch(SCHEMA)?;
    transaction.pragma_update(None, "application_id", app_id)?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    let before = scan(
        &source.connection,
        source.has_provenance,
        Some(&transaction),
    )?;
    if scan(&transaction, true, None)? != before {
        return Err(Error::Invalid(
            "Verifikasi hitungan atau fingerprint gagal.",
        ));
    }
    if journal {
        transaction.execute(
            "INSERT INTO migration_journal(source_digest) VALUES (?1)",
            [&before.fingerprint],
        )?;
    }
    transaction.execute(
        "INSERT INTO memory_search(memory_search, rank) VALUES ('integrity-check', 1)",
        [],
    )?;
    transaction.commit()?;
    let check: String = target.pragma_query_value(None, "quick_check", |row| row.get(0))?;
    if check != "ok" {
        return Err(Error::Invalid("Verifikasi integritas SQLite gagal."));
    }
    target.close().map_err(|(_, error)| error)?;
    stage.as_file().sync_all()?;
    stage.persist_noclobber(&destination).map_err(|error| {
        if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::Conflict
        } else {
            Error::Io(error.error)
        }
    })?;
    Ok(before)
}

fn table_exists(db: &Connection, table: &str) -> Result<bool, Error> {
    let entry = db
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE name=?1 AND type='table'",
            [table],
            |_| Ok(()),
        )
        .optional()?;
    Ok(entry.is_some())
}

fn field(digest: &mut Sha256, value: &str) {
    digest.update((value.len() as u64).to_le_bytes());
    digest.update(value.as_bytes());
}

fn scan(
    db: &Connection,
    with_provenance: bool,
    target: Option<&Connection>,
) -> Result<Snapshot, Error> {
    if !table_exists(db, "memories")? {
        return Err(Error::Invalid("Tabel memories tidak ditemukan."));
    }
    let mut hash = Sha256::new();
    hash.update(b"fairy-memory-migration-v1\0");
    let mut memories = 0;
    let mut highest_id = 0;
    let memory_sql = if with_provenance {
        "SELECT id, content, created_at, updated_at, source, consent FROM memories ORDER BY id"
    } else {
        "SELECT id, content, created_at, updated_at, 'legacy', NULL FROM memories ORDER BY id"
    };
    let mut read = db.prepare(memory_sql)?;
    let mut rows = read.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let content: String = row.get(1)?;
        let created: String = row.get(2)?;
        let updated: String = row.get(3)?;
        let origin: String = row.get(4)?;
        let consent: Option<i64> = row.get(5)?;
        if !matches!(consent, None | Some(0) | Some(1)) {
            return Err(Error::Invalid("Nilai consent tidak valid."));
        }
        if let Some(target) = target {
            target.execute(
                "INSERT INTO memories(id, content, created_at, updated_at, source, consent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, content, created, updated, origin, consent],
            )?;
        }
        hash.update(b"M");
        hash.update(id.to_le_bytes());
        for value in [&content, &created, &updated, &origin] {
            field(&mut hash, value);
        }
        hash.update([consent.map_or(2, |value| value as u8)]);
        highest_id = highest_id.max(id);
        memories += 1;
    }
    let sequence: i64 = if table_exists(db, "sqlite_sequence")? {
        db.query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='memories'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0)
    } else {
        0
    };
    let high_water = highest_id.max(sequence);
    if let Some(target) = target {
        target.execute("DELETE FROM sqlite_sequence WHERE name='memories'", [])?;
        target.execute(
            "INSERT INTO sqlite_sequence(name, seq) VALUES ('memories', ?1)",
            [high_water],
        )?;
    }
    hash.update(b"S");
    hash.update(high_water.to_le_bytes());

    let mut reminders = 0;
    if table_exists(db, "reminders")? {
        let mut read =
            db.prepare("SELECT id, title, due_utc, delivered FROM reminders ORDER BY id")?;
        let mut rows = read.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let title: String = row.get(1)?;
            let due_utc: i64 = row.get(2)?;
            let delivered: i64 = row.get(3)?;
            if !matches!(delivered, 0 | 1) {
                return Err(Error::Invalid("Status reminder tidak valid."));
            }
            if let Some(target) = target {
                target.execute(
                    "INSERT INTO reminders(id, title, due_utc, delivered) VALUES (?1, ?2, ?3, ?4)",
                    params![id, title, due_utc, delivered],
                )?;
            }
            hash.update(b"R");
            hash.update(id.to_le_bytes());
            field(&mut hash, &title);
            hash.update(due_utc.to_le_bytes());
            hash.update(delivered.to_le_bytes());
            reminders += 1;
        }
    }
    let fingerprint = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(Snapshot {
        memories,
        reminders,
        fingerprint,
    })
}
