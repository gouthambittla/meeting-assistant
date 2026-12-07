//! Provider-neutral AI layer. Every model call goes through [`AiProvider`];
//! nothing else in the app talks to an AI service.

pub mod claude;
pub mod fake;
pub mod provider;
pub mod tasks;
pub mod types;

pub use claude::ClaudeProvider;
pub use fake::FakeProvider;
pub use provider::{AiProvider, StreamEvent};
pub use types::*;
