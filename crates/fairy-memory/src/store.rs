use std::{path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};

use crate::Error;

pub(crate) const APP_ID: i64 = 0x4641_4952;
pub(crate) const BACKUP_ID: i64 = 0x4641_4942;
pub(crate) const SCHEMA_VERSION: i64 = 1;
const MAX_WIB_TIMESTAMP: i64 = 253_402_275_599;

pub(crate) const SCHEMA: &str = "
    CREATE TABLE memories (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        content TEXT NOT NULL,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        source TEXT NOT NULL DEFAULT 'local',
        consent INTEGER CHECK (consent IN (0, 1))
    );
    CREATE TABLE reminders (
        id INTEGER PRIMARY KEY,
        title TEXT NOT NULL,
        due_utc INTEGER NOT NULL,
        delivered INTEGER NOT NULL DEFAULT 0 CHECK (delivered IN (0, 1))
    );
    CREATE TABLE migration_journal (
        source_digest TEXT PRIMARY KEY,
        imported_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );
    CREATE VIRTUAL TABLE memory_search
    USING fts5(content, content='memories', content_rowid='id');
    CREATE TRIGGER memory_search_insert AFTER INSERT ON memories BEGIN
        INSERT INTO memory_search(rowid, content) VALUES (new.id, new.content);
    END;
    CREATE TRIGGER memory_search_delete AFTER DELETE ON memories BEGIN
        INSERT INTO memory_search(memory_search, rowid, content)
        VALUES ('delete', old.id, old.content);
    END;
    CREATE TRIGGER memory_search_update AFTER UPDATE OF content ON memories BEGIN
        INSERT INTO memory_search(memory_search, rowid, content)
        VALUES ('delete', old.id, old.content);
        INSERT INTO memory_search(rowid, content) VALUES (new.id, new.content);
    END;
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub id: i64,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
    pub source: String,
    pub consent: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: i64,
    pub title: String,
    pub due_utc: i64,
    pub delivered: bool,
}

pub struct MemoryStore {
    connection: Connection,
}

impl MemoryStore {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        check_identity(&connection, APP_ID)?;
        connection.busy_timeout(Duration::from_secs(3))?;
        connection.pragma_update(None, "cache_size", -8192)?;
        connection.pragma_update(None, "secure_delete", "ON")?;
        connection.pragma_update(None, "trusted_schema", "OFF")?;
        Ok(Self { connection })
    }

    pub fn add(&self, content: &str) -> Result<i64, Error> {
        let content = validate_content(content)?;
        self.connection.execute(
            "INSERT INTO memories(content, consent) VALUES (?1, 1)",
            [content],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn update(&self, id: i64, content: &str) -> Result<bool, Error> {
        let content = validate_content(content)?;
        let rows = self.connection.execute(
            "UPDATE memories SET content=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![content, id],
        )?;
        Ok(rows == 1)
    }

    pub fn delete(&self, id: i64) -> Result<bool, Error> {
        Ok(self
            .connection
            .execute("DELETE FROM memories WHERE id=?1", [id])?
            == 1)
    }

    pub fn update_if_unchanged(&self, previous: &Memory, content: &str) -> Result<bool, Error> {
        let content = validate_content(content)?;
        let count = self.connection.execute(
            "UPDATE memories SET content=?1, updated_at=CURRENT_TIMESTAMP
             WHERE id=?2 AND content=?3 AND updated_at=?4",
            params![content, previous.id, previous.content, previous.updated_at],
        )?;
        Ok(count == 1)
    }

    pub fn delete_if_unchanged(&self, previous: &Memory) -> Result<bool, Error> {
        let count = self.connection.execute(
            "DELETE FROM memories WHERE id=?1 AND content=?2 AND updated_at=?3",
            params![previous.id, previous.content, previous.updated_at],
        )?;
        Ok(count == 1)
    }

    pub fn list(&self, before_id: Option<i64>) -> Result<Vec<Memory>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT id, content, created_at, updated_at, source, consent
             FROM memories WHERE (?1 IS NULL OR id < ?1) ORDER BY id DESC LIMIT 50",
        )?;
        let rows = statement.query_map([before_id], map_memory)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn recall(&self, input: &str) -> Result<Vec<Memory>, Error> {
        let query = input
            .split(|character: char| !character.is_alphanumeric())
            .filter(|term| !term.is_empty())
            .take(12)
            .map(|term| format!("\"{}\"", term.chars().take(64).collect::<String>()))
            .collect::<Vec<_>>()
            .join(" OR ");
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut statement = self.connection.prepare(
            "SELECT m.id, m.content, m.created_at, m.updated_at, m.source, m.consent
             FROM memory_search JOIN memories m ON m.id=memory_search.rowid
             WHERE memory_search MATCH ?1 ORDER BY rank, m.id LIMIT 4",
        )?;
        let rows = statement.query_map([query], map_memory)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_reminder(&self, title: &str, due_utc: i64) -> Result<i64, Error> {
        let title = validate_reminder_title(title)?;
        validate_timestamp(due_utc)?;
        self.connection.execute(
            "INSERT INTO reminders(title, due_utc, delivered) VALUES (?1, ?2, 0)",
            params![title, due_utc],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn list_reminders(&self) -> Result<Vec<Reminder>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT id, title, due_utc, delivered FROM reminders
             ORDER BY delivered, due_utc, id",
        )?;
        let rows = statement.query_map([], map_reminder)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Atomically claims due reminders before returning them, so a restart cannot redeliver them.
    pub fn claim_due_reminders(&mut self, now_utc: i64) -> Result<Vec<Reminder>, Error> {
        validate_timestamp(now_utc)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let reminders = {
            let mut statement = transaction.prepare(
                "SELECT id, title, due_utc, delivered FROM reminders
                 WHERE due_utc <= ?1 AND delivered = 0 ORDER BY due_utc, id",
            )?;
            let rows = statement.query_map([now_utc], map_reminder)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for reminder in &reminders {
            transaction.execute(
                "UPDATE reminders SET delivered = 1 WHERE id = ?1 AND delivered = 0",
                [reminder.id],
            )?;
        }
        transaction.commit()?;
        Ok(reminders
            .into_iter()
            .map(|mut reminder| {
                reminder.delivered = true;
                reminder
            })
            .collect())
    }
}

fn map_memory(row: &rusqlite::Row<'_>) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: row.get(0)?,
        content: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        source: row.get(4)?,
        consent: row.get(5)?,
    })
}

fn map_reminder(row: &rusqlite::Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder {
        id: row.get(0)?,
        title: row.get(1)?,
        due_utc: row.get(2)?,
        delivered: row.get(3)?,
    })
}

fn validate_reminder_title(title: &str) -> Result<&str, Error> {
    let title = title.trim();
    if title.is_empty() || title.len() > 512 || title.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "Judul pengingat kosong, mengandung karakter kontrol, atau melebihi 512 byte.",
        ));
    }
    Ok(title)
}

fn validate_timestamp(timestamp: i64) -> Result<(), Error> {
    if !(0..=MAX_WIB_TIMESTAMP).contains(&timestamp) {
        return Err(Error::Invalid(
            "Waktu UTC pengingat di luar rentang tanggal WIB tahun 1970 sampai 9999.",
        ));
    }
    Ok(())
}

/// Parse a strict local WIB date and time in YYYY-MM-DD HH:MM form.
pub fn parse_wib_datetime(input: &str) -> Result<i64, Error> {
    let invalid = || Error::Invalid("Waktu harus berformat YYYY-MM-DD HH:MM dalam WIB.");
    if input.len() != 16
        || !input.is_ascii()
        || &input[4..5] != "-"
        || &input[7..8] != "-"
        || &input[10..11] != " "
        || &input[13..14] != ":"
    {
        return Err(invalid());
    }
    let year: i64 = input[0..4].parse().map_err(|_| invalid())?;
    let month: i64 = input[5..7].parse().map_err(|_| invalid())?;
    let day: i64 = input[8..10].parse().map_err(|_| invalid())?;
    let hour: i64 = input[11..13].parse().map_err(|_| invalid())?;
    let minute: i64 = input[14..16].parse().map_err(|_| invalid())?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(invalid()),
    };
    if !(1970..=9999).contains(&year)
        || !(1..=days_in_month).contains(&day)
        || hour > 23
        || minute > 59
        || !input
            .bytes()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7 | 10 | 13) || byte.is_ascii_digit())
    {
        return Err(invalid());
    }
    let days = days_from_civil(year, month, day);
    let timestamp = days * 86_400 + hour * 3_600 + minute * 60 - 7 * 3_600;
    validate_timestamp(timestamp)?;
    Ok(timestamp)
}

/// Format a Unix timestamp as a local WIB date and time.
pub fn format_wib_datetime(timestamp: i64) -> Result<String, Error> {
    validate_timestamp(timestamp)?;
    let local = timestamp + 7 * 3_600;
    let days = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Ok(format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        seconds / 3_600,
        seconds % 3_600 / 60
    ))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month, day)
}

fn validate_content(content: &str) -> Result<&str, Error> {
    let trimmed = content.trim();
    if trimmed.is_empty() || trimmed.len() > 16_384 {
        return Err(Error::Invalid("Catatan kosong atau melebihi 16 KiB."));
    }
    Ok(trimmed)
}

pub(crate) fn check_identity(connection: &Connection, app_id: i64) -> Result<(), Error> {
    let stored_id: i64 = connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if stored_id == app_id && version == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(Error::Invalid("Format database FAIRY tidak dikenali."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, MemoryStore) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("fairy-reminder-fixture-")
            .tempdir_in(cache)
            .unwrap();
        let path = dir.path().join("memory.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        connection
            .pragma_update(None, "application_id", APP_ID)
            .unwrap();
        connection
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .unwrap();
        drop(connection);
        let store = MemoryStore::open(&path).unwrap();
        (dir, store)
    }

    #[test]
    fn wib_datetime_round_trips_leap_days_and_year_boundary() {
        for value in [
            "1970-01-01 07:00",
            "2000-02-29 23:59",
            "2026-12-14 00:05",
            "9999-12-31 23:59",
        ] {
            let timestamp = parse_wib_datetime(value).unwrap();
            assert_eq!(format_wib_datetime(timestamp).unwrap(), value);
        }
        assert!(parse_wib_datetime("2025-02-29 10:00").is_err());
        assert!(parse_wib_datetime("2026-13-01 10:00").is_err());
        assert!(parse_wib_datetime("2026-01-01 24:00").is_err());
        assert!(parse_wib_datetime("２０２６-01-01 10:00").is_err());
        assert!(parse_wib_datetime("1970-01-01 06:59").is_err());
        assert!(parse_wib_datetime("2026-01-01T10:00").is_err());
    }

    #[test]
    fn overdue_reminders_are_claimed_once_and_persist_after_reopen() {
        let (dir, mut store) = fixture();
        let now = parse_wib_datetime("2026-12-14 12:00").unwrap();
        let past = store
            .add_reminder("Tertunda sebelum aplikasi dibuka", now - 60)
            .unwrap();
        let due = store.add_reminder("Sudah waktunya", now).unwrap();
        let future = store.add_reminder("Belum waktunya", now + 60).unwrap();

        let claimed = store.claim_due_reminders(now).unwrap();
        assert_eq!(
            claimed.iter().map(|item| item.id).collect::<Vec<_>>(),
            [past, due]
        );
        assert!(claimed.iter().all(|item| item.delivered));
        assert!(store.claim_due_reminders(now).unwrap().is_empty());
        let reminders = store.list_reminders().unwrap();
        assert_eq!(reminders[0].id, future);
        assert!(!reminders[0].delivered);
        assert!(reminders[1].delivered && reminders[2].delivered);

        let path = dir.path().join("memory.db");
        drop(store);
        let mut reopened = MemoryStore::open(&path).unwrap();
        assert_eq!(
            reopened
                .claim_due_reminders(now + 120)
                .unwrap()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            [future]
        );
        assert!(reopened.claim_due_reminders(now + 120).unwrap().is_empty());
        assert_eq!(reopened.list_reminders().unwrap().len(), 3);
    }

    #[test]
    fn reminder_validation_rejects_invalid_title_and_time() {
        let (_dir, store) = fixture();
        assert!(store.add_reminder("  ", 1).is_err());
        assert!(store.add_reminder("bad\nreminder", 1).is_err());
        assert!(store.add_reminder("Too early", -1).is_err());
        assert!(
            store
                .add_reminder("Too late", MAX_WIB_TIMESTAMP + 1)
                .is_err()
        );
    }
}
