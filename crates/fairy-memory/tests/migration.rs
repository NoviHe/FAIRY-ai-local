use std::{fs, path::Path};

use fairy_memory::{
    Error, MemoryStore, MigrationResult, backup, dry_run, migrate, restore, verify_backup,
};
use rusqlite::Connection;

const LEGACY: &str = "
    CREATE TABLE memories (
        id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL,
        created_at TEXT NOT NULL, updated_at TEXT NOT NULL
    );
    CREATE TABLE reminders (
        id INTEGER PRIMARY KEY, title TEXT NOT NULL, due_utc INTEGER NOT NULL,
        delivered INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE unrelated_credentials (secret TEXT NOT NULL);
    INSERT INTO unrelated_credentials VALUES ('unused-fixture-key');
    INSERT INTO memories VALUES (2, 'Kucing café 🐈', '2026-01-02 03:04:05', '2026-02-02 03:04:05');
    INSERT INTO memories VALUES (3, 'Jadwal kereta', '2026-01-03', '2026-01-03');
    INSERT INTO memories VALUES (71, 'Deleted', '2026-01-01', '2026-01-01');
    DELETE FROM memories WHERE id=71;
    INSERT INTO reminders VALUES (4, 'Rapat', 1797244800, 0);
    INSERT INTO reminders VALUES (9, 'Selesai', 1797158400, 1);
";

fn fixture_dir() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let cache = root.join("cache");
    fs::create_dir_all(&cache).unwrap();
    tempfile::Builder::new()
        .prefix("fairy-memory-fixture-")
        .tempdir_in(cache)
        .unwrap()
}

fn seed(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(LEGACY).unwrap();
}

#[test]
fn read_only_snapshot_import_and_restore_preserve_data_and_sequence() {
    let dir = fixture_dir();
    let legacy = dir.path().join("legacy #fixture.db");
    let saved = dir.path().join("backup.db");
    let target = dir.path().join("data/memory.db");
    let recovered = dir.path().join("recovered/memory.db");
    seed(&legacy);
    let original = fs::read(&legacy).unwrap();

    let report = dry_run(&legacy).unwrap();
    assert_eq!((report.memories, report.reminders), (2, 2));
    assert!(!target.exists());
    assert_eq!(backup(&legacy, &saved).unwrap(), report);
    assert_eq!(verify_backup(&saved).unwrap(), report);
    assert!(verify_backup(&legacy).is_err());
    assert!(matches!(backup(&legacy, &saved), Err(Error::Conflict)));
    assert_eq!(
        migrate(&saved, &target).unwrap(),
        MigrationResult::Imported(report.clone())
    );
    assert_eq!(
        migrate(&saved, &target).unwrap(),
        MigrationResult::AlreadyApplied(report.clone())
    );
    assert_eq!(
        restore(&saved, &recovered).unwrap(),
        MigrationResult::Imported(report.clone())
    );
    assert_eq!(dry_run(&recovered).unwrap(), report);

    for path in [&saved, &target, &recovered] {
        let db = Connection::open(path).unwrap();
        let unrelated_count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE name='unrelated_credentials'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let reminder: (i64, i64) = db
            .query_row(
                "SELECT due_utc, delivered FROM reminders WHERE id=9",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(unrelated_count, 0);
        assert_eq!(reminder, (1797158400, 1));
    }

    let store = MemoryStore::open(&target).unwrap();
    let found = store.recall(r#"Kucing OR "@""#).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, 2);
    assert_eq!(found[0].content, "Kucing café 🐈");
    assert_eq!(found[0].created_at, "2026-01-02 03:04:05");
    assert_eq!(found[0].updated_at, "2026-02-02 03:04:05");
    assert_eq!(found[0].source, "legacy");
    assert_eq!(found[0].consent, None);
    assert_eq!(store.add("Catatan baru").unwrap(), 72);
    assert_eq!(
        migrate(&saved, &target).unwrap(),
        MigrationResult::AlreadyApplied(report)
    );
    assert_eq!(store.list(None).unwrap().len(), 3);
    assert_eq!(fs::read(&legacy).unwrap(), original);
}

#[test]
fn memory_edits_and_deletes_update_full_text_search_across_reopen() {
    let dir = fixture_dir();
    let legacy = dir.path().join("legacy.db");
    let target = dir.path().join("memory.db");
    seed(&legacy);
    migrate(&legacy, &target).unwrap();
    let store = MemoryStore::open(&target).unwrap();
    let preview = store.recall("Kucing").unwrap().remove(0);
    assert!(store.update(2, "Anjing").unwrap());
    assert!(!store.update_if_unchanged(&preview, "Stale edit").unwrap());
    assert!(!store.delete_if_unchanged(&preview).unwrap());
    assert!(store.recall("Kucing").unwrap().is_empty());
    assert_eq!(store.recall("Anjing").unwrap()[0].id, 2);
    assert!(!store.update(9999, "Missing").unwrap());
    drop(store);
    let reopened = MemoryStore::open(&target).unwrap();
    assert_eq!(reopened.recall("Anjing").unwrap()[0].id, 2);
    assert!(reopened.delete(2).unwrap());
    assert!(reopened.recall("Anjing").unwrap().is_empty());
    assert!(!reopened.delete(2).unwrap());
    assert_eq!(reopened.list(Some(4)).unwrap().len(), 1);
}

#[test]
fn rejects_conflicting_destination_and_does_not_publish_failed_import() {
    let dir = fixture_dir();
    let legacy = dir.path().join("legacy.db");
    let changed = dir.path().join("changed.db");
    let invalid = dir.path().join("invalid.db");
    let target = dir.path().join("data/memory.db");
    let unpublished = dir.path().join("data/failed.db");
    seed(&legacy);
    seed(&changed);
    seed(&invalid);
    Connection::open(&changed)
        .unwrap()
        .execute("UPDATE memories SET content='Changed' WHERE id=2", [])
        .unwrap();
    Connection::open(&invalid)
        .unwrap()
        .execute("UPDATE reminders SET delivered=3 WHERE id=9", [])
        .unwrap();
    migrate(&legacy, &target).unwrap();
    let original_target = fs::read(&target).unwrap();

    assert!(matches!(migrate(&changed, &target), Err(Error::Conflict)));
    assert_eq!(fs::read(&target).unwrap(), original_target);
    assert!(matches!(
        migrate(&invalid, &unpublished),
        Err(Error::Invalid(_))
    ));
    assert!(!unpublished.exists());
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
    assert!(restore(&legacy, &unpublished).is_err());
    assert!(!unpublished.exists());
}

#[test]
fn rejects_source_with_journal_sidecar() {
    let dir = fixture_dir();
    let legacy = dir.path().join("legacy.db");
    seed(&legacy);
    fs::write(dir.path().join("legacy.db-wal"), b"synthetic").unwrap();
    assert!(matches!(dry_run(&legacy), Err(Error::Invalid(_))));
}

#[test]
fn concurrent_imports_publish_only_one_database_and_can_be_retried() {
    let dir = fixture_dir();
    let legacy = dir.path().join("legacy.db");
    let target = dir.path().join("data/memory.db");
    seed(&legacy);
    let barrier = std::sync::Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        let import = || {
            barrier.wait();
            migrate(&legacy, &target)
        };
        let first = scope.spawn(import);
        let second = scope.spawn(import);
        (first.join().unwrap(), second.join().unwrap())
    });
    let imported = [first, second]
        .into_iter()
        .filter(|result| matches!(result, Ok(MigrationResult::Imported(_))))
        .count();
    assert_eq!(imported, 1);
    assert_eq!(dry_run(&target).unwrap().memories, 2);
    assert!(matches!(
        migrate(&legacy, &target),
        Ok(MigrationResult::AlreadyApplied(_))
    ));
    assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
}
