pub mod fake;
pub mod graph;
pub mod model;
pub mod service;

use crate::error::AppResult;
use async_trait::async_trait;
pub use model::{Meeting, ResponseStatus, SourceKind, TimeRange};
pub use service::{CalendarService, MeetingsView};

#[async_trait]
pub trait CalendarSource: Send + Sync {
    fn kind(&self) -> SourceKind;
    async fn list_events(&self, range: TimeRange) -> AppResult<Vec<Meeting>>;
    async fn user_first_name(&self) -> AppResult<Option<String>>;
}
