use crate::calendar::{CalendarService, fake::FakeCalendar};
use crate::clock::Clock;
use crate::db::{Db, Settings, SettingsRepo};
use crate::error::{AppError, AppResult};
use crate::secrets::SecretStore;
use serde::Serialize;
use specta::Type;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Whether the app started without access to its database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupState {
    pub locked: bool,
}

/// Shared application state. `db` is `None` while the app is locked (the
/// database key is missing); only `reset_local_data` can unlock it.
pub struct AppState {
    db: RwLock<Option<Arc<Db>>>,
    db_path: Option<PathBuf>,
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
    settings: RwLock<Settings>,
    calendar: RwLock<Option<Arc<CalendarService>>>,
}

fn poisoned() -> AppError {
    AppError::Db("state lock poisoned".into())
}

/// A calendar service over `db`, starting on the sample calendar.
fn new_calendar(db: &Arc<Db>, clock: &Arc<dyn Clock>) -> Arc<CalendarService> {
    Arc::new(CalendarService::new(
        db.clone(),
        clock.clone(),
        Arc::new(FakeCalendar::new(clock.clone())),
    ))
}

impl AppState {
    /// Opens the database at `db_path`; a missing key starts the app locked.
    pub fn open(
        db_path: PathBuf,
        secrets: Arc<dyn SecretStore>,
        clock: Arc<dyn Clock>,
    ) -> AppResult<AppState> {
        let (db, settings) = match Db::open(&db_path, secrets.as_ref()) {
            Ok(db) => {
                let settings = SettingsRepo(&db).load()?;
                (Some(Arc::new(db)), settings)
            }
            Err(AppError::DbKeyMissing) => (None, Settings::default()),
            Err(e) => return Err(e),
        };
        let calendar = db.as_ref().map(|d| new_calendar(d, &clock));
        Ok(AppState {
            db: RwLock::new(db),
            db_path: Some(db_path),
            secrets,
            clock,
            settings: RwLock::new(settings),
            calendar: RwLock::new(calendar),
        })
    }

    /// State over an in-memory database, for tests.
    pub fn in_memory(secrets: Arc<dyn SecretStore>, clock: Arc<dyn Clock>) -> AppResult<AppState> {
        let db = Db::open_in_memory()?;
        let settings = SettingsRepo(&db).load()?;
        let db = Arc::new(db);
        let calendar = new_calendar(&db, &clock);
        Ok(AppState {
            db: RwLock::new(Some(db)),
            db_path: None,
            secrets,
            clock,
            settings: RwLock::new(settings),
            calendar: RwLock::new(Some(calendar)),
        })
    }

    pub fn is_locked(&self) -> bool {
        self.db.read().map(|d| d.is_none()).unwrap_or(true)
    }

    /// The open database, or `DbKeyMissing` while locked.
    pub fn db(&self) -> AppResult<Arc<Db>> {
        self.db
            .read()
            .map_err(|_| poisoned())?
            .clone()
            .ok_or(AppError::DbKeyMissing)
    }

    /// The calendar service, or `DbKeyMissing` while locked.
    pub fn calendar(&self) -> AppResult<Arc<CalendarService>> {
        self.calendar
            .read()
            .map_err(|_| poisoned())?
            .clone()
            .ok_or(AppError::DbKeyMissing)
    }

    pub fn settings(&self) -> AppResult<Settings> {
        self.db()?;
        Ok(self.settings.read().map_err(|_| poisoned())?.clone())
    }

    /// Validates, persists and caches `new`.
    pub fn save_settings(&self, new: Settings) -> AppResult<Settings> {
        new.validate()?;
        let db = self.db()?;
        SettingsRepo(&db).save(&new)?;
        *self.settings.write().map_err(|_| poisoned())? = new.clone();
        Ok(new)
    }

    /// Deletes the database, creates a fresh one and unlocks the app.
    pub fn reset(&self) -> AppResult<()> {
        if !self.is_locked() {
            return Err(AppError::InvalidInput("Local data is not locked".into()));
        }
        let path = self
            .db_path
            .as_ref()
            .ok_or_else(|| AppError::InvalidInput("no database file to reset".into()))?;
        let db = Db::reset(path, self.secrets.as_ref())?;
        let settings = SettingsRepo(&db).load()?;
        *self.settings.write().map_err(|_| poisoned())? = settings;
        let db = Arc::new(db);
        *self.calendar.write().map_err(|_| poisoned())? = Some(new_calendar(&db, &self.clock));
        *self.db.write().map_err(|_| poisoned())? = Some(db);
        Ok(())
    }

    pub fn startup_state(&self) -> StartupState {
        StartupState {
            locked: self.is_locked(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::SystemClock;
    use crate::secrets::{MemorySecretStore, SecretKey};

    #[test]
    fn reset_rejected_when_unlocked() {
        let state = AppState::in_memory(
            Arc::new(MemorySecretStore::default()),
            Arc::new(SystemClock),
        )
        .unwrap();
        assert!(matches!(state.reset(), Err(AppError::InvalidInput(_))));
        assert!(!state.is_locked());
    }

    #[test]
    fn missing_key_starts_locked_and_reset_unlocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        drop(Db::open(&path, secrets.as_ref()).unwrap());
        secrets.delete(SecretKey::DbKey).unwrap();

        let state = AppState::open(path, secrets, Arc::new(SystemClock)).unwrap();
        assert!(state.startup_state().locked);
        assert_eq!(state.settings().unwrap_err(), AppError::DbKeyMissing);

        assert_eq!(state.calendar().err(), Some(AppError::DbKeyMissing));

        state.reset().unwrap();
        assert!(!state.startup_state().locked);
        assert!(state.calendar().is_ok());
        assert_eq!(state.settings().unwrap(), Settings::default());
    }
}
