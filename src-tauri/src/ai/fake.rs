use super::provider::{AiProvider, StreamEvent};
use super::types::{AiError, Capabilities, CompletionRequest, CompletionResponse, ProviderHealth};
use async_trait::async_trait;
use futures::stream::BoxStream;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Test provider: replies with queued results in order and records requests.
#[derive(Default)]
pub struct FakeProvider {
    queue: Mutex<VecDeque<Result<CompletionResponse, AiError>>>,
    seen: Mutex<Vec<CompletionRequest>>,
}

impl FakeProvider {
    pub fn push(&self, r: Result<CompletionResponse, AiError>) {
        self.queue.lock().unwrap().push_back(r);
    }

    pub fn requests(&self) -> Vec<CompletionRequest> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait]
impl AiProvider for FakeProvider {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            tool_use: true,
            streaming: false,
            max_context_tokens: 100_000,
        }
    }

    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, AiError> {
        self.seen.lock().unwrap().push(req);
        self.queue
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(AiError::Server("no queued response".into())))
    }

    async fn stream(
        &self,
        _req: CompletionRequest,
    ) -> Result<BoxStream<'static, Result<StreamEvent, AiError>>, AiError> {
        Err(AiError::NotImplemented)
    }

    async fn check(&self) -> Result<ProviderHealth, AiError> {
        Ok(ProviderHealth {
            ok: true,
            model: "fake".into(),
            message: "Fake provider".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::{ContentBlock, StopReason, Usage};

    #[tokio::test]
    async fn returns_queued_results_in_order() {
        let f = FakeProvider::default();
        f.push(Ok(CompletionResponse {
            content: vec![ContentBlock::Text { text: "hi".into() }],
            stop_reason: StopReason::EndTurn,
            usage: Usage::default(),
            model: "m".into(),
        }));
        f.push(Err(AiError::Overloaded));
        let req = CompletionRequest {
            system: None,
            messages: vec![],
            tools: vec![],
            max_tokens: 8,
            effort: None,
        };
        assert!(f.complete(req.clone()).await.is_ok());
        assert_eq!(f.complete(req).await.unwrap_err(), AiError::Overloaded);
        assert_eq!(f.requests().len(), 2);
    }
}
