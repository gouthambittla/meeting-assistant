use crate::ai::{AiProvider, ClaudeProvider};
use crate::auth::{MsAuth, MsAuthConfig};
use crate::calendar::graph::GraphCalendar;
use crate::calendar::{CalendarService, CalendarSource, MeetingsView, fake::FakeCalendar};
use crate::clock::Clock;
use crate::db::{Db, Settings, SettingsRepo};
use crate::error::{AppError, AppResult};
use crate::join::{JoinedVia, SystemOpener, UrlOpener};
use crate::secrets::{SecretKey, SecretStore};
use serde::Serialize;
use specta::Type;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use url::Url;

/// Why the app started without access to its database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LockReason {
    /// The database file exists but its key is gone from Credential Manager.
    KeyMissing,
    /// The stored key does not open the file, or the file is damaged.
    CannotUnlock,
    /// Credential Manager could not be read; a restart may fix it.
    KeyUnavailable,
}

impl LockReason {
    fn from_open_error(e: &AppError) -> Self {
        match e {
            AppError::DbKeyMissing => LockReason::KeyMissing,
            AppError::Secret(_) => LockReason::KeyUnavailable,
            _ => LockReason::CannotUnlock,
        }
    }
}

/// Whether the app started without access to its database, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupState {
    pub locked: bool,
    pub reason: Option<LockReason>,
}

/// Shared application state. `db` is `None` while the app is locked (the
/// database could not be opened); only `reset_local_data` can unlock it.
pub struct AppState {
    db: RwLock<Option<Arc<Db>>>,
    db_path: Option<PathBuf>,
    pub secrets: Arc<dyn SecretStore>,
    pub clock: Arc<dyn Clock>,
    settings: RwLock<Settings>,
    calendar: RwLock<Option<Arc<CalendarService>>>,
    http: reqwest::Client,
    endpoints: MsEndpoints,
    ms_auth: RwLock<Option<Arc<MsAuth>>>,
    ai: Arc<dyn AiProvider>,
    /// Shared with `ai`; follows `Settings.claude_model`.
    claude_model: Arc<RwLock<String>>,
    /// Opens meeting links; replaceable in tests.
    opener: Arc<dyn UrlOpener>,
    /// A meeting the user asked to open before the web view was listening.
    pending_open: Mutex<Option<String>>,
    /// Why the database could not be opened at startup; cleared by `reset`.
    lock_reason: RwLock<Option<LockReason>>,
}

/// Microsoft endpoints; injectable so tests can point them at a mock server.
#[derive(Clone)]
struct MsEndpoints {
    authority: Url,
    graph: Url,
}

impl Default for MsEndpoints {
    fn default() -> Self {
        Self {
            authority: Url::parse("https://login.microsoftonline.com").expect("static URL"),
            graph: Url::parse("https://graph.microsoft.com/v1.0").expect("static URL"),
        }
    }
}

fn new_http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("building the HTTP client with a timeout cannot fail")
}

fn new_ai(
    secrets: &Arc<dyn SecretStore>,
    http: &reqwest::Client,
    model: &Arc<RwLock<String>>,
) -> Arc<dyn AiProvider> {
    Arc::new(ClaudeProvider::new(
        secrets.clone(),
        http.clone(),
        ClaudeProvider::default_base_url(),
        model.clone(),
    ))
}

fn set_model(lock: &RwLock<String>, model: &str) -> AppResult<()> {
    *lock.write().map_err(|_| poisoned())? = model.to_string();
    Ok(())
}

fn poisoned() -> AppError {
    AppError::Db("state lock poisoned".into())
}

/// Auth for the configured client ID, or `None` without one.
fn build_auth(
    settings: &Settings,
    secrets: &Arc<dyn SecretStore>,
    clock: &Arc<dyn Clock>,
    http: &reqwest::Client,
    ep: &MsEndpoints,
) -> Option<Arc<MsAuth>> {
    let client_id = settings
        .ms_client_id
        .as_ref()
        .filter(|c| !c.trim().is_empty())?
        .clone();
    Some(Arc::new(MsAuth::new(
        MsAuthConfig {
            client_id,
            tenant: settings.ms_tenant.clone(),
            authority_base: ep.authority.clone(),
        },
        secrets.clone(),
        http.clone(),
        clock.clone(),
    )))
}

/// A calendar service over `db` that starts on the right source: Microsoft only
/// when a client ID is set and a refresh token is stored, else the sample
/// calendar. Starting on the sample calendar and switching later would wipe the
/// cache (and its `reminded_at` values) on every launch.
fn new_calendar(
    db: &Arc<Db>,
    clock: &Arc<dyn Clock>,
    settings: &Settings,
    secrets: &Arc<dyn SecretStore>,
    http: &reqwest::Client,
    ep: &MsEndpoints,
) -> (Arc<CalendarService>, Option<Arc<MsAuth>>) {
    let has_token = matches!(secrets.get(SecretKey::MsRefreshToken), Ok(Some(_)));
    let auth = build_auth(settings, secrets, clock, http, ep).filter(|_| has_token);
    let source: Arc<dyn CalendarSource> = match &auth {
        Some(a) => Arc::new(GraphCalendar::new(
            a.clone(),
            http.clone(),
            ep.graph.clone(),
        )),
        None => Arc::new(FakeCalendar::new(clock.clone())),
    };
    (
        Arc::new(CalendarService::new(db.clone(), clock.clone(), source)),
        auth,
    )
}

impl AppState {
    /// Opens the database at `db_path`. Never fails: if the database cannot
    /// be opened (missing or wrong key, damaged file, unreadable Credential
    /// Manager) the app starts locked with a reason, so the UI can offer a reset.
    pub fn open(
        db_path: PathBuf,
        secrets: Arc<dyn SecretStore>,
        clock: Arc<dyn Clock>,
    ) -> AppState {
        let opened = Db::open(&db_path, secrets.as_ref())
            .and_then(|db| SettingsRepo(&db).load().map(|s| (db, s)));
        let (db, settings, lock_reason) = match opened {
            Ok((db, settings)) => (Some(Arc::new(db)), settings, None),
            Err(e) => {
                let reason = LockReason::from_open_error(&e);
                eprintln!("local data locked at startup: {reason:?}");
                (None, Settings::default(), Some(reason))
            }
        };
        let http = new_http();
        let endpoints = MsEndpoints::default();
        let (calendar, auth) = match db.as_ref() {
            Some(d) => {
                let (c, a) = new_calendar(d, &clock, &settings, &secrets, &http, &endpoints);
                (Some(c), a)
            }
            None => (None, None),
        };
        let claude_model = Arc::new(RwLock::new(settings.claude_model.clone()));
        let ai = new_ai(&secrets, &http, &claude_model);
        AppState {
            db: RwLock::new(db),
            db_path: Some(db_path),
            secrets,
            clock,
            settings: RwLock::new(settings),
            calendar: RwLock::new(calendar),
            http,
            endpoints,
            ms_auth: RwLock::new(auth),
            ai,
            claude_model,
            opener: Arc::new(SystemOpener),
            pending_open: Mutex::new(None),
            lock_reason: RwLock::new(lock_reason),
        }
    }

    /// State over an in-memory database, for tests.
    pub fn in_memory(secrets: Arc<dyn SecretStore>, clock: Arc<dyn Clock>) -> AppResult<AppState> {
        let db = Db::open_in_memory()?;
        let settings = SettingsRepo(&db).load()?;
        let db = Arc::new(db);
        let http = new_http();
        let endpoints = MsEndpoints::default();
        let (calendar, auth) = new_calendar(&db, &clock, &settings, &secrets, &http, &endpoints);
        let claude_model = Arc::new(RwLock::new(settings.claude_model.clone()));
        let ai = new_ai(&secrets, &http, &claude_model);
        Ok(AppState {
            db: RwLock::new(Some(db)),
            db_path: None,
            secrets,
            clock,
            settings: RwLock::new(settings),
            calendar: RwLock::new(Some(calendar)),
            http,
            endpoints,
            ms_auth: RwLock::new(auth),
            ai,
            claude_model,
            opener: Arc::new(SystemOpener),
            pending_open: Mutex::new(None),
            lock_reason: RwLock::new(None),
        })
    }

    /// Points the Microsoft endpoints at a mock server (tests only).
    #[cfg(test)]
    fn with_ms_endpoints(mut self, authority: Url, graph: Url) -> Self {
        self.endpoints = MsEndpoints { authority, graph };
        self
    }

    /// Swaps the URL opener (tests only).
    #[cfg(test)]
    fn with_opener(mut self, opener: Arc<dyn UrlOpener>) -> Self {
        self.opener = opener;
        self
    }

    /// Remembers a meeting to open once the web view asks for it.
    pub fn set_pending_open(&self, id: &str) {
        if let Ok(mut p) = self.pending_open.lock() {
            *p = Some(id.to_string());
        }
    }

    /// Takes the remembered meeting id, if any (returned once).
    pub fn take_pending_open(&self) -> Option<String> {
        self.pending_open.lock().ok()?.take()
    }

    /// Opens the Teams link of meeting `id` from the current source's cache.
    pub fn join_meeting(&self, id: &str) -> AppResult<JoinedVia> {
        let view = self.calendar()?.view()?;
        let cached = view
            .meetings
            .iter()
            .find(|m| m.meeting.id == id)
            .ok_or_else(|| AppError::NotFound("Meeting not found".into()))?;
        let url = cached
            .meeting
            .join_url
            .as_deref()
            .ok_or_else(|| AppError::InvalidInput("This meeting has no Teams link".into()))?;
        crate::join::join(self.opener.as_ref(), url)
    }

    /// The AI provider every model call goes through.
    pub fn ai(&self) -> Arc<dyn AiProvider> {
        self.ai.clone()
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
        let old = self.settings.read().map_err(|_| poisoned())?.clone();
        SettingsRepo(&db).save(&new)?;
        *self.settings.write().map_err(|_| poisoned())? = new.clone();
        set_model(&self.claude_model, &new.claude_model)?;
        // The live `MsAuth` and Graph source hold the old client ID and tenant;
        // a session for the old app registration is no longer valid.
        if old.ms_client_id != new.ms_client_id || old.ms_tenant != new.ms_tenant {
            let signed_in = matches!(self.secrets.get(SecretKey::MsRefreshToken), Ok(Some(_)));
            let on_graph = self
                .calendar()
                .and_then(|c| c.view())
                .is_ok_and(|v| v.source == crate::calendar::SourceKind::Microsoft);
            if signed_in || on_graph {
                self.ms_sign_out()?;
            }
        }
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
        // Reset forgets the Microsoft session too, so the sample calendar is right.
        self.secrets.delete(SecretKey::MsRefreshToken)?;
        let settings = SettingsRepo(&db).load()?;
        self.unlock_with(db, settings)
    }

    /// Installs an opened database and everything built on it, and unlocks.
    fn unlock_with(&self, db: Db, settings: Settings) -> AppResult<()> {
        let db = Arc::new(db);
        let (calendar, auth) = new_calendar(
            &db,
            &self.clock,
            &settings,
            &self.secrets,
            &self.http,
            &self.endpoints,
        );
        set_model(&self.claude_model, &settings.claude_model)?;
        *self.settings.write().map_err(|_| poisoned())? = settings;
        *self.calendar.write().map_err(|_| poisoned())? = Some(calendar);
        *self.ms_auth.write().map_err(|_| poisoned())? = auth;
        *self.db.write().map_err(|_| poisoned())? = Some(db);
        *self.lock_reason.write().map_err(|_| poisoned())? = None;
        Ok(())
    }

    /// Tries to open the existing database again (e.g. after Credential
    /// Manager was unavailable at startup). Never deletes anything. Returns
    /// the resulting startup state, with an updated reason if still locked.
    pub fn retry_unlock(&self) -> StartupState {
        if self.is_locked()
            && let Some(path) = self.db_path.as_ref()
        {
            let opened = Db::open(path, self.secrets.as_ref())
                .and_then(|db| SettingsRepo(&db).load().map(|s| (db, s)))
                .and_then(|(db, s)| self.unlock_with(db, s));
            if let Err(e) = opened
                && let Ok(mut r) = self.lock_reason.write()
            {
                *r = Some(LockReason::from_open_error(&e));
            }
        }
        self.startup_state()
    }

    /// Signs in to Microsoft in the system browser, switches the calendar to
    /// Graph and refreshes it. Needs a client ID in settings.
    pub async fn ms_sign_in(&self, opener: &dyn UrlOpener) -> AppResult<MeetingsView> {
        let settings = self.settings()?;
        let auth = build_auth(
            &settings,
            &self.secrets,
            &self.clock,
            &self.http,
            &self.endpoints,
        )
        .ok_or_else(|| AppError::InvalidInput("Set a Microsoft client ID first".into()))?;
        let calendar = self.calendar()?;
        auth.sign_in(opener).await?;
        calendar.set_source(Arc::new(GraphCalendar::new(
            auth.clone(),
            self.http.clone(),
            self.endpoints.graph.clone(),
        )))?;
        *self.ms_auth.write().map_err(|_| poisoned())? = Some(auth);
        Ok(calendar.refresh().await)
    }

    /// Forgets the Microsoft session and goes back to the sample calendar,
    /// clearing the cached Microsoft meetings.
    pub fn ms_sign_out(&self) -> AppResult<MeetingsView> {
        let calendar = self.calendar()?;
        // Revoke the live session first so an in-flight refresh cannot write a
        // token back after the delete.
        if let Some(auth) = self.ms_auth.write().map_err(|_| poisoned())?.take() {
            auth.sign_out()?;
        }
        self.secrets.delete(SecretKey::MsRefreshToken)?;
        calendar.set_source(Arc::new(FakeCalendar::new(self.clock.clone())))?;
        calendar.view()
    }

    pub fn startup_state(&self) -> StartupState {
        let locked = self.is_locked();
        // A locked state without a recorded reason (e.g. a poisoned lock)
        // is reported as "cannot unlock".
        let reason = locked.then(|| {
            self.lock_reason
                .read()
                .ok()
                .and_then(|r| *r)
                .unwrap_or(LockReason::CannotUnlock)
        });
        StartupState { locked, reason }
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

        let state = AppState::open(path, secrets, Arc::new(SystemClock));
        assert!(state.startup_state().locked);
        assert_eq!(state.settings().unwrap_err(), AppError::DbKeyMissing);

        assert_eq!(state.calendar().err(), Some(AppError::DbKeyMissing));

        state.reset().unwrap();
        assert!(!state.startup_state().locked);
        assert!(state.calendar().is_ok());
        assert_eq!(state.settings().unwrap(), Settings::default());
    }

    fn locked(reason: LockReason) -> StartupState {
        StartupState {
            locked: true,
            reason: Some(reason),
        }
    }

    #[test]
    fn missing_key_reports_key_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        drop(Db::open(&path, secrets.as_ref()).unwrap());
        secrets.delete(SecretKey::DbKey).unwrap();
        let state = AppState::open(path, secrets, Arc::new(SystemClock));
        assert_eq!(state.startup_state(), locked(LockReason::KeyMissing));
    }

    #[test]
    fn wrong_key_starts_locked_and_reset_unlocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        drop(Db::open(&path, secrets.as_ref()).unwrap());
        secrets.set(SecretKey::DbKey, &"ab".repeat(32)).unwrap();

        let state = AppState::open(path, secrets, Arc::new(SystemClock));
        assert_eq!(state.startup_state(), locked(LockReason::CannotUnlock));
        assert_eq!(state.calendar().err(), Some(AppError::DbKeyMissing));

        state.reset().unwrap();
        assert_eq!(
            state.startup_state(),
            StartupState {
                locked: false,
                reason: None
            }
        );
        assert_eq!(state.settings().unwrap(), Settings::default());
    }

    #[test]
    fn corrupt_file_starts_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        secrets.set(SecretKey::DbKey, &"00".repeat(32)).unwrap();
        std::fs::write(
            &path,
            b"this is not a database, just junk bytes".repeat(200),
        )
        .unwrap();
        let state = AppState::open(path, secrets, Arc::new(SystemClock));
        assert_eq!(state.startup_state(), locked(LockReason::CannotUnlock));
    }

    struct UnreadableStore;
    impl SecretStore for UnreadableStore {
        fn get(&self, _: SecretKey) -> AppResult<Option<String>> {
            Err(AppError::Secret("credential store unavailable".into()))
        }
        fn set(&self, _: SecretKey, _: &str) -> AppResult<()> {
            Err(AppError::Secret("credential store unavailable".into()))
        }
        fn delete(&self, _: SecretKey) -> AppResult<()> {
            Err(AppError::Secret("credential store unavailable".into()))
        }
    }

    /// Fails every call until `ok` is set, then behaves like the memory store.
    struct FlakyStore {
        ok: std::sync::atomic::AtomicBool,
        inner: MemorySecretStore,
    }
    impl FlakyStore {
        fn check(&self) -> AppResult<()> {
            if self.ok.load(std::sync::atomic::Ordering::SeqCst) {
                Ok(())
            } else {
                Err(AppError::Secret("credential store unavailable".into()))
            }
        }
    }
    impl SecretStore for FlakyStore {
        fn get(&self, k: SecretKey) -> AppResult<Option<String>> {
            self.check()?;
            self.inner.get(k)
        }
        fn set(&self, k: SecretKey, v: &str) -> AppResult<()> {
            self.check()?;
            self.inner.set(k, v)
        }
        fn delete(&self, k: SecretKey) -> AppResult<()> {
            self.check()?;
            self.inner.delete(k)
        }
    }

    #[test]
    fn retry_unlock_opens_existing_data_once_credential_manager_is_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let store = Arc::new(FlakyStore {
            ok: true.into(),
            inner: MemorySecretStore::default(),
        });
        {
            let db = Db::open(&path, store.as_ref()).unwrap();
            let s = Settings {
                reminder_minutes: 7,
                ..Settings::default()
            };
            SettingsRepo(&db).save(&s).unwrap();
        }
        store.ok.store(false, std::sync::atomic::Ordering::SeqCst);
        let st = AppState::open(path.clone(), store.clone(), Arc::new(SystemClock));
        assert_eq!(st.startup_state(), locked(LockReason::KeyUnavailable));

        // Still unavailable: stays locked, data untouched.
        let before = std::fs::read(&path).unwrap();
        assert_eq!(st.retry_unlock(), locked(LockReason::KeyUnavailable));
        assert!(st.reset().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);

        // Back: retry opens the existing data without a reset.
        store.ok.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            st.retry_unlock(),
            StartupState {
                locked: false,
                reason: None
            }
        );
        assert_eq!(st.settings().unwrap().reminder_minutes, 7);
        assert!(st.calendar().is_ok());
    }

    #[test]
    fn retry_unlock_reports_a_new_reason() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let store = Arc::new(FlakyStore {
            ok: true.into(),
            inner: MemorySecretStore::default(),
        });
        drop(Db::open(&path, store.as_ref()).unwrap());
        store.inner.delete(SecretKey::DbKey).unwrap();
        store.ok.store(false, std::sync::atomic::Ordering::SeqCst);
        let st = AppState::open(path, store.clone(), Arc::new(SystemClock));
        store.ok.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(st.retry_unlock(), locked(LockReason::KeyMissing));
    }

    #[test]
    fn unreadable_credential_store_starts_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let state = AppState::open(path, Arc::new(UnreadableStore), Arc::new(SystemClock));
        assert_eq!(state.startup_state(), locked(LockReason::KeyUnavailable));
    }

    use crate::calendar::{CalendarSource, MeetingsView, SourceKind};
    use crate::clock::FixedClock;
    use crate::db::MeetingsRepo;
    use chrono::{Local, TimeZone, Utc};
    use std::sync::Mutex;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TOKEN: &str = include_str!("../tests/fixtures/auth/token.json");
    const PAGE2: &str = include_str!("../tests/fixtures/graph/calendarview_page2.json");
    const ME: &str = include_str!("../tests/fixtures/graph/me.json");

    fn noon_clock() -> Arc<FixedClock> {
        let noon = Local.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        Arc::new(FixedClock::new(noon.with_timezone(&Utc)))
    }

    /// Saves settings (and optionally a refresh token) the way a previous run would.
    fn prepare(
        path: &std::path::Path,
        secrets: &Arc<dyn SecretStore>,
        client: Option<&str>,
        token: bool,
    ) {
        let db = Db::open(path, secrets.as_ref()).unwrap();
        let s = Settings {
            ms_client_id: client.map(Into::into),
            ..Settings::default()
        };
        SettingsRepo(&db).save(&s).unwrap();
        if token {
            secrets
                .set(SecretKey::MsRefreshToken, "fake-refresh-token-1")
                .unwrap();
        }
    }

    fn open_kind(path: &std::path::Path, secrets: &Arc<dyn SecretStore>) -> (AppState, SourceKind) {
        let st = AppState::open(path.to_path_buf(), secrets.clone(), noon_clock());
        let kind = st.calendar().unwrap().view().unwrap().source;
        (st, kind)
    }

    #[test]
    fn startup_source_requires_client_id_and_refresh_token() {
        for (client, token, want) in [
            (None, false, SourceKind::Sample),
            (
                Some("00000000-0000-0000-0000-000000000000"),
                false,
                SourceKind::Sample,
            ),
            (None, true, SourceKind::Sample),
            (
                Some("00000000-0000-0000-0000-000000000000"),
                true,
                SourceKind::Microsoft,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("app.db");
            let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
            prepare(&path, &secrets, client, token);
            assert_eq!(open_kind(&path, &secrets).1, want, "{client:?} {token}");
        }
    }

    #[tokio::test]
    async fn startup_on_microsoft_keeps_cached_meetings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        prepare(
            &path,
            &secrets,
            Some("00000000-0000-0000-0000-000000000000"),
            true,
        );
        {
            let (st, _) = open_kind(&path, &secrets);
            let clock = noon_clock();
            let events = crate::calendar::fake::FakeCalendar::new(clock.clone())
                .list_events(st.calendar().unwrap().window())
                .await
                .unwrap();
            assert!(!events.is_empty());
            MeetingsRepo(&st.db().unwrap())
                .replace_range(
                    SourceKind::Microsoft,
                    st.calendar().unwrap().window(),
                    &events,
                    clock.now(),
                )
                .unwrap();
        }
        let (st, kind) = open_kind(&path, &secrets);
        assert_eq!(kind, SourceKind::Microsoft);
        assert!(!st.calendar().unwrap().view().unwrap().meetings.is_empty());
    }

    #[tokio::test]
    async fn sign_in_without_client_id_is_invalid_input() {
        let st = AppState::in_memory(Arc::new(MemorySecretStore::default()), noon_clock()).unwrap();
        let err = st.ms_sign_in(&NoopOpener).await.unwrap_err();
        assert_eq!(
            err,
            AppError::InvalidInput("Set a Microsoft client ID first".into())
        );
    }

    struct NoopOpener;
    impl UrlOpener for NoopOpener {
        fn open(&self, _: &str) -> AppResult<()> {
            Ok(())
        }
        fn scheme_registered(&self, _: &str) -> bool {
            false
        }
    }

    /// Plays the browser: follows the authorize URL's redirect with a code.
    struct BrowserOpener(Mutex<Vec<String>>);
    impl UrlOpener for BrowserOpener {
        fn open(&self, url: &str) -> AppResult<()> {
            self.0.lock().unwrap().push(url.to_string());
            let u = Url::parse(url).unwrap();
            let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
            let redirect = q["redirect_uri"].replace("localhost", "127.0.0.1");
            let target = format!("{redirect}/?code=fake-code-1&state={}", q["state"]);
            tokio::spawn(async move {
                let _ = reqwest::get(target).await;
            });
            Ok(())
        }
        fn scheme_registered(&self, _: &str) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn sign_in_switches_to_graph_and_sign_out_returns_to_sample() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/organizations/oauth2/v2.0/token"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(TOKEN, "application/json"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me/calendarView"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(PAGE2, "application/json"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(ME, "application/json"))
            .mount(&server)
            .await;
        let secrets = Arc::new(MemorySecretStore::default());
        let st = AppState::in_memory(secrets.clone(), noon_clock())
            .unwrap()
            .with_ms_endpoints(
                Url::parse(&server.uri()).unwrap(),
                Url::parse(&format!("{}/v1.0", server.uri())).unwrap(),
            );
        st.save_settings(Settings {
            ms_client_id: Some("00000000-0000-0000-0000-000000000000".into()),
            ..Settings::default()
        })
        .unwrap();

        let opener = BrowserOpener(Mutex::default());
        let view: MeetingsView = st.ms_sign_in(&opener).await.unwrap();
        let opened = opener.0.lock().unwrap().clone();
        assert!(
            opened[0].starts_with("http://127.0.0.1:")
                && opened[0].contains("/organizations/oauth2/v2.0/authorize")
        );
        assert_eq!(view.source, SourceKind::Microsoft);
        assert!(view.refresh_error.is_none(), "{:?}", view.refresh_error);
        assert_eq!(view.meetings.len(), 1);
        assert_eq!(view.user_first_name.as_deref(), Some("Dana"));
        assert_eq!(
            secrets.get(SecretKey::MsRefreshToken).unwrap().as_deref(),
            Some("fake-refresh-token-1")
        );

        let view = st.ms_sign_out().unwrap();
        assert_eq!(view.source, SourceKind::Sample);
        assert_eq!(secrets.get(SecretKey::MsRefreshToken).unwrap(), None);
        let ms = MeetingsRepo(&st.db().unwrap())
            .list(SourceKind::Microsoft, st.calendar().unwrap().window())
            .unwrap();
        assert!(ms.is_empty());
    }

    struct Recorder(Mutex<Vec<String>>);
    impl UrlOpener for Recorder {
        fn open(&self, url: &str) -> AppResult<()> {
            self.0.lock().unwrap().push(url.to_string());
            Ok(())
        }
        fn scheme_registered(&self, _: &str) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn join_unknown_id_not_found() {
        let st = AppState::in_memory(Arc::new(MemorySecretStore::default()), noon_clock()).unwrap();
        st.calendar().unwrap().refresh().await;
        assert!(matches!(
            st.join_meeting("nope"),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn pending_open_is_returned_once_and_last_wins() {
        let st = AppState::in_memory(Arc::new(MemorySecretStore::default()), noon_clock()).unwrap();
        assert_eq!(st.take_pending_open(), None);
        st.set_pending_open("a");
        st.set_pending_open("b");
        assert_eq!(st.take_pending_open(), Some("b".into()));
        assert_eq!(st.take_pending_open(), None);
    }

    #[tokio::test]
    async fn join_without_link_invalid() {
        let rec = Arc::new(Recorder(Mutex::default()));
        let st = AppState::in_memory(Arc::new(MemorySecretStore::default()), noon_clock())
            .unwrap()
            .with_opener(rec.clone());
        let view = st.calendar().unwrap().refresh().await;
        let m = view
            .meetings
            .iter()
            .find(|m| m.meeting.join_url.is_none())
            .expect("sample data has a meeting without a link");
        assert_eq!(
            st.join_meeting(&m.meeting.id).unwrap_err(),
            AppError::InvalidInput("This meeting has no Teams link".into())
        );
        assert!(rec.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn join_opens_link_of_known_meeting() {
        let rec = Arc::new(Recorder(Mutex::default()));
        let st = AppState::in_memory(Arc::new(MemorySecretStore::default()), noon_clock())
            .unwrap()
            .with_opener(rec.clone());
        let view = st.calendar().unwrap().refresh().await;
        let m = view
            .meetings
            .iter()
            .find(|m| m.meeting.join_url.is_some())
            .expect("sample data has a meeting with a link");
        assert_eq!(
            st.join_meeting(&m.meeting.id).unwrap(),
            crate::join::JoinedVia::Browser
        );
        assert_eq!(
            *rec.0.lock().unwrap(),
            [m.meeting.join_url.clone().unwrap()]
        );
    }

    #[test]
    fn join_locked_is_db_key_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        drop(Db::open(&path, secrets.as_ref()).unwrap());
        secrets.delete(SecretKey::DbKey).unwrap();
        let st = AppState::open(path, secrets, noon_clock());
        assert_eq!(st.join_meeting("x").unwrap_err(), AppError::DbKeyMissing);
    }

    fn model_of(st: &AppState) -> String {
        st.claude_model.read().unwrap().clone()
    }

    #[test]
    fn claude_model_follows_settings() {
        let st = AppState::in_memory(Arc::new(MemorySecretStore::default()), noon_clock()).unwrap();
        assert_eq!(model_of(&st), "claude-opus-5-5");
        st.save_settings(Settings {
            claude_model: "claude-test-2".into(),
            ..Settings::default()
        })
        .unwrap();
        assert_eq!(model_of(&st), "claude-test-2");
    }

    #[test]
    fn claude_model_initialised_from_stored_settings_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        {
            let db = Db::open(&path, secrets.as_ref()).unwrap();
            let s = Settings {
                claude_model: "claude-stored".into(),
                ..Settings::default()
            };
            SettingsRepo(&db).save(&s).unwrap();
        }
        let st = AppState::open(path.clone(), secrets.clone(), noon_clock());
        assert_eq!(model_of(&st), "claude-stored");
        drop(st);

        secrets.delete(SecretKey::DbKey).unwrap();
        let st = AppState::open(path, secrets, noon_clock());
        assert!(st.is_locked());
        *st.claude_model.write().unwrap() = "stale".into();
        st.reset().unwrap();
        assert_eq!(model_of(&st), "claude-opus-5-5");
    }

    #[test]
    fn changing_client_id_or_tenant_signs_out() {
        const A: &str = "00000000-0000-0000-0000-000000000000";
        const B: &str = "11111111-1111-1111-1111-111111111111";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        prepare(&path, &secrets, Some(A), true);
        let (st, kind) = open_kind(&path, &secrets);
        assert_eq!(kind, SourceKind::Microsoft);

        // Unrelated change keeps the session.
        let same = Settings {
            ms_client_id: Some(A.into()),
            reminder_minutes: 20,
            ..Settings::default()
        };
        st.save_settings(same.clone()).unwrap();
        assert_eq!(
            st.calendar().unwrap().view().unwrap().source,
            SourceKind::Microsoft
        );
        assert!(secrets.get(SecretKey::MsRefreshToken).unwrap().is_some());

        // Tenant change signs out.
        st.save_settings(Settings {
            ms_tenant: "contoso.com".into(),
            ..same.clone()
        })
        .unwrap();
        assert_eq!(
            st.calendar().unwrap().view().unwrap().source,
            SourceKind::Sample
        );
        assert_eq!(secrets.get(SecretKey::MsRefreshToken).unwrap(), None);

        // Client ID change signs out too.
        secrets
            .set(SecretKey::MsRefreshToken, "fake-refresh-token-1")
            .unwrap();
        st.save_settings(Settings {
            ms_client_id: Some(B.into()),
            ..same
        })
        .unwrap();
        assert_eq!(secrets.get(SecretKey::MsRefreshToken).unwrap(), None);
    }
}
