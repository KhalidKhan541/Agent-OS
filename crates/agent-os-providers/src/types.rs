use agent_os_core::{ProviderKind, ReasoningEffort};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Reasoning effort levels supported by this specific model (e.g. ["low","medium","high","xhigh"]).
    /// Empty means the model does not expose a separate reasoning effort selector.
    #[serde(default)]
    pub supported_efforts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderStatus {
    pub kind: ProviderKind,
    pub id: String,
    pub label: String,
    pub short_label: String,
    pub command: String,
    pub executable_path: Option<String>,
    pub installed: bool,
    /// None for unsupported probes, timeouts and unrecognized CLI errors.
    #[serde(default)]
    pub signed_in: Option<bool>,
    #[serde(skip)]
    pub account_email: Option<String>,
    pub login_command: String,
    pub protocol: String,
    pub supports_effort: bool,
    pub effort_levels: Vec<String>,
    pub supports_vision: bool,
    pub models: Vec<ModelInfo>,
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct ChatImage {
    pub mime_type: String,
    pub base64_data: String,
}

#[derive(Debug, Clone)]
pub struct TurnRequest {
    pub system_prompt: String,
    pub prompt: String,
    pub images: Vec<ChatImage>,
    pub model: String,
    pub effort: ReasoningEffort,
    /// True on step 1 of a task (starts a fresh session on warm ACP); false reuses the warm task session!
    pub new_session: bool,
}

#[derive(Debug, Clone)]
pub enum TurnDelta {
    Thought(String),
    Text(String),
}

#[derive(Debug, Clone)]
pub struct TurnResponse {
    pub raw_text: String,
    pub thoughts: String,
    pub elapsed_ms: u64,
}
