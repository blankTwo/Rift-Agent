use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

// ============================================================================
// Common Primitives
// ============================================================================

/// Thinking/reasoning level for models that support it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingLevel {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ThinkingLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// Queue draining mode for steering and follow-up messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QueueMode {
    #[serde(rename = "all")]
    All,
    #[serde(rename = "one-at-a-time")]
    OneAtATime,
}

/// How a prompt should be queued if the agent is currently streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StreamingBehavior {
    #[serde(rename = "steer")]
    Steer,
    #[serde(rename = "followUp")]
    FollowUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueuedInputDisposition {
    Handled,
    Queued,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PromptDisposition {
    Handled,
    Queued,
    Started,
}

/// Base64-encoded image attachment for prompts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageContent {
    #[serde(rename = "type", default = "default_image_type")]
    pub kind: String,
    pub data: String,
    pub mime_type: String,
}

fn default_image_type() -> String {
    "image".to_string()
}

impl ImageContent {
    pub fn new(data: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            kind: default_image_type(),
            data: data.into(),
            mime_type: mime_type.into(),
        }
    }
}

/// Model metadata returned by RPC state/model commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub api: Option<String>,
    pub provider: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub reasoning: Option<bool>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Token usage counters for a message or session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    #[serde(default)]
    pub total_tokens: u64,
    /// Thinking tokens, when the provider breaks them out. A subset of
    /// `output`, so the visible part of a reply is `output - reasoning`.
    #[serde(default)]
    pub reasoning: Option<u64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

// ============================================================================
// RPC Commands (stdin)
// ============================================================================

/// Wire envelope adding an optional correlation `id` to an [`RpcCommand`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcCommandEnvelope {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(flatten)]
    pub command: RpcCommand,
}

/// Commands accepted by `pi --mode rpc` on stdin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RpcCommand {
    // Prompting
    #[serde(rename_all = "camelCase")]
    Prompt {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        images: Option<Vec<ImageContent>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        streaming_behavior: Option<StreamingBehavior>,
    },
    Steer {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        images: Option<Vec<ImageContent>>,
    },
    FollowUp {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        images: Option<Vec<ImageContent>>,
    },
    Abort,
    ClearQueue,
    #[serde(rename_all = "camelCase")]
    NewSession {
        #[serde(skip_serializing_if = "Option::is_none")]
        parent_session: Option<String>,
    },

    // State
    GetState,

    // Model
    #[serde(rename_all = "camelCase")]
    SetModel {
        provider: String,
        model_id: String,
    },
    CycleModel,
    GetAvailableModels,

    // Thinking
    SetThinkingLevel {
        level: ThinkingLevel,
    },
    CycleThinkingLevel,
    GetAvailableThinkingLevels,

    // Queue modes
    SetSteeringMode {
        mode: QueueMode,
    },
    SetFollowUpMode {
        mode: QueueMode,
    },

    // Compaction
    #[serde(rename_all = "camelCase")]
    Compact {
        #[serde(skip_serializing_if = "Option::is_none")]
        custom_instructions: Option<String>,
    },
    SetAutoCompaction {
        enabled: bool,
    },

    // Retry
    SetAutoRetry {
        enabled: bool,
    },
    AbortRetry,

    // Bash
    #[serde(rename_all = "camelCase")]
    Bash {
        command: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        exclude_from_context: Option<bool>,
    },
    AbortBash,

    // Session
    GetSessionStats,
    #[serde(rename_all = "camelCase")]
    ExportHtml {
        #[serde(skip_serializing_if = "Option::is_none")]
        output_path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SwitchSession {
        session_path: String,
    },
    #[serde(rename_all = "camelCase")]
    Fork {
        entry_id: String,
    },
    Clone,
    GetForkMessages,
    GetEntries {
        #[serde(skip_serializing_if = "Option::is_none")]
        since: Option<String>,
    },
    GetTree,
    GetLastAssistantText,
    SetSessionName {
        name: String,
    },

    // Messages & Slash Commands
    GetMessages,
    GetCommands,
}

// ============================================================================
// RPC Slash Commands & Source Info
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlashCommandSource {
    Extension,
    Prompt,
    Skill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceScope {
    User,
    Project,
    Temporary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceOrigin {
    Package,
    TopLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub path: String,
    pub source: String,
    pub scope: SourceScope,
    pub origin: SourceOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog_path: Option<String>,
}

/// A command available for invocation via prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcSlashCommand {
    /// Command name (without leading slash).
    pub name: String,
    /// Human-readable description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What kind of command this is.
    pub source: SlashCommandSource,
    /// Source metadata for the owning resource.
    pub source_info: SourceInfo,
}

// ============================================================================
// RPC State & Response Payloads
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RpcSessionState {
    #[serde(default)]
    pub model: Option<ModelInfo>,
    pub thinking_level: ThinkingLevel,
    pub is_streaming: bool,
    pub is_compacting: bool,
    pub steering_mode: QueueMode,
    pub follow_up_mode: QueueMode,
    #[serde(default)]
    pub session_file: Option<String>,
    pub session_id: String,
    #[serde(default)]
    pub session_name: Option<String>,
    pub auto_compaction_enabled: bool,
    pub message_count: usize,
    pub pending_message_count: usize,
}

/// Response envelope emitted by `pi --mode rpc` on stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    #[serde(default)]
    pub id: Option<String>,
    pub command: String,
    pub success: bool,
    #[serde(default)]
    pub data: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

impl RpcResponse {
    /// Deserialize `self.data` into a strongly-typed response payload.
    pub fn parse_data<T: serde::de::DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        match &self.data {
            Some(v) => serde_json::from_value(v.clone()),
            None => serde_json::from_value(Value::Null),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptResponseData {
    pub disposition: PromptDisposition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedInputResponseData {
    pub disposition: QueuedInputDisposition,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearQueueData {
    pub steering: Vec<String>,
    pub follow_up: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelledData {
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleModelData {
    pub model: ModelInfo,
    pub thinking_level: ThinkingLevel,
    pub is_scoped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AvailableModelsData {
    pub models: Vec<ModelInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleThinkingLevelData {
    pub level: ThinkingLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableThinkingLevelsData {
    pub levels: Vec<ThinkingLevel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionResult {
    pub summary: String,
    pub first_kept_entry_id: String,
    pub tokens_before: u64,
    #[serde(default)]
    pub details: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BashResult {
    pub output: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub truncated: bool,
    #[serde(default)]
    pub full_output_path: Option<String>,
    #[serde(default)]
    pub full_output_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    pub tokens: Option<u64>,
    pub context_window: u64,
    pub percent: Option<f64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStats {
    #[serde(default)]
    pub session_file: Option<String>,
    pub session_id: String,
    pub user_messages: u64,
    pub assistant_messages: u64,
    pub tool_calls: u64,
    pub tool_results: u64,
    pub total_messages: u64,
    pub tokens: SessionTokens,
    pub cost: f64,
    #[serde(default)]
    pub context_usage: Option<ContextUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportHtmlData {
    pub path: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkData {
    pub text: String,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkMessage {
    pub entry_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkMessagesData {
    pub messages: Vec<ForkMessage>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntriesData {
    pub entries: Vec<Value>,
    pub leaf_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeData {
    pub tree: Vec<Value>,
    pub leaf_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastAssistantTextData {
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessagesData {
    pub messages: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandsData {
    pub commands: Vec<RpcSlashCommand>,
}

// ============================================================================
// Extension UI Events & Responses
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotifyType {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetPlacement {
    AboveEditor,
    BelowEditor,
}

/// Emitted by `pi --mode rpc` when an extension needs user input or UI updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method")]
pub enum ExtensionUiRequest {
    #[serde(rename = "select", rename_all = "camelCase")]
    Select {
        id: String,
        title: String,
        options: Vec<String>,
        #[serde(default)]
        timeout: Option<u64>,
    },
    #[serde(rename = "confirm", rename_all = "camelCase")]
    Confirm {
        id: String,
        title: String,
        message: String,
        #[serde(default)]
        timeout: Option<u64>,
    },
    #[serde(rename = "input", rename_all = "camelCase")]
    Input {
        id: String,
        title: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        timeout: Option<u64>,
    },
    #[serde(rename = "editor", rename_all = "camelCase")]
    Editor {
        id: String,
        title: String,
        #[serde(default)]
        prefill: Option<String>,
    },
    #[serde(rename = "notify", rename_all = "camelCase")]
    Notify {
        id: String,
        message: String,
        #[serde(default)]
        notify_type: Option<NotifyType>,
    },
    #[serde(rename = "setStatus", rename_all = "camelCase")]
    SetStatus {
        id: String,
        status_key: String,
        #[serde(default)]
        status_text: Option<String>,
    },
    #[serde(rename = "setWidget", rename_all = "camelCase")]
    SetWidget {
        id: String,
        widget_key: String,
        #[serde(default)]
        widget_lines: Option<Vec<String>>,
        #[serde(default)]
        widget_placement: Option<WidgetPlacement>,
    },
    #[serde(rename = "setTitle", rename_all = "camelCase")]
    SetTitle { id: String, title: String },
    #[serde(rename = "set_editor_text", rename_all = "camelCase")]
    SetEditorText { id: String, text: String },
}

impl ExtensionUiRequest {
    #[allow(dead_code)]
    pub fn id(&self) -> &str {
        match self {
            Self::Select { id, .. }
            | Self::Confirm { id, .. }
            | Self::Input { id, .. }
            | Self::Editor { id, .. }
            | Self::Notify { id, .. }
            | Self::SetStatus { id, .. }
            | Self::SetWidget { id, .. }
            | Self::SetTitle { id, .. }
            | Self::SetEditorText { id, .. } => id,
        }
    }
}

/// Client response sent on stdin for an [`ExtensionUiRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionUiResponse {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
}

impl ExtensionUiResponse {
    pub fn value(id: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            kind: "extension_ui_response".to_string(),
            id: id.into(),
            value: Some(value.into()),
            confirmed: None,
            cancelled: None,
        }
    }

    pub fn confirm(id: impl Into<String>, confirmed: bool) -> Self {
        Self {
            kind: "extension_ui_response".to_string(),
            id: id.into(),
            value: None,
            confirmed: Some(confirmed),
            cancelled: None,
        }
    }

    pub fn cancel(id: impl Into<String>) -> Self {
        Self {
            kind: "extension_ui_response".to_string(),
            id: id.into(),
            value: None,
            confirmed: None,
            cancelled: Some(true),
        }
    }
}

// ============================================================================
// Streaming Agent Events (stdout)
// ============================================================================

/// Inner streaming delta event for `message_update` (matches `json-event.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AssistantMessageEvent {
    Start,
    #[serde(rename_all = "camelCase")]
    TextStart {
        content_index: usize,
    },
    #[serde(rename_all = "camelCase")]
    TextDelta {
        content_index: usize,
        delta: String,
    },
    #[serde(rename_all = "camelCase")]
    TextEnd {
        content_index: usize,
        content: String,
    },
    #[serde(rename_all = "camelCase")]
    ThinkingStart {
        content_index: usize,
    },
    #[serde(rename_all = "camelCase")]
    ThinkingDelta {
        content_index: usize,
        delta: String,
    },
    #[serde(rename_all = "camelCase")]
    ThinkingEnd {
        content_index: usize,
        content: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolcallStart {
        content_index: usize,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        tool_name: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ToolcallDelta {
        content_index: usize,
        delta: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolcallEnd {
        content_index: usize,
        tool_call: Value,
    },
    Done {
        reason: String,
        message: Value,
    },
    Error {
        reason: String,
        error: Value,
    },
}

/// Session and agent lifecycle events streamed as NDJSON on stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    #[serde(rename_all = "camelCase")]
    AgentStart {
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    AgentEnd {
        #[serde(default)]
        messages: Vec<Value>,
        #[serde(default)]
        will_retry: bool,
    },
    AgentSettled {
        #[serde(default)]
        aborted: bool,
    },
    #[serde(rename_all = "camelCase")]
    TurnStart {
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    TurnEnd {
        message: Value,
        #[serde(default)]
        tool_results: Vec<Value>,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MessageStart {
        message: Value,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MessageUpdate {
        #[serde(default)]
        usage: Option<Usage>,
        assistant_message_event: AssistantMessageEvent,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MessageEnd {
        message: Value,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ToolExecutionStart {
        tool_call_id: String,
        tool_name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ToolExecutionUpdate {
        tool_call_id: String,
        tool_name: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        partial_result: Value,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ToolExecutionEnd {
        tool_call_id: String,
        tool_name: String,
        #[serde(default)]
        result: Value,
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        duration_ms: Option<u64>,
        #[serde(default)]
        parent_tool_call_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    QueueUpdate {
        #[serde(default)]
        steering: Vec<String>,
        #[serde(default)]
        follow_up: Vec<String>,
    },
    CompactionStart {
        reason: String,
    },
    #[serde(rename_all = "camelCase")]
    CompactionEnd {
        reason: String,
        #[serde(default)]
        result: Option<Value>,
        #[serde(default)]
        aborted: bool,
        #[serde(default)]
        will_retry: bool,
        #[serde(default)]
        error_message: Option<String>,
    },
    EntryAppended {
        entry: Value,
    },
    SessionInfoChanged {
        #[serde(default)]
        name: Option<String>,
    },
    ThinkingLevelChanged {
        level: ThinkingLevel,
    },
    #[serde(rename_all = "camelCase")]
    AutoRetryStart {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
        error_message: String,
    },
    #[serde(rename_all = "camelCase")]
    AutoRetryEnd {
        success: bool,
        attempt: u32,
        #[serde(default)]
        final_error: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SummarizationRetryScheduled {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
        error_message: String,
    },
    SummarizationRetryAttemptStart {
        source: String,
        #[serde(default)]
        reason: Option<String>,
    },
    SummarizationRetryFinished,
    BashExecutionUpdate {
        #[serde(default)]
        id: Option<String>,
        delta: String,
    },
}

/// Any parsed NDJSON message read from `pi --mode rpc` stdout.
#[derive(Debug, Clone, PartialEq)]
pub enum RpcStdoutMessage {
    Response(RpcResponse),
    ExtensionUiRequest(ExtensionUiRequest),
    Event(AgentEvent),
    Unknown(Value),
}

impl RpcStdoutMessage {
    pub fn from_value(value: Value) -> Result<Self, serde_json::Error> {
        let kind = value.get("type").and_then(|v| v.as_str());
        match kind {
            Some("response") => Ok(Self::Response(serde_json::from_value(value)?)),
            Some("extension_ui_request") => {
                Ok(Self::ExtensionUiRequest(serde_json::from_value(value)?))
            }
            Some(_) => match serde_json::from_value::<AgentEvent>(value.clone()) {
                Ok(ev) => Ok(Self::Event(ev)),
                Err(_) => Ok(Self::Unknown(value)),
            },
            None => Ok(Self::Unknown(value)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attached_image_serializes_the_way_pi_reads_it() {
        // pi's `session.prompt` forwards `command.images` straight to the
        // agent, which expects `{ type: "image", data, mimeType }`. A renamed
        // or nested field would be dropped silently, and the model would answer
        // about an image it never received.
        let command = RpcCommand::Prompt {
            message: "看这张图".to_string(),
            images: Some(vec![ImageContent::new("QUJD", "image/png")]),
            streaming_behavior: None,
        };
        let json = serde_json::to_value(&command).expect("prompt command serializes");
        assert_eq!(
            json["images"][0],
            serde_json::json!({ "type": "image", "data": "QUJD", "mimeType": "image/png" })
        );
        assert_eq!(json["message"], "看这张图");
    }

    #[test]
    fn a_reported_usage_line_parses_into_the_footer_numbers() {
        // Straight from a `message_end` on a real model: the visible speed is
        // `output / durationMs`, and the cache share is `cacheRead` over the
        // whole prompt. `input` here excludes the cached tokens (the totals add
        // up without it), which is why the denominator is not `input` alone.
        let message: Value = serde_json::from_str(
            r#"{"usage":{"input":1733,"output":435,"cacheRead":768,"cacheWrite":0,
                "reasoning":170,"totalTokens":2936},"durationMs":6528}"#,
        )
        .expect("message parses");
        let usage: Usage = serde_json::from_value(message["usage"].clone()).expect("usage parses");

        assert_eq!(usage.output, 435);
        assert_eq!(usage.cache_read, 768);
        assert_eq!(usage.reasoning, Some(170));
        assert_eq!(message["durationMs"], 6528);
        let prompt = usage.input + usage.cache_read + usage.cache_write;
        assert_eq!(prompt, 2501);
        assert!((usage.cache_read as f64 / prompt as f64 - 0.307).abs() < 0.001);
    }

    #[test]
    fn a_prompt_without_images_omits_the_field() {
        // Sending `images: null` is not what pi's typings allow; omitting the
        // key is the shape every existing prompt already had.
        let command = RpcCommand::Prompt {
            message: "hi".to_string(),
            images: None,
            streaming_behavior: None,
        };
        let json = serde_json::to_value(&command).expect("prompt command serializes");
        assert!(json.get("images").is_none());
    }
}
