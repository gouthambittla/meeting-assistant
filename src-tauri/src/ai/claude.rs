//! Claude adapter: maps the neutral types to the Messages API over raw HTTPS.
//! The only file that knows the Anthropic endpoint.

use super::provider::{AiProvider, StreamEvent};
use super::types::*;
use crate::secrets::{SecretKey, SecretStore};
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use std::sync::{Arc, RwLock};
use url::Url;

const API_VERSION: &str = "2026-10-21";
const PROVIDER: &str = "claude";
const MAX_ERROR_CHARS: usize = 300;

pub struct ClaudeProvider {
    secrets: Arc<dyn SecretStore>,
    http: reqwest::Client,
    base_url: Url,
    model: Arc<RwLock<String>>,
}

// Hand-written so nothing secret can ever be printed.
impl std::fmt::Debug for ClaudeProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeProvider")
            .field("base_url", &self.base_url.as_str())
            .field("api_key", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl ClaudeProvider {
    pub fn new(
        secrets: Arc<dyn SecretStore>,
        http: reqwest::Client,
        base_url: Url,
        model: Arc<RwLock<String>>,
    ) -> Self {
        Self {
            secrets,
            http,
            base_url,
            model,
        }
    }

    /// The production endpoint.
    pub fn default_base_url() -> Url {
        Url::parse("https://api.anthropic.com").expect("static URL")
    }

    fn model(&self) -> String {
        self.model.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn block_to_claude(b: &ContentBlock) -> Value {
    match b {
        ContentBlock::Text { text } => json!({"type": "text", "text": text}),
        ContentBlock::ToolUse { id, name, input } => {
            json!({"type": "tool_use", "id": id, "name": name, "input": input})
        }
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => json!({
            "type": "tool_result",
            "tool_use_id": tool_use_id,
            "content": content,
            "is_error": is_error,
        }),
        // Provider blocks go back exactly as they arrived.
        ContentBlock::Opaque { raw, .. } => raw.clone(),
    }
}

/// Neutral request to Claude JSON. Never adds `temperature`, `top_p` or `top_k`.
fn request_body(model: &str, req: &CompletionRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": m.content.iter().map(block_to_claude).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut body = json!({
        "model": model,
        "max_tokens": req.max_tokens,
        "messages": messages,
    });
    if let Some(system) = &req.system {
        body["system"] = json!(system);
    }
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                })
            })
            .collect::<Vec<_>>()
            .into();
    }
    if let Some(effort) = req.effort {
        body["output_config"] = json!({"effort": effort.as_str()});
    }
    body
}

fn block_from_claude(b: &Value) -> ContentBlock {
    let str_of = |k: &str| b.get(k).and_then(Value::as_str).map(str::to_string);
    match b.get("type").and_then(Value::as_str) {
        Some("text") => {
            if let Some(text) = str_of("text") {
                return ContentBlock::Text { text };
            }
        }
        Some("tool_use") => {
            if let (Some(id), Some(name)) = (str_of("id"), str_of("name")) {
                return ContentBlock::ToolUse {
                    id,
                    name,
                    input: b.get("input").cloned().unwrap_or(Value::Null),
                };
            }
        }
        _ => {}
    }
    ContentBlock::Opaque {
        provider: PROVIDER.into(),
        raw: b.clone(),
    }
}

fn parse_response(body: &Value) -> Result<CompletionResponse, AiError> {
    let blocks = body
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::Server("unexpected response shape".into()))?;
    let stop_reason = match body.get("stop_reason").and_then(Value::as_str) {
        Some("end_turn") => StopReason::EndTurn,
        Some("tool_use") => StopReason::ToolUse,
        Some("max_tokens") => StopReason::MaxTokens,
        Some("refusal") => StopReason::Refusal,
        Some(other) => StopReason::Other(other.to_string()),
        None => StopReason::Other("unknown".into()),
    };
    let tokens = |k: &str| {
        body.pointer(&format!("/usage/{k}"))
            .and_then(Value::as_u64)
            .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    };
    Ok(CompletionResponse {
        content: blocks.iter().map(block_from_claude).collect(),
        stop_reason,
        usage: Usage {
            input_tokens: tokens("input_tokens"),
            output_tokens: tokens("output_tokens"),
        },
        model: body
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

/// The API's own `error.message`, capped; never anything else from the exchange.
fn api_error_message(body: &str) -> String {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "bad request".into());
    msg.chars().take(MAX_ERROR_CHARS).collect()
}

/// Fixed text only: a reqwest error's Display can include the URL.
fn network_error(e: &reqwest::Error) -> AiError {
    let what = if e.is_timeout() {
        "the request timed out"
    } else if e.is_connect() {
        "could not connect"
    } else {
        "the request failed"
    };
    AiError::Network(what.into())
}

impl ClaudeProvider {
    fn api_key(&self) -> Result<reqwest::header::HeaderValue, AiError> {
        let key = self
            .secrets
            .get(SecretKey::AnthropicApiKey)
            .map_err(|_| AiError::Server("the credential store is unavailable".into()))?
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .ok_or(AiError::MissingApiKey)?;
        let mut value =
            reqwest::header::HeaderValue::from_str(&key).map_err(|_| AiError::InvalidApiKey)?;
        value.set_sensitive(true);
        Ok(value)
    }
}

#[async_trait]
impl AiProvider for ClaudeProvider {
    fn id(&self) -> &'static str {
        PROVIDER
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            tool_use: true,
            streaming: false,
            max_context_tokens: 1_000_000,
        }
    }

    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, AiError> {
        let key = self.api_key()?;
        let body = serde_json::to_vec(&request_body(&self.model(), &req))
            .map_err(|_| AiError::BadRequest("could not encode the request".into()))?;
        let url = self
            .base_url
            .join("v1/messages")
            .map_err(|_| AiError::Network("invalid endpoint".into()))?;
        let resp = self
            .http
            .post(url)
            .header("x-api-key", key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| network_error(&e))?;

        let status = resp.status();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let text = resp.text().await.map_err(|e| network_error(&e))?;
        match status.as_u16() {
            200..=299 => {
                let json: Value = serde_json::from_str(&text)
                    .map_err(|_| AiError::Server("unexpected response".into()))?;
                parse_response(&json)
            }
            401 | 403 => Err(AiError::InvalidApiKey),
            429 => Err(AiError::RateLimited {
                retry_after_secs: retry_after,
            }),
            529 => Err(AiError::Overloaded),
            400..=499 => Err(AiError::BadRequest(api_error_message(&text))),
            code => Err(AiError::Server(format!("HTTP {code}"))),
        }
    }

    async fn stream(
        &self,
        _req: CompletionRequest,
    ) -> Result<BoxStream<'static, Result<StreamEvent, AiError>>, AiError> {
        Err(AiError::NotImplemented)
    }

    async fn check(&self) -> Result<ProviderHealth, AiError> {
        let resp = self
            .complete(CompletionRequest {
                system: None,
                messages: vec![Message {
                    role: Role::User,
                    content: vec![ContentBlock::Text {
                        text: "Reply with OK.".into(),
                    }],
                }],
                tools: vec![],
                max_tokens: 64,
                effort: Some(Effort::Low),
            })
            .await?;
        Ok(ProviderHealth {
            ok: true,
            model: if resp.model.is_empty() {
                self.model()
            } else {
                resp.model
            },
            message: "Claude replied".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecretStore;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TEXT: &str = include_str!("../../tests/fixtures/claude/text.json");
    const TOOL_USE: &str = include_str!("../../tests/fixtures/claude/tool_use.json");
    const REFUSAL: &str = include_str!("../../tests/fixtures/claude/refusal.json");
    const THINKING: &str = include_str!("../../tests/fixtures/claude/thinking_then_text.json");
    const E401: &str = include_str!("../../tests/fixtures/claude/error_401.json");
    const E429: &str = include_str!("../../tests/fixtures/claude/error_429.json");
    const E529: &str = include_str!("../../tests/fixtures/claude/error_529.json");
    const E400: &str = include_str!("../../tests/fixtures/claude/error_400.json");

    const KEY: &str = "sk-ant-test-0000";

    fn req() -> CompletionRequest {
        CompletionRequest {
            system: Some("Be brief.".into()),
            messages: vec![Message {
                role: Role::User,
                content: vec![ContentBlock::Text { text: "Hi".into() }],
            }],
            tools: vec![ToolDef {
                name: "get_weather".into(),
                description: "Weather for a city".into(),
                input_schema: json!({"type":"object","properties":{"city":{"type":"string"}}}),
                side_effect: SideEffect::ExternalWrite,
            }],
            max_tokens: 256,
            effort: Some(Effort::Low),
        }
    }

    fn plain_req() -> CompletionRequest {
        CompletionRequest {
            system: None,
            messages: vec![],
            tools: vec![],
            max_tokens: 8,
            effort: None,
        }
    }

    struct Rig {
        server: MockServer,
        model: Arc<RwLock<String>>,
        provider: ClaudeProvider,
    }

    async fn rig(with_key: bool) -> Rig {
        let server = MockServer::start().await;
        let secrets = Arc::new(MemorySecretStore::default());
        if with_key {
            secrets.set(SecretKey::AnthropicApiKey, KEY).unwrap();
        }
        let model = Arc::new(RwLock::new("claude-opus-5-5".to_string()));
        let provider = ClaudeProvider::new(
            secrets,
            reqwest::Client::new(),
            Url::parse(&server.uri()).unwrap(),
            model.clone(),
        );
        Rig {
            server,
            model,
            provider,
        }
    }

    async fn reply(r: &Rig, status: u16, body: &str) {
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(status).set_body_raw(body, "application/json"))
            .mount(&r.server)
            .await;
    }

    #[test]
    fn request_json_shape() {
        let v = request_body("claude-opus-5-5", &req());
        assert_eq!(v["model"], "claude-opus-5-5");
        assert_eq!(v["max_tokens"], 256);
        assert_eq!(v["system"], "Be brief.");
        assert_eq!(v["messages"][0]["role"], "user");
        assert_eq!(v["messages"][0]["content"][0]["type"], "text");
        assert_eq!(v["messages"][0]["content"][0]["text"], "Hi");
        assert_eq!(v["output_config"]["effort"], "low");
        let tool = v["tools"][0].as_object().unwrap();
        assert_eq!(tool["name"], "get_weather");
        assert!(tool.contains_key("input_schema"));
        assert!(!tool.contains_key("side_effect"));
        for k in ["temperature", "top_p", "top_k"] {
            assert!(v.get(k).is_none(), "{k} must not be sent");
        }
        let bare = request_body("m", &plain_req());
        for k in ["system", "tools", "output_config"] {
            assert!(bare.get(k).is_none(), "{k} should be omitted");
        }
    }

    #[test]
    fn tool_result_serializes_claude_shape() {
        let mut r = plain_req();
        r.messages.push(Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: "toolu_1".into(),
                content: "sunny".into(),
                is_error: false,
            }],
        });
        let v = request_body("m", &r);
        let b = &v["messages"][0]["content"][0];
        assert_eq!(b["type"], "tool_result");
        assert_eq!(b["tool_use_id"], "toolu_1");
        assert_eq!(b["content"], "sunny");
        assert_eq!(b["is_error"], false);
    }

    #[test]
    fn opaque_block_roundtrips_raw() {
        let body: Value = serde_json::from_str(THINKING).unwrap();
        let resp = parse_response(&body).unwrap();
        let mut r = plain_req();
        r.messages.push(Message {
            role: Role::Assistant,
            content: resp.content,
        });
        let sent = request_body("m", &r);
        assert_eq!(sent["messages"][0]["content"][0], body["content"][0]);
    }

    #[test]
    fn debug_never_prints_key() {
        let p = ClaudeProvider::new(
            Arc::new(MemorySecretStore::default()),
            reqwest::Client::new(),
            ClaudeProvider::default_base_url(),
            Arc::new(RwLock::new("m".into())),
        );
        let s = format!("{p:?}");
        assert!(s.contains("redacted") && !s.contains(KEY));
    }

    #[tokio::test]
    async fn sends_required_headers() {
        let r = rig(true).await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .and(header("x-api-key", KEY))
            .and(header("anthropic-version", "2026-10-21"))
            .and(header("content-type", "application/json"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(TEXT, "application/json"))
            .expect(1)
            .mount(&r.server)
            .await;
        r.provider.complete(req()).await.unwrap();
    }

    #[tokio::test]
    async fn parses_text_reply() {
        let r = rig(true).await;
        reply(&r, 200, TEXT).await;
        let resp = r.provider.complete(req()).await.unwrap();
        assert_eq!(resp.content, vec![ContentBlock::Text { text: "OK".into() }]);
        assert_eq!(resp.stop_reason, StopReason::EndTurn);
        assert_eq!(
            resp.usage,
            Usage {
                input_tokens: 12,
                output_tokens: 3
            }
        );
        assert_eq!(resp.model, "claude-opus-5-5");
    }

    #[tokio::test]
    async fn parses_tool_use_reply() {
        let r = rig(true).await;
        reply(&r, 200, TOOL_USE).await;
        let resp = r.provider.complete(req()).await.unwrap();
        assert_eq!(resp.stop_reason, StopReason::ToolUse);
        assert!(matches!(
            &resp.content[1],
            ContentBlock::ToolUse { name, input, .. }
                if name == "get_weather" && input["city"] == "Springfield"
        ));
    }

    #[tokio::test]
    async fn keeps_thinking_as_opaque() {
        let r = rig(true).await;
        reply(&r, 200, THINKING).await;
        let resp = r.provider.complete(req()).await.unwrap();
        assert_eq!(resp.content.len(), 2);
        assert!(matches!(
            &resp.content[0],
            ContentBlock::Opaque { provider, raw }
                if provider == "claude" && raw["type"] == "thinking"
        ));
        assert!(matches!(&resp.content[1], ContentBlock::Text { text } if text == "Hello there."));
    }

    #[tokio::test]
    async fn refusal_is_stop_reason_not_error() {
        let r = rig(true).await;
        reply(&r, 200, REFUSAL).await;
        let resp = r.provider.complete(req()).await.unwrap();
        assert_eq!(resp.stop_reason, StopReason::Refusal);
    }

    #[test]
    fn unknown_stop_reason_is_other() {
        let mut body: Value = serde_json::from_str(TEXT).unwrap();
        body["stop_reason"] = json!("pause_turn");
        assert_eq!(
            parse_response(&body).unwrap().stop_reason,
            StopReason::Other("pause_turn".into())
        );
    }

    #[tokio::test]
    async fn maps_401_to_invalid_key() {
        let r = rig(true).await;
        reply(&r, 401, E401).await;
        assert_eq!(
            r.provider.complete(req()).await.unwrap_err(),
            AiError::InvalidApiKey
        );
    }

    #[tokio::test]
    async fn maps_429_with_retry_after() {
        let r = rig(true).await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "12")
                    .set_body_raw(E429, "application/json"),
            )
            .mount(&r.server)
            .await;
        assert_eq!(
            r.provider.complete(req()).await.unwrap_err(),
            AiError::RateLimited {
                retry_after_secs: Some(12)
            }
        );
    }

    #[tokio::test]
    async fn maps_529_to_overloaded() {
        let r = rig(true).await;
        reply(&r, 529, E529).await;
        assert_eq!(
            r.provider.complete(req()).await.unwrap_err(),
            AiError::Overloaded
        );
    }

    #[tokio::test]
    async fn maps_400_to_bad_request_with_api_message() {
        let r = rig(true).await;
        reply(&r, 400, E400).await;
        assert_eq!(
            r.provider.complete(req()).await.unwrap_err(),
            AiError::BadRequest("max_tokens: must be greater than 0".into())
        );
    }

    #[tokio::test]
    async fn bad_request_message_is_capped() {
        let r = rig(true).await;
        let long = "x".repeat(1000);
        let body = json!({"type":"error","error":{"type":"invalid_request_error","message":long}});
        reply(&r, 400, &body.to_string()).await;
        match r.provider.complete(req()).await.unwrap_err() {
            AiError::BadRequest(m) => assert!(m.chars().count() <= 300, "{}", m.len()),
            e => panic!("{e:?}"),
        }
    }

    #[tokio::test]
    async fn maps_500_to_server() {
        let r = rig(true).await;
        reply(&r, 500, "{}").await;
        assert!(matches!(
            r.provider.complete(req()).await.unwrap_err(),
            AiError::Server(_)
        ));
    }

    #[tokio::test]
    async fn transport_failure_is_network_without_url_or_key() {
        let secrets = Arc::new(MemorySecretStore::default());
        secrets.set(SecretKey::AnthropicApiKey, KEY).unwrap();
        // Nothing listens on port 1.
        let p = ClaudeProvider::new(
            secrets,
            reqwest::Client::new(),
            Url::parse("http://127.0.0.1:1").unwrap(),
            Arc::new(RwLock::new("m".into())),
        );
        let e = p.complete(req()).await.unwrap_err();
        assert!(matches!(e, AiError::Network(_)));
        let msg = e.to_string();
        assert!(!msg.contains("127.0.0.1") && !msg.contains(KEY), "{msg}");
    }

    #[tokio::test]
    async fn missing_key_makes_no_request() {
        let r = rig(false).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&r.server)
            .await;
        assert_eq!(
            r.provider.complete(req()).await.unwrap_err(),
            AiError::MissingApiKey
        );
        assert_eq!(
            r.provider.check().await.unwrap_err(),
            AiError::MissingApiKey
        );
    }

    #[tokio::test]
    async fn check_ok_on_200() {
        let r = rig(true).await;
        reply(&r, 200, REFUSAL).await;
        let h = r.provider.check().await.unwrap();
        assert!(h.ok);
        assert_eq!(h.model, "claude-opus-5-5");
        let sent: Value =
            serde_json::from_slice(&r.server.received_requests().await.unwrap()[0].body).unwrap();
        assert_eq!(sent["max_tokens"], 64);
        assert_eq!(sent["output_config"]["effort"], "low");
        assert_eq!(sent["messages"][0]["content"][0]["text"], "Reply with OK.");
    }

    #[tokio::test]
    async fn stream_not_implemented() {
        let r = rig(true).await;
        assert!(matches!(
            r.provider.stream(req()).await,
            Err(AiError::NotImplemented)
        ));
    }

    #[test]
    fn capabilities_and_id() {
        let p = ClaudeProvider::new(
            Arc::new(MemorySecretStore::default()),
            reqwest::Client::new(),
            ClaudeProvider::default_base_url(),
            Arc::new(RwLock::new("m".into())),
        );
        assert_eq!(p.id(), "claude");
        assert_eq!(
            p.capabilities(),
            Capabilities {
                tool_use: true,
                streaming: false,
                max_context_tokens: 1_000_000
            }
        );
    }

    #[tokio::test]
    async fn uses_model_from_settings() {
        let r = rig(true).await;
        reply(&r, 200, TEXT).await;
        r.provider.complete(req()).await.unwrap();
        *r.model.write().unwrap() = "claude-test-2".into();
        r.provider.complete(req()).await.unwrap();
        let bodies: Vec<Value> = r
            .server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|q| serde_json::from_slice(&q.body).unwrap())
            .collect();
        assert_eq!(bodies[0]["model"], "claude-opus-5-5");
        assert_eq!(bodies[1]["model"], "claude-test-2");
    }
}
