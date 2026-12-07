use super::{loopback, pkce};
use crate::clock::Clock;
use crate::error::{AppError, AppResult};
use crate::join::UrlOpener;
use crate::secrets::{SecretKey, SecretStore};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

pub const SCOPES: &str = "offline_access openid profile User.Read Calendars.Read";

/// Refresh the access token when less than this is left.
const EXPIRY_MARGIN: Duration = Duration::seconds(60);

#[derive(Clone)]
pub struct MsAuthConfig {
    pub client_id: String,
    pub tenant: String,
    /// `https://login.microsoftonline.com` (injectable for tests).
    pub authority_base: Url,
}

impl MsAuthConfig {
    fn endpoint(&self, last: &str) -> AppResult<Url> {
        let mut u = self.authority_base.clone();
        u.path_segments_mut()
            .map_err(|_| AppError::Auth("invalid authority URL".into()))?
            .pop_if_empty()
            .push(&self.tenant)
            .extend(["oauth2", "v2.0", last]);
        Ok(u)
    }
}

#[derive(Clone)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: DateTime<Utc>,
}

impl std::fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSet")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

pub fn authorize_url(cfg: &MsAuthConfig, redirect_uri: &str, challenge: &str, state: &str) -> Url {
    let mut u = cfg
        .endpoint("authorize")
        .unwrap_or_else(|_| cfg.authority_base.clone());
    u.query_pairs_mut()
        .append_pair("client_id", &cfg.client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_mode", "query")
        .append_pair("scope", SCOPES)
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("prompt", "select_account");
    u
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
}

#[derive(Deserialize)]
struct TokenError {
    error: Option<String>,
    error_description: Option<String>,
}

pub struct MsAuth {
    cfg: MsAuthConfig,
    secrets: Arc<dyn SecretStore>,
    http: reqwest::Client,
    clock: Arc<dyn Clock>,
    /// The access token lives in memory only.
    cached: Mutex<Option<TokenSet>>,
    /// Bumped by `sign_out`. A token request that started under an older
    /// generation must not store its result.
    generation: AtomicU64,
    /// Serializes refreshes so concurrent callers share one token request.
    refresh_lock: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for MsAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MsAuth").finish_non_exhaustive()
    }
}

fn lock_err() -> AppError {
    AppError::Auth("auth state lock poisoned".into())
}

impl MsAuth {
    pub fn new(
        cfg: MsAuthConfig,
        secrets: Arc<dyn SecretStore>,
        http: reqwest::Client,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            cfg,
            secrets,
            http,
            clock,
            cached: Mutex::new(None),
            generation: AtomicU64::new(0),
            refresh_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Interactive sign-in in the system browser (code + PKCE, loopback redirect).
    pub async fn sign_in(&self, opener: &dyn UrlOpener) -> AppResult<()> {
        let pair = pkce::new_pair();
        let state = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 16]>());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|_| AppError::Io("Could not start the local sign-in listener".into()))?;
        let port = listener
            .local_addr()
            .map_err(|_| AppError::Io("Could not start the local sign-in listener".into()))?
            .port();
        let redirect_uri = format!("http://localhost:{port}");
        let url = authorize_url(&self.cfg, &redirect_uri, &pair.challenge, &state);
        opener.open(url.as_str())?;
        let code = loopback::wait_for_code(listener, &state, loopback::SIGN_IN_TIMEOUT).await?;
        self.exchange_code(&code, &redirect_uri, &pair.verifier)
            .await
    }

    /// A valid access token, refreshing it when under a minute is left.
    pub async fn access_token(&self) -> AppResult<String> {
        if let Some(t) = self.fresh_cached()? {
            return Ok(t);
        }
        let _guard = self.refresh_lock.lock().await;
        // Another caller may have refreshed while we waited.
        if let Some(t) = self.fresh_cached()? {
            return Ok(t);
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let refresh = self
            .secrets
            .get(SecretKey::MsRefreshToken)?
            .ok_or(AppError::AuthRequired)?;
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("client_id", self.cfg.client_id.as_str()),
            ("scope", SCOPES),
        ];
        match self.token_request(&form).await {
            Ok(ts) => {
                let access = ts.access_token.clone();
                self.store(ts, generation)?;
                Ok(access)
            }
            Err(TokenFailure::InvalidGrant(_)) => {
                // Only drop the token if nobody signed out or in meanwhile.
                if self.generation.load(Ordering::SeqCst) == generation {
                    self.sign_out()?;
                }
                Err(AppError::AuthRequired)
            }
            // Offline, throttled or a server error: keep the refresh token.
            Err(e) => Err(e.into_app_error()),
        }
    }

    /// Forgets the session: deletes the refresh token and the cached access token.
    pub fn sign_out(&self) -> AppResult<()> {
        let mut cached = self.cached.lock().map_err(|_| lock_err())?;
        self.generation.fetch_add(1, Ordering::SeqCst);
        *cached = None;
        self.secrets.delete(SecretKey::MsRefreshToken)
    }

    /// Whether a refresh token is stored.
    pub fn is_signed_in(&self) -> bool {
        matches!(self.secrets.get(SecretKey::MsRefreshToken), Ok(Some(_)))
    }

    /// Drops the in-memory access token so the next call refreshes (after a 401).
    pub(crate) fn invalidate_access_token(&self) {
        if let Ok(mut c) = self.cached.lock() {
            *c = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn seed_access_token(&self, t: &str) {
        *self.cached.lock().unwrap() = Some(TokenSet {
            access_token: t.into(),
            refresh_token: None,
            expires_at: self.clock.now() + Duration::hours(1),
        });
    }

    fn fresh_cached(&self) -> AppResult<Option<String>> {
        let c = self.cached.lock().map_err(|_| lock_err())?;
        Ok(c.as_ref()
            .filter(|t| t.expires_at - self.clock.now() > EXPIRY_MARGIN)
            .map(|t| t.access_token.clone()))
    }

    /// Caches the access token and persists a rotated refresh token, unless
    /// the session was signed out since `generation` was read.
    fn store(&self, ts: TokenSet, generation: u64) -> AppResult<()> {
        // Same lock as `sign_out`, so the check and the write are atomic.
        let mut cached = self.cached.lock().map_err(|_| lock_err())?;
        if self.generation.load(Ordering::SeqCst) != generation {
            return Err(AppError::AuthRequired);
        }
        if let Some(r) = &ts.refresh_token {
            self.secrets.set(SecretKey::MsRefreshToken, r)?;
        }
        *cached = Some(ts);
        Ok(())
    }

    async fn exchange_code(&self, code: &str, redirect_uri: &str, verifier: &str) -> AppResult<()> {
        let generation = self.generation.load(Ordering::SeqCst);
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
            ("client_id", self.cfg.client_id.as_str()),
            ("scope", SCOPES),
        ];
        let ts = self
            .token_request(&form)
            .await
            .map_err(|e| e.into_app_error())?;
        if ts.refresh_token.is_none() {
            return Err(AppError::Auth(
                "Microsoft did not return a refresh token".into(),
            ));
        }
        self.store(ts, generation)
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenSet, TokenFailure> {
        let url = self.cfg.endpoint("token").map_err(TokenFailure::Other)?;
        let resp = self
            .http
            .post(url)
            .form(form)
            .send()
            .await
            .map_err(|_| TokenFailure::Network)?;
        let status = resp.status();
        if status.is_success() {
            let body: TokenResponse = resp.json().await.map_err(|_| {
                TokenFailure::Other(AppError::Auth("Unreadable token response".into()))
            })?;
            return Ok(TokenSet {
                access_token: body.access_token,
                refresh_token: body.refresh_token,
                expires_at: self.clock.now() + Duration::seconds(body.expires_in.clamp(0, 86_400)),
            });
        }
        let err: Option<TokenError> = resp.json().await.ok();
        let code = err
            .as_ref()
            .and_then(|e| e.error.clone())
            .unwrap_or_default();
        let desc = err
            .and_then(|e| e.error_description)
            .unwrap_or_else(|| format!("Microsoft sign-in failed ({status})"));
        if code == "invalid_grant" {
            Err(TokenFailure::InvalidGrant(desc))
        } else if status.is_server_error() || status.as_u16() == 429 {
            Err(TokenFailure::Unavailable(status.as_u16()))
        } else {
            Err(TokenFailure::Other(AppError::Auth(desc)))
        }
    }
}

enum TokenFailure {
    Network,
    Unavailable(u16),
    InvalidGrant(String),
    Other(AppError),
}

impl TokenFailure {
    fn into_app_error(self) -> AppError {
        match self {
            TokenFailure::Network => {
                AppError::Calendar("Could not reach Microsoft sign-in (offline?)".into())
            }
            TokenFailure::Unavailable(s) => {
                AppError::Calendar(format!("Microsoft sign-in is unavailable ({s})"))
            }
            TokenFailure::InvalidGrant(d) => AppError::Auth(d),
            TokenFailure::Other(e) => e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::secrets::{MemorySecretStore, SecretKey};
    use chrono::{Duration, TimeZone};
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TOKEN: &str = include_str!("../../tests/fixtures/auth/token.json");
    const TOKEN_REFRESH: &str = include_str!("../../tests/fixtures/auth/token_refresh.json");
    const INVALID_GRANT: &str = include_str!("../../tests/fixtures/auth/token_invalid_grant.json");
    const TOKEN_PATH: &str = "/organizations/oauth2/v2.0/token";

    fn json(body: &str, status: u16) -> ResponseTemplate {
        ResponseTemplate::new(status).set_body_raw(body.to_string(), "application/json")
    }

    fn cfg(authority: &str) -> MsAuthConfig {
        MsAuthConfig {
            client_id: "client-1".into(),
            tenant: "organizations".into(),
            authority_base: Url::parse(authority).unwrap(),
        }
    }

    fn make(authority: &str) -> (MsAuth, Arc<MemorySecretStore>, Arc<FixedClock>) {
        let secrets = Arc::new(MemorySecretStore::default());
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap(),
        ));
        let auth = MsAuth::new(
            cfg(authority),
            secrets.clone(),
            reqwest::Client::new(),
            clock.clone(),
        );
        (auth, secrets, clock)
    }

    #[test]
    fn authorize_url_has_required_params() {
        let u = authorize_url(
            &cfg("https://login.microsoftonline.com"),
            "http://localhost:5555",
            "chal",
            "st",
        );
        assert_eq!(u.host_str(), Some("login.microsoftonline.com"));
        assert_eq!(u.path(), "/organizations/oauth2/v2.0/authorize");
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], "chal");
        assert_eq!(q["scope"], SCOPES);
        assert_eq!(q["redirect_uri"], "http://localhost:5555");
        assert_eq!(q["state"], "st");
        assert_eq!(q["client_id"], "client-1");
    }

    #[test]
    fn token_set_debug_redacts_tokens() {
        let t = TokenSet {
            access_token: "fake-access-token-1".into(),
            refresh_token: Some("fake-refresh-token-1".into()),
            expires_at: Utc::now(),
        };
        let s = format!("{t:?}");
        assert!(
            !s.contains("fake-access") && !s.contains("fake-refresh"),
            "{s}"
        );
        let (auth, _, _) = make("http://127.0.0.1:1");
        assert!(!format!("{auth:?}").contains("client-1-secret"));
    }

    #[tokio::test]
    async fn exchange_saves_refresh_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("code_verifier=ver1"))
            .respond_with(json(TOKEN, 200))
            .expect(1)
            .mount(&server)
            .await;
        let (auth, secrets, _) = make(&server.uri());
        assert!(!auth.is_signed_in());
        auth.exchange_code("code1", "http://localhost:1", "ver1")
            .await
            .unwrap();
        assert_eq!(
            secrets.get(SecretKey::MsRefreshToken).unwrap().as_deref(),
            Some("fake-refresh-token-1")
        );
        assert!(auth.is_signed_in());
        // Cached: no second token call (the mock expects exactly one).
        assert_eq!(auth.access_token().await.unwrap(), "fake-access-token-1");
    }

    #[tokio::test]
    async fn access_token_refreshes_when_expiring() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains("grant_type=authorization_code"))
            .respond_with(json(TOKEN, 200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .and(body_string_contains("grant_type=refresh_token"))
            .and(body_string_contains("refresh_token=fake-refresh-token-1"))
            .respond_with(json(TOKEN_REFRESH, 200))
            .expect(1)
            .mount(&server)
            .await;
        let (auth, secrets, clock) = make(&server.uri());
        auth.exchange_code("c", "http://localhost:1", "v")
            .await
            .unwrap();
        clock.advance(Duration::seconds(3600 - 30));
        assert_eq!(auth.access_token().await.unwrap(), "fake-access-token-2");
        assert_eq!(
            secrets.get(SecretKey::MsRefreshToken).unwrap().as_deref(),
            Some("fake-refresh-token-2")
        );
        // Fresh again: still one refresh call.
        assert_eq!(auth.access_token().await.unwrap(), "fake-access-token-2");
    }

    #[tokio::test]
    async fn invalid_grant_signs_out() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(json(INVALID_GRANT, 400))
            .mount(&server)
            .await;
        let (auth, secrets, _) = make(&server.uri());
        secrets
            .set(SecretKey::MsRefreshToken, "fake-refresh-token-1")
            .unwrap();
        assert_eq!(auth.access_token().await, Err(AppError::AuthRequired));
        assert_eq!(secrets.get(SecretKey::MsRefreshToken).unwrap(), None);
        assert!(!auth.is_signed_in());
    }

    #[tokio::test]
    async fn network_failure_keeps_refresh_token() {
        // A port nothing listens on.
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let (auth, secrets, _) = make(&format!("http://127.0.0.1:{port}"));
        secrets
            .set(SecretKey::MsRefreshToken, "fake-refresh-token-1")
            .unwrap();
        assert!(matches!(
            auth.access_token().await,
            Err(AppError::Calendar(_))
        ));
        assert_eq!(
            secrets.get(SecretKey::MsRefreshToken).unwrap().as_deref(),
            Some("fake-refresh-token-1")
        );
    }

    #[tokio::test]
    async fn missing_refresh_token_is_auth_required() {
        let (auth, _, _) = make("http://127.0.0.1:1");
        assert_eq!(auth.access_token().await, Err(AppError::AuthRequired));
    }

    #[tokio::test]
    async fn sign_out_deletes_token_and_cache() {
        let (auth, secrets, _) = make("http://127.0.0.1:1");
        secrets
            .set(SecretKey::MsRefreshToken, "fake-refresh-token-1")
            .unwrap();
        auth.seed_access_token("fake-access-token-1");
        auth.sign_out().unwrap();
        assert_eq!(secrets.get(SecretKey::MsRefreshToken).unwrap(), None);
        assert_eq!(auth.access_token().await, Err(AppError::AuthRequired));
    }

    #[tokio::test]
    async fn sign_out_during_inflight_refresh_does_not_resurrect_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(json(TOKEN_REFRESH, 200).set_delay(std::time::Duration::from_millis(600)))
            .mount(&server)
            .await;
        let (auth, secrets, _) = make(&server.uri());
        let auth = Arc::new(auth);
        secrets
            .set(SecretKey::MsRefreshToken, "fake-refresh-token-1")
            .unwrap();
        let a = auth.clone();
        let inflight = tokio::spawn(async move { a.access_token().await });
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        auth.sign_out().unwrap();
        assert_eq!(inflight.await.unwrap(), Err(AppError::AuthRequired));
        assert_eq!(secrets.get(SecretKey::MsRefreshToken).unwrap(), None);
        assert_eq!(auth.access_token().await, Err(AppError::AuthRequired));
    }

    #[tokio::test]
    async fn hostile_expires_in_is_clamped_not_a_panic() {
        let server = MockServer::start().await;
        let body = TOKEN.replace("\"expires_in\":3600", "\"expires_in\":9223372036854775807");
        Mock::given(method("POST"))
            .and(path(TOKEN_PATH))
            .respond_with(json(&body, 200))
            .mount(&server)
            .await;
        let (auth, _, _) = make(&server.uri());
        auth.exchange_code("c", "http://localhost:1", "v")
            .await
            .unwrap();
        assert_eq!(auth.access_token().await.unwrap(), "fake-access-token-1");
    }
}
