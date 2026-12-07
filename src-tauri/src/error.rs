use crate::ai::AiError;
use serde::{Serialize, Serializer};
use specta::{
    Generics, Type, TypeCollection,
    datatype::{DataType, reference::Reference},
};

/// Application-wide error. Serializes as `{ "kind": "<camelCase>", "message": "<text>" }`.
/// Never put secret values in any message.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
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
    #[error("{0}")]
    Ai(AiError),
}

impl From<AiError> for AppError {
    fn from(e: AiError) -> Self {
        AppError::Ai(e)
    }
}

/// Wire kind of an error: the camelCase variant name.
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppErrorKind {
    Secret,
    Db,
    DbKeyMissing,
    Calendar,
    Auth,
    AuthRequired,
    InvalidInput,
    NotFound,
    Io,
    Ai,
}

/// Wire shape of `AppError`; this is what specta exports as `AppError`.
#[derive(Serialize, Type)]
#[specta(rename = "AppError")]
struct AppErrorWire {
    kind: AppErrorKind,
    message: String,
}

impl AppError {
    fn kind(&self) -> AppErrorKind {
        match self {
            AppError::Secret(_) => AppErrorKind::Secret,
            AppError::Db(_) => AppErrorKind::Db,
            AppError::DbKeyMissing => AppErrorKind::DbKeyMissing,
            AppError::Calendar(_) => AppErrorKind::Calendar,
            AppError::Auth(_) => AppErrorKind::Auth,
            AppError::AuthRequired => AppErrorKind::AuthRequired,
            AppError::InvalidInput(_) => AppErrorKind::InvalidInput,
            AppError::NotFound(_) => AppErrorKind::NotFound,
            AppError::Io(_) => AppErrorKind::Io,
            AppError::Ai(_) => AppErrorKind::Ai,
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        AppErrorWire {
            kind: self.kind(),
            message: self.to_string(),
        }
        .serialize(s)
    }
}

// The exported type is the wire shape, not the enum's default shape.
impl Type for AppError {
    fn inline(types: &mut TypeCollection, generics: Generics) -> DataType {
        AppErrorWire::inline(types, generics)
    }
    fn reference(types: &mut TypeCollection, generics: &[DataType]) -> Reference {
        AppErrorWire::reference(types, generics)
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn all() -> Vec<(AppError, &'static str)> {
        vec![
            (AppError::Secret("m".into()), "secret"),
            (AppError::Db("m".into()), "db"),
            (AppError::DbKeyMissing, "dbKeyMissing"),
            (AppError::Calendar("m".into()), "calendar"),
            (AppError::Auth("m".into()), "auth"),
            (AppError::AuthRequired, "authRequired"),
            (AppError::InvalidInput("m".into()), "invalidInput"),
            (AppError::NotFound("m".into()), "notFound"),
            (AppError::Io("m".into()), "io"),
            (AppError::Ai(AiError::Overloaded), "ai"),
        ]
    }

    #[test]
    fn error_serializes_kind_and_message() {
        assert_eq!(
            serde_json::to_value(AppError::InvalidInput("x".into())).unwrap(),
            json!({"kind":"invalidInput","message":"x"})
        );
        for (e, kind) in all() {
            let v = serde_json::to_value(&e).unwrap();
            assert_eq!(v["kind"], kind);
            assert!(!v["message"].as_str().unwrap().is_empty());
        }
    }

    #[test]
    fn exported_type_matches_wire_shape() {
        let conf = specta_typescript::Typescript::default();
        let shape = specta_typescript::inline::<AppError>(&conf).unwrap();
        assert!(shape.contains("kind: AppErrorKind"), "{shape}");
        assert!(shape.contains("message: string"), "{shape}");
        assert!(!shape.contains("Secret:"), "{shape}");

        let mut types = specta::TypeCollection::default();
        types.register::<AppErrorKind>();
        let kinds = conf.export(&types).unwrap();
        for (_, kind) in all() {
            assert!(
                kinds.contains(&format!("\"{kind}\"")),
                "missing {kind}: {kinds}"
            );
        }
    }
}
