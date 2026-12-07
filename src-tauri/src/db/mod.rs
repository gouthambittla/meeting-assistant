mod meetings;
mod settings;

pub use meetings::{CachedMeeting, MeetingsRepo};
pub use settings::{Settings, SettingsRepo, ThemePref};

use crate::error::{AppError, AppResult};
use crate::secrets::{SecretKey, SecretStore};
use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard, Once};

const TEST_KEY: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("../../migrations/0001_init.sql")),
        M::up(include_str!("../../migrations/0002_calendar_meta.sql")),
    ])
}

/// SQLite marks itself initialized before SQLCipher's extra init hook has
/// finished, so a second thread can return early from `sqlite3_initialize` and
/// then fail `PRAGMA key` with "sqlcipher not initialized". Initialize once,
/// under a lock, before any connection is opened.
fn ensure_sqlite_init() -> AppResult<()> {
    static INIT: Once = Once::new();
    static RC: AtomicI32 = AtomicI32::new(0);
    INIT.call_once(|| {
        // SAFETY: sqlite3_initialize takes no arguments and is safe to call at any time.
        let rc = unsafe { rusqlite::ffi::sqlite3_initialize() };
        RC.store(rc, Ordering::SeqCst);
    });
    match RC.load(Ordering::SeqCst) {
        0 => Ok(()),
        rc => Err(AppError::Db(format!("SQLite initialization failed ({rc})"))),
    }
}

fn db_err(e: impl std::fmt::Display) -> AppError {
    AppError::Db(e.to_string())
}

/// Encrypted SQLite database. The connection lives behind a mutex.
pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    /// Opens (or creates) the encrypted database at `path`. The key lives in the
    /// secret store; an existing file whose key is gone yields `DbKeyMissing`
    /// and is left untouched.
    pub fn open(path: &Path, secrets: &dyn SecretStore) -> AppResult<Db> {
        match secrets.get(SecretKey::DbKey)? {
            Some(key) => Self::open_with_key(path, &key),
            None if path.exists() => Err(AppError::DbKeyMissing),
            None => {
                // Persist the key before the file exists: a leftover key with no
                // file is harmless, a file with no key forces a destructive reset.
                let key = new_key();
                secrets.set(SecretKey::DbKey, &key)?;
                Self::open_with_key(path, &key)
            }
        }
    }

    pub fn open_in_memory() -> AppResult<Db> {
        ensure_sqlite_init()?;
        let conn = Connection::open_in_memory().map_err(db_err)?;
        Self::init(conn, TEST_KEY)
    }

    /// Generates and stores a new key, then deletes the database files and
    /// recreates an empty DB. The key is stored first: if Credential Manager
    /// is unavailable, the error is returned and the files are left untouched.
    pub fn reset(path: &Path, secrets: &dyn SecretStore) -> AppResult<Db> {
        let key = new_key();
        secrets.set(SecretKey::DbKey, &key)?;
        remove_if_exists(path)?;
        for suffix in ["-wal", "-shm"] {
            let mut p = path.as_os_str().to_owned();
            p.push(suffix);
            remove_if_exists(&PathBuf::from(p))?;
        }
        Self::open_with_key(path, &key)
    }

    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> AppResult<T> {
        let guard: MutexGuard<Connection> = self
            .conn
            .lock()
            .map_err(|_| AppError::Db("database lock poisoned".into()))?;
        f(&guard).map_err(db_err)
    }

    fn open_with_key(path: &Path, key: &str) -> AppResult<Db> {
        ensure_sqlite_init()?;
        let conn = Connection::open(path).map_err(db_err)?;
        Self::init(conn, key)
    }

    fn init(mut conn: Connection, key: &str) -> AppResult<Db> {
        conn.execute_batch(&format!("PRAGMA key = \"x'{key}'\";"))
            .map_err(db_err)?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|_| AppError::Db("Could not unlock the database with the stored key".into()))?;
        migrations().to_latest(&mut conn).map_err(db_err)?;
        Ok(Db {
            conn: Mutex::new(conn),
        })
    }
}

fn new_key() -> String {
    let bytes: [u8; 32] = rand::random();
    hex::encode(bytes)
}

fn remove_if_exists(p: &Path) -> AppResult<()> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AppError::Io(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecretStore;

    fn user_version(db: &Db) -> i64 {
        db.with_conn(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
            .unwrap()
    }

    #[test]
    fn parallel_in_memory_opens_all_succeed() {
        let handles: Vec<_> = (0..16)
            .map(|_| std::thread::spawn(|| Db::open_in_memory().is_ok()))
            .collect();
        for h in handles {
            assert!(h.join().unwrap());
        }
    }

    #[test]
    fn open_creates_encrypted_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets = MemorySecretStore::default();
        drop(Db::open(&path, &secrets).unwrap());
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() >= 16);
        assert_ne!(&bytes[..16], b"SQLite format 3\0");
        let key = secrets.get(SecretKey::DbKey).unwrap().unwrap();
        assert_eq!(key.len(), 64);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn reopen_with_same_key_reads_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets = MemorySecretStore::default();
        let db = Db::open(&path, &secrets).unwrap();
        SettingsRepo(&db)
            .save(&Settings {
                reminder_minutes: 7,
                ..Settings::default()
            })
            .unwrap();
        drop(db);
        let db = Db::open(&path, &secrets).unwrap();
        assert_eq!(SettingsRepo(&db).load().unwrap().reminder_minutes, 7);
    }

    #[test]
    fn missing_key_with_existing_file_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets = MemorySecretStore::default();
        drop(Db::open(&path, &secrets).unwrap());
        let before = std::fs::read(&path).unwrap();
        secrets.delete(SecretKey::DbKey).unwrap();
        assert!(matches!(
            Db::open(&path, &secrets),
            Err(AppError::DbKeyMissing)
        ));
        assert!(path.exists());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn reset_recreates_empty_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets = MemorySecretStore::default();
        let db = Db::open(&path, &secrets).unwrap();
        SettingsRepo(&db)
            .save(&Settings {
                reminder_minutes: 7,
                ..Settings::default()
            })
            .unwrap();
        drop(db);
        secrets.delete(SecretKey::DbKey).unwrap();
        assert!(matches!(
            Db::open(&path, &secrets),
            Err(AppError::DbKeyMissing)
        ));
        let db = Db::reset(&path, &secrets).unwrap();
        assert_eq!(SettingsRepo(&db).load().unwrap(), Settings::default());
        assert!(secrets.get(SecretKey::DbKey).unwrap().is_some());
    }

    #[test]
    fn migrations_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets = MemorySecretStore::default();
        let v1 = user_version(&Db::open(&path, &secrets).unwrap());
        let v2 = user_version(&Db::open(&path, &secrets).unwrap());
        assert_eq!(v1, v2);
        assert!(v1 >= 1);
    }

    struct FailingSetStore;
    impl SecretStore for FailingSetStore {
        fn get(&self, _: SecretKey) -> AppResult<Option<String>> {
            Ok(None)
        }
        fn set(&self, _: SecretKey, _: &str) -> AppResult<()> {
            Err(AppError::Secret("store unavailable".into()))
        }
        fn delete(&self, _: SecretKey) -> AppResult<()> {
            Ok(())
        }
    }

    #[test]
    fn failed_key_persist_creates_no_db_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        assert!(Db::open(&path, &FailingSetStore).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn reset_with_unavailable_credential_store_leaves_db_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        drop(Db::open(&path, &MemorySecretStore::default()).unwrap());
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            Db::reset(&path, &FailingSetStore),
            Err(AppError::Secret(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn wrong_key_errors_without_touching_file_or_leaking_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets = MemorySecretStore::default();
        drop(Db::open(&path, &secrets).unwrap());
        let before = std::fs::read(&path).unwrap();
        let wrong = "ab".repeat(32);
        secrets.set(SecretKey::DbKey, &wrong).unwrap();
        let err = match Db::open(&path, &secrets) {
            Err(e) => e,
            Ok(_) => panic!("open with wrong key must fail"),
        };
        assert!(matches!(err, AppError::Db(_)), "got {err:?}");
        assert!(!err.to_string().contains(&wrong));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
