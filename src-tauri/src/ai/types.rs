use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        is_error: bool,
    },
    /// A provider block the app does not interpret (e.g. Claude `thinking`),
    /// kept so it can be sent back unchanged.
    Opaque {
        provider: String,
        raw: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffect {
    ReadOnly,
    /// Changes something other people see; needs explicit UI approval.
    ExternalWrite,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub side_effect: SideEffect,
}

pub fn requires_approval(t: &ToolDef) -> bool {
    t.side_effect == SideEffect::ExternalWrite
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn as_str(&self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompletionRequest {
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDef>,
    pub max_tokens: u32,
    pub effort: Option<Effort>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompletionResponse {
    pub content: Vec<ContentBlock>,
    pub stop_reason: StopReason,
    pub usage: Usage,
    pub model: String,
}

/// Provider failure. Messages are fixed text: never a URL, header or key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type, thiserror::Error)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
pub enum AiError {
    #[error("No Claude API key is set")]
    MissingApiKey,
    #[error("The Claude API key was rejected")]
    InvalidApiKey,
    #[error("Claude is rate limiting requests; try again shortly")]
    RateLimited {
        #[serde(rename = "retryAfterSecs")]
        retry_after_secs: Option<u64>,
    },
    #[error("Claude is overloaded; try again shortly")]
    Overloaded,
    #[error("Could not reach Claude: {0}")]
    Network(String),
    #[error("Claude rejected the request: {0}")]
    BadRequest(String),
    #[error("Claude had a server problem: {0}")]
    Server(String),
    #[error("Not implemented yet")]
    NotImplemented,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub tool_use: bool,
    pub streaming: bool,
    pub max_context_tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHealth {
    pub ok: bool,
    pub model: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(side_effect: SideEffect) -> ToolDef {
        ToolDef {
            name: "t".into(),
            description: "d".into(),
            input_schema: json!({"type":"object"}),
            side_effect,
        }
    }

    #[test]
    fn requires_approval_only_for_external_write() {
        assert!(!requires_approval(&tool(SideEffect::ReadOnly)));
        assert!(requires_approval(&tool(SideEffect::ExternalWrite)));
    }

    #[test]
    fn ai_error_serializes_camel_case() {
        let v = serde_json::to_value(AiError::RateLimited {
            retry_after_secs: Some(12),
        })
        .unwrap();
        assert_eq!(
            v,
            json!({"kind":"rateLimited","detail":{"retryAfterSecs":12}})
        );
        assert_eq!(
            serde_json::to_value(AiError::MissingApiKey).unwrap(),
            json!({"kind":"missingApiKey"})
        );
    }
}
