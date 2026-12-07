use super::types::{
    AiError, Capabilities, CompletionRequest, CompletionResponse, ContentBlock, ProviderHealth,
};
use async_trait::async_trait;
use futures::stream::BoxStream;

/// One item of a streamed completion.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    Block(ContentBlock),
    Done(CompletionResponse),
}

/// The only interface the app uses to reach a model.
#[async_trait]
pub trait AiProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, AiError>;
    async fn stream(
        &self,
        req: CompletionRequest,
    ) -> Result<BoxStream<'static, Result<StreamEvent, AiError>>, AiError>;
    async fn check(&self) -> Result<ProviderHealth, AiError>;
}
