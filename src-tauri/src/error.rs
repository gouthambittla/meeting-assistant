use serde::{Serialize, Serializer, ser::SerializeStruct};

/// Application-wide error. Serializes as `{ "kind": "<camelCase>", "message": "<text>" }`.
/// Never put secret values in any message.
#[derive(Debug, Clone, PartialEq, thiserror::Error, specta::Type)]
pub enum AppError {
    #[error("{0}")]
    Secret(String),
    #[error("{0}")]
    Db(String),
    #[error("The database key is missing from Windows Credential Manager")]
    DbKeyMissing,
    #[error("{0}")]
    Calendar(String),
    #[error("{0}")]
    Auth(String),
    #[error("Sign-in is required")]
    AuthRequired,
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Io(String),
}

impl AppError {
    fn kind(&self) -> &'static str {
        match self {
            AppError::Secret(_) => "secret",
            AppError::Db(_) => "db",
            AppError::DbKeyMissing => "dbKeyMissing",
            AppError::Calendar(_) => "calendar",
            AppError::Auth(_) => "auth",
            AppError::AuthRequired => "authRequired",
            AppError::InvalidInput(_) => "invalidInput",
            AppError::NotFound(_) => "notFound",
            AppError::Io(_) => "io",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("AppError", 2)?;
        st.serialize_field("kind", self.kind())?;
        st.serialize_field("message", &self.to_string())?;
        st.end()
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn error_serializes_kind_and_message() {
        assert_eq!(
            serde_json::to_value(AppError::InvalidInput("x".into())).unwrap(),
            json!({"kind":"invalidInput","message":"x"})
        );
        let v = serde_json::to_value(AppError::DbKeyMissing).unwrap();
        assert_eq!(v["kind"], "dbKeyMissing");
        assert!(!v["message"].as_str().unwrap().is_empty());
    }
}
