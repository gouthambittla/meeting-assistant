pub mod loopback;
pub mod microsoft;
pub mod pkce;

pub use microsoft::{MsAuth, MsAuthConfig, SCOPES, TokenSet, authorize_url};
