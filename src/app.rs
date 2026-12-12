use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::component::Theme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use tokio::runtime::Runtime;
use tokio::sync::broadcast;
use tracing::{debug, error, warn};
use uuid::Uuid;

use crate::bundled_ext::RiftState;
use crate::config::model_discovery::{self, DiscoveredModel};
use crate::config::pi_config::{
    self, CloseAction, CustomModelConfig, CustomProviderConfig, DiscoveredResourceKind,
    McpServerEntry, PiSettingsPatch, ResourceScope, RiftProfilePref, UiPreferences,
};
use crate::platform::clipboard;
use crate::platform::tray::{self, TrayEvent};
use crate::rpc::process::PiRuntime;
use crate::rpc::{
    AgentEvent, AssistantMessageEvent, BashResult, ExtensionUiRequest, ExtensionUiResponse,
    ForkMessagesData, ImageContent, ModelInfo, RpcClient, RpcClientConfig, RpcClientError,
    RpcCommand, RpcNotification, RpcSlashCommand, SessionStats, SpawnOptions, ThinkingLevel,
    TreeData, Usage,
};
use crate::sessions::git::{self, GitChanges};
use crate::sessions::store::{self, ProjectGroup};
use crate::ui::chat_view::{
    add_tool_step, list_sync, now_ms, render_chat_view, tool_step_mut, upsert_tool_step,
    ChatAction, ChatItem, ChatViewProps, ListSync, ThinkingBlock, ToolCallItem, ToolStatus,
    Transcript, TurnStep,
};
use crate::ui::close_dialog::{render_close_dialog, CloseDialogAction};
use crate::ui::composer::{
    render_composer, ComposerAction, ComposerAttachment, ComposerViewProps, FileRefSuggestion,
    PasteHandler, SlashCommandSuggestion, COMPOSER_SUGGESTION_LIMIT,
};
use crate::ui::extension_dialog::{
    render_extension_dialog, ActiveExtensionDialog, ExtensionDialogAction,
};
use crate::ui::inspector::{
    render_inspector, InspectorAction, InspectorTab, InspectorViewProps, TreeRow,
};
use crate::ui::modals::{
    command_palette_filtered_items, render_command_palette, render_model_picker_popover,
    render_thinking_picker_popover, CommandPaletteAction, CommandPaletteForkPoint,
    CommandPaletteProps, CommandPaletteSession, CommandPaletteWorkspace, CommandSettingsTab,
    ModelPickerAction, ModelPickerItem, ModelPickerProps, ThinkingPickerAction,
    ThinkingPickerProps,
};
use crate::ui::rift_drawer::{render_rift_drawer, RiftDrawerAction, RiftDrawerProps};
use crate::ui::settings_modal::{
    render_settings_modal, CustomProviderFormProps, CustomProviderItem, ExtensionMcpItem,
    ExtensionMcpKind, McpProbe, McpScope, McpServerFormProps, McpServerItem, PluginItem,
    ProviderProtocol, RiftSessionCommand, SettingsModalAction, SettingsModalProps, SettingsTab,
    UiFontScale,
};
use crate::ui::sidebar::{
    render_sidebar, SidebarAction, SidebarProjectGroup, SidebarSessionItem, SidebarViewProps,
};
use crate::ui::theme::{apply_theme_mode, is_dark_mode, PiPalette};
use crate::ui::titlebar::{render_titlebar, SessionTabItem, TitlebarAction, TitlebarViewProps};

/// How many images one prompt may carry. A ceiling is not politeness: every
/// image goes to the provider as base64 on every turn, so an unbounded strip is
/// how a request grows past the model's context window without anyone noticing.
const MAX_PENDING_IMAGES: usize = 6;

/// An image pasted into the composer and not sent yet.
///
/// Both forms are built once, at paste time. Decoding a screenshot into a
/// thumbnail on every frame would stall the UI on the one path where the user is
/// looking at it.
struct PendingImage {
    thumb: Arc<Image>,
    content: ImageContent,
}

struct TabSession {
    id: String,
    title: String,
    cwd: PathBuf,
    session_path: Option<PathBuf>,
    /// Opened by 新建会话 and nobody has said anything in it yet. Kept apart
    /// from `session_path`, which pi fills in within a second of the child
    /// starting — keyed off the path, every fresh tab stopped looking like a
    /// draft the moment the handshake landed.
    is_draft: bool,
    client: Option<Arc<RpcClient>>,
    is_streaming: bool,
    model_label: String,
    thinking_level: ThinkingLevel,
    /// What the child says this model accepts. Empty means "not asked yet", in
    /// which case the picker shows every level pi knows about.
    available_thinking_levels: Vec<ThinkingLevel>,
    context_usage_label: String,
    /// Speed of the last finished reply, and the share of its prompt the
    /// provider had cached. Both come from the usage line pi reports once, when
    /// an assistant message ends; mid-reply there is nothing authoritative yet.
    tokens_per_sec: Option<f64>,
    cache_hit_pct: Option<f64>,
    /// Characters streamed into the current message, and when the first and
    /// last of them arrived: enough to extrapolate a speed while the reply is
    /// still coming, and to measure it once the reply is done.
    stream_chars: f64,
    stream_first_at: Option<Instant>,
    stream_last_at: Option<Instant>,
    /// Running sample of `(when, stream_chars)` covering the last
    /// [`LIVE_RATE_WINDOW`] only. A single cumulative average cannot show a
    /// change of pace: ten seconds in, another delta moves it by a rounding
    /// error, so the number settles while the reply is still being written.
    stream_marks: Vec<(Instant, f64)>,
    /// Tokens per streamed character, learned from the last finished reply. One
    /// constant cannot serve both English code and Chinese prose, and the
    /// provider never says which it is writing.
    tokens_per_char: f64,
    messages: Transcript,
    slash_commands: Vec<RpcSlashCommand>,
    git_changes: GitChanges,
    workspace_files: Vec<String>,
    /// True when `workspace_files` hit `WORKSPACE_FILE_LIMIT`; the file list then
    /// is a subset, and the pane has to say so.
    workspace_files_truncated: bool,
    selected_diff_file: Option<String>,
    collapsed_diff_files: HashSet<String>,
    collapsed_file_dirs: HashSet<String>,
    active_extension_dialog: Option<ActiveExtensionDialog>,
    /// Starting text for *this* tab's dialog. The input buffer is a single
    /// entity shared by every tab, so which request owns its contents has to be
    /// decided per tab, not globally.
    extension_seed: Option<ExtensionSeed>,
    streaming_msg_id: Option<String>,
    thinking_started_at: Option<Instant>,
    /// Maps a streaming content index to the concrete tool-call id, so partial
    /// tool-call deltas never need a heuristic "last running" lookup.
    stream_tool_slots: HashMap<usize, String>,
    /// Consecutive automatic reconnect attempts for this tab's RPC child.
    reconnect_attempt: u32,
    /// Bumped on every `connect_tab_rpc`. Spawned work (init handshake,
    /// notification pump) carries the epoch it started with, so a superseded
    /// child can neither install its client into the tab nor deliver a
    /// `Disconnected` that tears down the current one.
    connect_epoch: u64,
    /// A handshake is in flight (up to five sequential requests). Auto-reconnect
    /// must not fire during it, or a slow `get_messages` turns into a second
    /// child on the same session file.
    connecting: bool,
    /// No transcript has been painted for this tab yet, so the view stands in a
    /// loading state instead of the welcome cards. A session's rows come off
    /// disk (preview) and then out of `get_messages`, and an empty pane in
    /// between read as a hang.
    loading: bool,
    /// Last reported rewrite state (`setStatus("rift")` / `/rift status`).
    rift_state: RiftState,
    /// Persona spec already sent to `/rift on <spec>` for this session,
    /// so switching models only re-sends when the file actually changes.
    rift_persona: Option<String>,
    /// A spec we asked for and the child has not confirmed yet. Kept apart from
    /// `rift_persona` because a switch can be refused (`/rift on b` with a
    /// missing file): the child rolls back to the source it already held and
    /// keeps rewriting prompts with it, so the requested persona must not
    /// overwrite the applied one before the child says it took.
    rift_pending_spec: Option<String>,
    /// Last `/rift on|off` sent for this session, so a repeat is not fired
    /// while the extension has not reported back yet.
    rift_requested: Option<bool>,
    /// Human-readable part of the last `/rift status` report (machine
    /// line stripped). Session-scoped: switching tabs shows that tab's report.
    rift_status_text: Option<String>,
    rift_status_busy: bool,
    /// The next extension notify whose machine line answers our status query.
    rift_status_pending: bool,
    /// Monotonic counter for status/diff probes so an earlier 8s timeout cannot
    /// cancel a newer probe that started after the first one returned.
    rift_status_seq: u64,
    /// A spec the extension refused (missing file, empty body). Remembered so
    /// the next sync does not re-send it every turn — and so it is retried only
    /// when the wanted spec actually changes.
    rift_failed_spec: Option<String>,
    /// Session branch tree, per tab: it used to be one global vector, so the
    /// Tree tab kept rendering the previous tab's entries and clicking one
    /// forked the *current* tab at an entry id it does not own.
    tree_rows: Vec<TreeRow>,
    /// Images pasted for the *next* prompt of this tab. Per tab, because the
    /// input box is shared: a picture pasted in one session must not ride along
    /// with a send in another.
    pending_images: Vec<PendingImage>,
    /// A model switch pi refused because its model list predates the entry.
    ///
    /// `set_model` answers from the list pi built at spawn, so a provider added
    /// in settings is unknown until the child is replaced. The switch is parked
    /// here and retried once the replacement finishes its handshake.
    pending_model_switch: Option<(String, String)>,
}

impl TabSession {
    /// Fold a confirmed state report into the two fields that describe what the
    /// child is actually running. Only a report may promote a requested spec to
    /// an applied one.
    fn apply_rift_state(&mut self, state: RiftState) {
        self.rift_state = state;
        if state.is_on() {
            if let Some(spec) = self.rift_pending_spec.take() {
                self.rift_persona = Some(spec);
            }
        } else {
            self.rift_pending_spec = None;
            self.rift_persona = None;
        }
    }

    fn new(
        cwd: PathBuf,
        title: impl Into<String>,
        session_path: Option<PathBuf>,
        default_model: &str,
        default_thinking: ThinkingLevel,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            title: title.into(),
            cwd,
            session_path,
            is_draft: false,
            client: None,
            is_streaming: false,
            model_label: if default_model.is_empty() {
                "未配置模型".to_string()
            } else {
                default_model.to_string()
            },
            thinking_level: default_thinking,
            available_thinking_levels: Vec::new(),
            context_usage_label: "0% ctx".to_string(),
            tokens_per_sec: None,
            cache_hit_pct: None,
            stream_chars: 0.0,
            stream_first_at: None,
            stream_last_at: None,
            stream_marks: Vec::new(),
            // ~2 characters per token until the first reply teaches us the real
            // ratio for this model: Chinese prose lands near 0.5, English code
            // near 0.25, so a default in between is wrong in both directions by
            // the same factor.
            tokens_per_char: 0.5,
            messages: Transcript::default(),
            slash_commands: Vec::new(),
            git_changes: GitChanges::default(),
            workspace_files: Vec::new(),
            workspace_files_truncated: false,
            selected_diff_file: None,
            collapsed_diff_files: HashSet::new(),
            collapsed_file_dirs: HashSet::new(),
            active_extension_dialog: None,
            extension_seed: None,
            streaming_msg_id: None,
            thinking_started_at: None,
            stream_tool_slots: HashMap::new(),
            reconnect_attempt: 0,
            connect_epoch: 0,
            connecting: false,
            loading: false,
            rift_state: RiftState::Off,
            rift_persona: None,
            rift_pending_spec: None,
            rift_requested: None,
            rift_status_text: None,
            rift_status_busy: false,
            rift_status_pending: false,
            rift_status_seq: 0,
            rift_failed_spec: None,
            tree_rows: Vec::new(),
            pending_images: Vec::new(),
            pending_model_switch: None,
        }
    }

    fn workspace_name(&self) -> String {
        self.cwd
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.cwd.to_string_lossy().to_string())
    }

    /// The tab behind 新建会话. The only two ways a draft comes into being are
    /// the window's first tab and this constructor, so no other call site can
    /// open an empty tab that a second click would then duplicate.
    fn new_draft(cwd: PathBuf, default_model: &str, default_thinking: ThinkingLevel) -> Self {
        let mut tab = Self::new(cwd, "新建会话", None, default_model, default_thinking);
        tab.is_draft = true;
        tab
    }

    /// Opened for writing and still untouched: the first turn is what turns a
    /// draft into a session, and a turn already in flight is not untested
    /// ground even if its first token has not been drawn yet.
    fn is_blank_draft(&self) -> bool {
        self.is_draft && self.messages.is_empty() && !self.is_streaming
    }

    /// Whether replacing this tab would throw away something the user is
    /// waiting on.
    ///
    /// A streaming turn is the obvious case -- the child process is the reply.
    /// An extension dialog is a turn blocked on an answer, and pasted images
    /// live in the tab too; both are work in progress nobody asked to discard.
    fn carries_unsaved_work(&self) -> bool {
        self.is_streaming
            || self.active_extension_dialog.is_some()
            || !self.pending_images.is_empty()
    }
}

/// The draft a "new session" click should land on instead of stacking another
/// one. Same folder only: the workspace picker routes here too, and a blank tab
/// in some other project is not the tab the click was asking for.
fn blank_draft_for(tabs: &[TabSession], cwd: &Path) -> Option<String> {
    tabs.iter()
        .find(|tab| tab.is_blank_draft() && same_folder(&tab.cwd, cwd))
        .map(|tab| tab.id.clone())
}

/// Add a group for every open workspace the disk scan did not find.
///
/// A group with no sessions is the normal state of a folder somebody just
/// opened; leaving it out of the sidebar is what makes the project picker look
/// like it silently failed.
fn with_open_workspaces(groups: Vec<ProjectGroup>, open: &[(String, String)]) -> Vec<ProjectGroup> {
    let mut missing: Vec<ProjectGroup> = Vec::new();
    for (cwd, name) in open {
        if cwd.is_empty() {
            continue;
        }
        let path = Path::new(cwd);
        let known = groups
            .iter()
            .chain(missing.iter())
            .any(|group| same_folder(Path::new(&group.cwd), path));
        if known {
            continue;
        }
        missing.push(ProjectGroup {
            cwd: cwd.clone(),
            project_name: name.clone(),
            encoded_dir: store::encode_cwd(path),
            sessions: Vec::new(),
            last_modified_ms: 0,
        });
    }
    // First: the folder on screen is the one the user is asking about.
    missing.into_iter().chain(groups).collect()
}

/// The same folder spelled two ways: the picker hands back the canonical path
/// the shell resolved, which need not match the one a launch argument carried.
fn same_folder(a: &Path, b: &Path) -> bool {
    if let (Ok(a), Ok(b)) = (a.canonicalize(), b.canonicalize()) {
        return a == b;
    }
    // Neither folder resolved (or one of them is gone): fall back to pi's own
    // rules, or `C:/w` and `c:\w` would show up as two projects in the sidebar.
    pi_config::normalize_project_path(&a.to_string_lossy())
        == pi_config::normalize_project_path(&b.to_string_lossy())
}

/// pi declines a manual compaction when the session holds less than the recent
/// tail it would keep -- there is nothing left to summarise. Red "压缩失败"
/// for that is a lie: nothing failed, pi just had nothing to do.
fn is_nothing_to_compact(err: &RpcClientError) -> bool {
    err.server_message()
        .map(|message| {
            message.contains("session too small") || message.contains("Nothing to compact")
        })
        .unwrap_or(false)
}

/// Text a freshly requested extension dialog starts with.
///
/// Kept out of `ActiveExtensionDialog` because that type describes *what was
/// asked*; this describes what to put in the shared input buffer, and it has to
/// wait for a render pass: `InputState::set_value` takes a `Window`, which the
/// RPC notification handler does not have.
#[derive(Clone, Debug, Default)]
struct ExtensionSeed {
    value: String,
    placeholder: String,
}

#[derive(Clone, Copy, Debug)]
enum ResizeTarget {
    Sidebar { start_x: f32, start_width: f32 },
    Inspector { start_x: f32, start_width: f32 },
}

pub struct RiftAgentApp {
    tokio_rt: Arc<Runtime>,
    _subscriptions: Vec<Subscription>,
    tabs: Vec<TabSession>,
    active_tab_id: String,
    sidebar_open: bool,
    sidebar_width: f32,
    inspector_open: bool,
    inspector_width: f32,
    dragging_resize: Option<ResizeTarget>,
    inspector_tab: InspectorTab,
    sidebar_search_input: Entity<InputState>,
    files_search_input: Entity<InputState>,
    composer_input: Entity<TextareaState>,
    composer_suggestion_index: usize,
    extension_input: Entity<InputState>,
    extension_editor_input: Entity<TextareaState>,
    command_palette_open: bool,
    command_palette_input: Entity<InputState>,
    command_palette_selected_index: usize,
    model_picker_open: bool,
    model_picker_search_input: Entity<InputState>,
    thinking_picker_open: bool,
    settings_modal_open: bool,
    settings_active_tab: SettingsTab,
    /// Saved close-button behaviour (`desktop-ui.json` → `closeAction`).
    close_action: CloseAction,
    /// First-close confirmation is on screen.
    close_confirm_open: bool,
    ui_font_scale: UiFontScale,
    custom_providers: Vec<CustomProviderItem>,
    custom_editing_id: Option<String>,
    custom_name_input: Entity<InputState>,
    custom_base_url_input: Entity<InputState>,
    custom_api_key_input: Entity<InputState>,
    custom_model_ids_input: Entity<InputState>,
    custom_context_window_input: Entity<InputState>,
    custom_protocol: ProviderProtocol,
    custom_reasoning: bool,
    /// What the form was prefilled with when editing started. A provider-level
    /// field is only "the user's choice" if it differs from these; otherwise
    /// rewriting every model from it would erase per-model values nobody
    /// touched (names, windows, and thinking support all live per model in
    /// `models.json`).
    custom_prefill_ctx: Option<String>,
    custom_prefill_reasoning: Option<bool>,
    /// `api` as stored, for the provider the form is editing.
    custom_prefill_api: Option<String>,
    custom_test_status: Option<(String, bool)>,
    /// Models discovered from the provider's `/models` endpoint.
    custom_discovered_models: Vec<DiscoveredModel>,
    custom_models_fetching: bool,
    custom_models_error: Option<String>,
    extensions_mcp: Vec<ExtensionMcpItem>,
    /// MCP 配置（全局 + 项目），MCP 页主从布局的依据。
    mcp_entries: Vec<McpServerEntry>,
    /// `pi mcp list --json` 的探测结果，键为服务名。
    mcp_probes: HashMap<String, McpProbe>,
    mcp_probing: bool,
    mcp_selected: Option<String>,
    mcp_add_open: bool,
    /// pi 的项目授权结论（`<agentDir>/trust.json`），与 MCP/插件页的分组有关。
    project_trusted: bool,
    /// `<cwd>/.pi` 里有没有需要授权才生效的东西。
    project_local_resources: bool,
    mcp_name_input: Entity<InputState>,
    mcp_endpoint_input: Entity<InputState>,
    /// 插件页主从布局：npm 包与到盘上的扩展/Agent。
    plugin_entries: Vec<PluginItem>,
    plugin_selected: Option<String>,
    plugin_busy: bool,
    plugin_add_open: bool,
    plugin_install_input: Entity<InputState>,
    /// Settings → 身份 (rift). Persisted to `desktop-ui.json`.
    rift: crate::bundled_ext::RiftConfig,
    /// Bundled `re-handbook` skill pack (EXE/APK reverse engineering).
    re_handbook: bool,
    /// `tab_id\0request_id` of the dialog the shared input buffer currently
    /// belongs to, so switching tabs (or opening a second dialog) re-seeds it
    /// instead of showing another request's text.
    extension_seed_applied: Option<String>,
    /// `riftProfiles` rows for families this build does not know. Kept so a save
    /// from here does not delete a newer build's settings.
    foreign_rift_profiles: Vec<pi_config::RiftProfilePref>,
    rift_source_input: Entity<InputState>,
    rift_drawer_open: bool,
    proxy_enabled: bool,
    proxy_url_input: Entity<InputState>,
    project_groups: Vec<ProjectGroup>,
    collapsed_projects: HashSet<String>,
    agent_dir_label: String,
    available_models: Vec<ModelInfo>,
    default_model_label: String,
    default_thinking: ThinkingLevel,
    status_toast: Option<(String, bool)>,
    prism_phase: f32,
    /// The transcript list for the active tab. One list serves every tab; a
    /// switch rewinds it and restores that tab's reading position.
    chat_scroller: Entity<MessageScrollerState>,
    /// Tab whose reading position currently lives in `chat_scroller`.
    chat_scroll_tab: Option<String>,
    /// Per-tab reading position, so switching back does not lose it. `None`
    /// means the tab was following the live edge.
    chat_scroll_memory: HashMap<String, Option<ListOffset>>,
    /// Fork candidates for the command palette, refreshed from `get_fork_messages`.
    fork_points: Vec<CommandPaletteForkPoint>,
    /// Last user interaction; keeps the prism animation ticking for a moment.
    last_activity: Instant,
}

impl RiftAgentApp {
    pub fn new(tokio_rt: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

        let pi_settings = pi_config::load_pi_settings().unwrap_or_default();
        let default_model_label = format_settings_default_model(&pi_settings);
        let default_thinking = parse_thinking_level(pi_settings.default_thinking_level.as_deref());
        let initial_proxy = pi_settings.http_proxy.clone().unwrap_or_default();
        let proxy_enabled = !initial_proxy.is_empty();

        // The window opens on an empty draft, so the first 新建会话 click must
        // land on it instead of opening the second identical tab.
        let live_tab = TabSession::new_draft(cwd.clone(), &default_model_label, default_thinking);
        let live_tab_id = live_tab.id.clone();

        let sidebar_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索会话..."));
        let files_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索工作区文件..."));
        let composer_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("输入指令或问题…（Enter 发送，Shift+Enter 换行，/ 命令，@ 文件）")
                .soft_wrap(true)
                .auto_grow(2, 8)
                .submit_on_enter(true)
        });
        let extension_input = cx.new(|cx| InputState::new(window, cx));
        // `editor` requests carry multi-line text (a plan, a diff, a file body).
        // A one-line `InputState` collapsed the newlines: the user could not see
        // what they were editing and submitting sent a single run-on line.
        let extension_editor_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder("Ctrl+Enter 提交")
        });
        let command_palette_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索命令、设置或会话..."));
        let model_picker_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索模型或服务商..."));

        let custom_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如 openrouter / deepseek"));
        let custom_base_url_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/v1"));
        let custom_api_key_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("sk-...（编辑时留空保留原 Key）"));
        let custom_model_ids_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("model-1, model-2"));
        let custom_context_window_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("128000");
            s.set_value("128000", window, cx);
            s
        });
        let mcp_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("例如 github-mcp"));
        let mcp_endpoint_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("命令或 URL，例如 npx -y @modelcontextprotocol/server-github")
        });
        let plugin_install_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("npm:pkg 或 npm:@scope/pkg"));
        let proxy_url_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("http://127.0.0.1:7890");
            if !initial_proxy.is_empty() {
                s.set_value(initial_proxy, window, cx);
            }
            s
        });

        let mut subscriptions = Vec::new();
        let watched_inputs = vec![
            sidebar_search_input.clone(),
            files_search_input.clone(),
            model_picker_search_input.clone(),
            custom_name_input.clone(),
            custom_base_url_input.clone(),
            custom_api_key_input.clone(),
            custom_model_ids_input.clone(),
            custom_context_window_input.clone(),
            mcp_name_input.clone(),
            mcp_endpoint_input.clone(),
            plugin_install_input.clone(),
            proxy_url_input.clone(),
        ];

        subscriptions.push(cx.subscribe_in(
            &composer_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.composer_suggestion_index = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } if !shift => {
                    this.handle_composer_enter(window, cx);
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &extension_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                // Only the single-line `input` kind: plain Enter must submit
                // there. `editor` uses the textarea below, where Enter is a
                // newline.
                InputEvent::PressEnter { shift, .. } if !shift => {
                    let id = this
                        .active_tab()
                        .active_extension_dialog
                        .as_ref()
                        .filter(|dialog| matches!(dialog, ActiveExtensionDialog::Input { .. }))
                        .map(|dialog| dialog.request_id().to_string());
                    if let Some(id) = id {
                        this.handle_extension_dialog_action(
                            ExtensionDialogAction::SubmitInput { id },
                            window,
                            cx,
                        );
                    }
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &extension_editor_input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                // Ctrl/Cmd+Enter submits; plain Enter is a newline, which is the
                // whole point of an `editor` request.
                InputEvent::PressEnter {
                    secondary: true, ..
                } => {
                    let id = this
                        .active_tab()
                        .active_extension_dialog
                        .as_ref()
                        .filter(|dialog| matches!(dialog, ActiveExtensionDialog::Editor { .. }))
                        .map(|dialog| dialog.request_id().to_string());
                    if let Some(id) = id {
                        this.handle_extension_dialog_action(
                            ExtensionDialogAction::SubmitInput { id },
                            window,
                            cx,
                        );
                    }
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe(
            &command_palette_input,
            |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.command_palette_selected_index = 0;
                    cx.notify();
                }
            },
        ));

        for entity in &watched_inputs {
            subscriptions.push(cx.subscribe(entity, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }

        let custom_providers = load_custom_provider_items();
        let extensions_mcp = load_extensions_and_mcp_items(&cwd);
        let agent_dir_label = pi_config::resolve_agent_dir().to_string_lossy().to_string();

        // Restore the persisted appearance before the first frame so the window
        // never flashes the wrong theme. The window chrome is already themed in
        // `main`, this only syncs the in-app state.
        let (ui_prefs, ui_prefs_bad) =
            pi_config::load_ui_prefs_checked(&pi_config::ui_prefs_path());
        let ui_font_scale = UiFontScale::from_key(&ui_prefs.font_scale);
        apply_font_scale(ui_font_scale, window, cx);

        // Settings → 人设 (rift): the master switch and the per-model rows.
        let rift = crate::bundled_ext::RiftConfig::from_prefs(&ui_prefs);
        let re_handbook = ui_prefs.re_handbook;
        let rift_source_input = {
            let initial = rift.custom_source.clone();
            cx.new(|cx| {
                let mut state = InputState::new(window, cx)
                    .placeholder("C:/path/to/persona.md（给「自定义文件」那些行用）");
                if !initial.is_empty() {
                    state.set_value(initial, window, cx);
                }
                state
            })
        };

        let chat_scroller = cx.new(|cx| MessageScrollerState::new(0, cx));

        let mut app = Self {
            tokio_rt,
            _subscriptions: subscriptions,
            tabs: vec![live_tab],
            active_tab_id: live_tab_id.clone(),
            sidebar_open: true,
            sidebar_width: clamp_sidebar_width(
                ui_prefs
                    .sidebar_width
                    .unwrap_or(crate::ui::theme::SIDEBAR_WIDTH),
            ),
            inspector_open: false,
            inspector_width: clamp_inspector_width(
                ui_prefs
                    .inspector_width
                    .unwrap_or(crate::ui::theme::INSPECTOR_WIDTH),
            ),
            dragging_resize: None,
            inspector_tab: InspectorTab::Changes,
            sidebar_search_input,
            files_search_input,
            composer_input,
            composer_suggestion_index: 0,
            chat_scroller,
            chat_scroll_tab: None,
            chat_scroll_memory: HashMap::new(),
            extension_input,
            extension_editor_input,
            command_palette_open: false,
            command_palette_input,
            command_palette_selected_index: 0,
            model_picker_open: false,
            model_picker_search_input,
            thinking_picker_open: false,
            settings_modal_open: false,
            settings_active_tab: SettingsTab::Appearance,
            close_action: ui_prefs.close_action,
            close_confirm_open: false,
            ui_font_scale,
            custom_providers,
            custom_editing_id: None,
            custom_name_input,
            custom_base_url_input,
            custom_api_key_input,
            custom_model_ids_input,
            custom_context_window_input,
            custom_protocol: ProviderProtocol::OpenAiCompletions,
            custom_reasoning: true,
            custom_prefill_ctx: None,
            custom_prefill_reasoning: None,
            custom_prefill_api: None,
            custom_test_status: None,
            custom_discovered_models: Vec::new(),
            custom_models_fetching: false,
            custom_models_error: None,
            extensions_mcp,
            mcp_entries: pi_config::load_mcp_servers_scoped(&cwd),
            mcp_probes: HashMap::new(),
            mcp_probing: false,
            mcp_selected: None,
            mcp_add_open: false,
            project_trusted: false,
            project_local_resources: false,
            mcp_name_input,
            mcp_endpoint_input,
            plugin_entries: Vec::new(),
            plugin_selected: None,
            plugin_busy: false,
            plugin_add_open: false,
            plugin_install_input,
            rift_drawer_open: false,
            rift,
            re_handbook,
            extension_seed_applied: None,
            rift_source_input,
            proxy_enabled,
            proxy_url_input,
            project_groups: Vec::new(),
            collapsed_projects: HashSet::new(),
            agent_dir_label,
            available_models: Vec::new(),
            default_model_label,
            default_thinking,
            status_toast: ui_prefs_bad.as_ref().map(|bad| {
                (
                    format!(
                        "设置文件读不了，已备份为 {}，本次按默认值启动",
                        bad.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    true,
                )
            }),
            foreign_rift_profiles: ui_prefs
                .rift_profiles
                .iter()
                .filter(|row| crate::bundled_ext::ModelFamily::from_key(&row.family).is_none())
                .cloned()
                .collect(),
            prism_phase: 0.0,
            fork_points: Vec::new(),
            last_activity: Instant::now(),
        };

        app.start_tray_event_poll(window, cx);
        app.refresh_sessions(cx);
        app.reload_mcp_servers(&cwd);
        app.reload_plugins(&cwd);
        app.connect_tab_rpc(live_tab_id.clone(), cx);
        app.refresh_tab_workspace(live_tab_id, cx);
        app.start_prism_animation(cx);

        app
    }

    fn start_tray_event_poll(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let keep_going = this.update_in(cx, |app, window, cx| {
                app.poll_tray_events(window, cx);
            });
            if keep_going.is_err() {
                break;
            }
        })
        .detach();
    }

    fn poll_tray_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for event in tray::take_events() {
            match event {
                TrayEvent::Show => {
                    // The tray WndProc already showed the HWND outside this
                    // App borrow. Finish activation from GPUI afterwards.
                    tray::restore_window(window);
                    cx.activate(true);
                    cx.notify();
                }
                TrayEvent::Quit => {
                    self.quit_application(cx);
                }
            }
        }
    }

    /// Intercept the title-bar / Alt+F4 close. Returning keeps the HWND alive.
    pub fn handle_window_close_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_confirm_open {
            return;
        }
        match self.close_action {
            CloseAction::Ask => {
                self.close_confirm_open = true;
                cx.notify();
            }
            CloseAction::Quit => self.quit_application(cx),
            CloseAction::Tray => self.hide_to_tray(window, cx),
        }
    }

    fn handle_close_dialog_action(
        &mut self,
        action: CloseDialogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            CloseDialogAction::Dismiss => {
                self.close_confirm_open = false;
                cx.notify();
            }
            CloseDialogAction::Quit => {
                self.close_confirm_open = false;
                self.close_action = CloseAction::Quit;
                self.persist_ui_prefs(cx);
                self.quit_application(cx);
            }
            CloseDialogAction::Tray => {
                self.close_confirm_open = false;
                self.close_action = CloseAction::Tray;
                self.persist_ui_prefs(cx);
                self.hide_to_tray(window, cx);
            }
        }
    }

    fn hide_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if tray::hide_to_tray(window) {
            cx.notify();
        } else {
            self.show_toast("无法最小化到托盘，窗口保持打开", true, cx);
        }
    }

    fn quit_application(&mut self, cx: &mut Context<Self>) {
        tray::shutdown();
        cx.quit();
    }

    fn start_prism_animation(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut next_delay_ms = 120u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(next_delay_ms))
                    .await;
                let res = this.update(cx, |app, cx| {
                    let is_active = app.active_tab().is_streaming
                        || !app.composer_input.read(cx).value().trim().is_empty()
                        || app.last_activity.elapsed() < Duration::from_secs(3)
                        || app.dragging_resize.is_some()
                        || app.command_palette_open
                        || app.model_picker_open;
                    if is_active {
                        app.prism_phase = (app.prism_phase + 0.014) % 1.0;
                        cx.notify();
                        40_u64
                    } else {
                        // Idle: the frozen gradient still looks right, so avoid
                        // repainting the whole window just to advance the phase.
                        // Poll slowly only to notice new activity.
                        400_u64
                    }
                });
                match res {
                    Ok(delay_ms) => next_delay_ms = delay_ms,
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    fn reload_pi_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_dir_label = pi_config::resolve_agent_dir().to_string_lossy().to_string();

        if let Ok(settings) = pi_config::load_pi_settings() {
            let model_label = format_settings_default_model(&settings);
            if !model_label.is_empty() {
                self.default_model_label = model_label;
            }
            self.default_thinking =
                parse_thinking_level(settings.default_thinking_level.as_deref());
            let proxy = settings.http_proxy.unwrap_or_default();
            self.proxy_enabled = !proxy.is_empty();
            self.proxy_url_input.update(cx, |s, cx| {
                s.set_value(proxy, window, cx);
            });
        }

        self.custom_providers = load_custom_provider_items();
        let cwd = self.active_tab().cwd.clone();
        self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
        self.reload_mcp_servers(&cwd);

        // The rift rows too: reloading only the JSON settings would leave
        // the persona list showing whatever it showed at startup, and every
        // switch there is persisted on click, so disk is the truth.
        let (prefs, bad) = pi_config::load_ui_prefs_checked(&pi_config::ui_prefs_path());
        if let Some(path) = bad {
            self.show_toast(
                format!(
                    "设置文件读不了，已备份为 {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
                true,
                cx,
            );
        } else {
            self.rift = crate::bundled_ext::RiftConfig::from_prefs(&prefs);
            self.re_handbook = prefs.re_handbook;
            self.foreign_rift_profiles = prefs
                .rift_profiles
                .iter()
                .filter(|row| crate::bundled_ext::ModelFamily::from_key(&row.family).is_none())
                .cloned()
                .collect();
            let source = self.rift.custom_source.clone();
            self.rift_source_input.update(cx, |s, cx| {
                s.set_value(source, window, cx);
            });
        }

        // after the rift reload: the plugin list labels the bundled skill pack,
        // which the switch above may have just turned on or off.
        self.reload_plugins(&cwd);
    }

    /// Re-read `<agentDir>/mcp.json` + `<cwd>/.pi/mcp.json` and keep the selection valid.
    fn reload_mcp_servers(&mut self, cwd: &Path) {
        self.mcp_entries = pi_config::load_mcp_servers_scoped(cwd);
        // `mcp_selected` holds a composite `file::name` key (a server name is not
        // unique across the global and project files), so comparing it against a
        // bare name said "gone" on every reload and reset the pane to the first
        // server — right after flipping a switch in the detail view.
        let still_there = self
            .mcp_selected
            .as_deref()
            .map(|key| {
                self.mcp_entries.iter().any(|entry| {
                    McpServerItem::selection_key(&entry.source_path.to_string_lossy(), &entry.name)
                        == key
                })
            })
            .unwrap_or(false);
        if !still_there {
            self.mcp_selected = self.mcp_entries.first().map(|entry| {
                McpServerItem::selection_key(&entry.source_path.to_string_lossy(), &entry.name)
            });
        }
        // Drop probes for servers that are gone so the detail pane stays honest.
        let names: HashSet<&str> = self.mcp_entries.iter().map(|e| e.name.as_str()).collect();
        self.mcp_probes
            .retain(|name, _| names.contains(name.as_str()));
    }

    /// Config entries -> the master-detail items the settings modal renders.
    fn mcp_items(&self) -> Vec<McpServerItem> {
        self.mcp_entries
            .iter()
            .map(|entry| McpServerItem {
                name: entry.name.clone(),
                scope: match entry.scope {
                    ResourceScope::Project => McpScope::Project,
                    ResourceScope::Global => McpScope::Global,
                },
                enabled: entry.enabled,
                transport: entry.transport().to_string(),
                command_line: entry.command_line(),
                url: entry.url.clone(),
                env_keys: entry.env_keys.clone(),
                description: entry.description.clone(),
                exposure: entry.exposure_label().to_string(),
                file_path: entry.source_path.to_string_lossy().to_string(),
                overridden: entry.overridden,
                probe: self.mcp_probes.get(&entry.name).cloned(),
            })
            .collect()
    }

    /// 重扫插件列表（盘 + `settings.json` 的 `packages`），保留选中项。
    fn reload_plugins(&mut self, cwd: &Path) {
        let previous = self.plugin_selected.clone();
        self.plugin_entries = build_plugin_items(cwd, self.re_handbook);
        let still_there = previous
            .as_deref()
            .map(|id| self.plugin_entries.iter().any(|item| item.id == id))
            .unwrap_or(false);
        if !still_there {
            self.plugin_selected = self.plugin_entries.first().map(|item| item.id.clone());
        }
    }

    fn settings_path_for(&self, scope: McpScope) -> PathBuf {
        match scope {
            McpScope::Global | McpScope::Bundled => {
                pi_config::settings_file_in(&pi_config::resolve_agent_dir())
            }
            McpScope::Project => pi_config::project_settings_file(&self.active_tab().cwd),
        }
    }

    fn active_tab(&self) -> &TabSession {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .unwrap_or(&self.tabs[0])
    }

    fn active_tab_mut(&mut self) -> &mut TabSession {
        let id = self.active_tab_id.clone();
        let idx = self.tabs.iter().position(|t| t.id == id).unwrap_or(0);
        &mut self.tabs[idx]
    }

    fn tab_by_id_mut(&mut self, tab_id: &str) -> Option<&mut TabSession> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        // The groups come from `*.jsonl` files on disk, so a folder the user
        // just opened has no group at all until pi writes its first session --
        // the click looked like it did nothing. The open tabs are the list of
        // workspaces that must be visible before any of that exists.
        let open: Vec<(String, String)> = self
            .tabs
            .iter()
            .map(|tab| {
                (
                    tab.cwd.to_string_lossy().to_string(),
                    store::project_name_for(&tab.cwd),
                )
            })
            .collect();
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let groups = store::list_all_sessions().await;
            let _ = tx.send(groups);
        });

        cx.spawn(async move |this, cx| {
            if let Ok(groups) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.project_groups = with_open_workspaces(groups, &open);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_tab_workspace(&mut self, tab_id: String, cx: &mut Context<Self>) {
        let Some(cwd) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.cwd.clone())
        else {
            return;
        };

        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let git_changes = git::inspect_changes(&cwd).await;
            let (files, truncated) = collect_workspace_files(&cwd, WORKSPACE_FILE_LIMIT);
            let _ = tx.send((git_changes, files, truncated));
        });

        cx.spawn(async move |this, cx| {
            if let Ok((git_changes, files, truncated)) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                        // Diff collapse state is a set of paths: a file that was
                        // committed, reverted or renamed must not keep its entry,
                        // or "全部收起/展开" counts paths that are not on screen.
                        let live: std::collections::HashSet<&str> =
                            git_changes.files.iter().map(|f| f.path.as_str()).collect();
                        tab.collapsed_diff_files
                            .retain(|path| live.contains(path.as_str()));
                        tab.git_changes = git_changes;
                        tab.workspace_files = files;
                        tab.workspace_files_truncated = truncated;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Open a draft in `cwd`, which may be a folder other than the active tab.
    fn open_new_session_in_folder(
        &mut self,
        cwd: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cwd.trim().is_empty() {
            self.show_toast("无法定位该文件夹，不能在此新建会话", true, cx);
            return;
        }
        let dir = PathBuf::from(cwd);
        let previous = self.active_tab().cwd.clone();
        let switched = !same_folder(&previous, &dir);
        if switched {
            // Trust banner, MCP servers and plugins all read the *active* tab's
            // cwd, so they are loaded for the new folder, not the old one.
            self.reload_mcp_servers(&dir);
            self.reload_plugins(&dir);
            self.refresh_sessions(cx);
        }
        self.open_new_tab(dir, window, cx);
        if switched {
            self.refresh_project_trust();
        }
    }

    /// Drop a tab, its extension dialog and its child process. The last tab
    /// stays: a window with no session has no composer to type in.
    fn close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            return;
        }
        let Some(pos) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let removed = self.tabs.remove(pos);
        // Reading positions are banked by tab id: a closed tab's entry would
        // sit there forever, and if the list still thought that tab was the
        // current one, the next switch would bank under it again.
        self.chat_scroll_memory.remove(id);
        if self.chat_scroll_tab.as_deref() == Some(id) {
            self.chat_scroll_tab = None;
        }
        self.retire_tab(removed);
        if self.active_tab_id == id {
            let next_idx = pos.min(self.tabs.len() - 1);
            self.active_tab_id = self.tabs[next_idx].id.clone();
            // Same reason as `SelectTab`: the tree belongs to the session, and
            // closing a tab switches to another one.
            if self.inspector_tab == InspectorTab::Tree {
                self.refresh_tree(cx);
            }
        }
        cx.notify();
    }

    /// Let go of everything a tab owns once it stops being on screen.
    ///
    /// Shared by closing and by handing the tab to another session: both drop a
    /// `TabSession` while an extension may be waiting on its dialog and a `pi`
    /// child may still be running.
    fn retire_tab(&mut self, removed: TabSession) {
        // The dialog goes away with the tab; the extension that asked must not
        // be left waiting for an answer that can never arrive.
        if let (Some(dialog), Some(client)) = (&removed.active_extension_dialog, &removed.client) {
            let resp = ExtensionUiResponse::cancel(dialog.request_id().to_string());
            let client = client.clone();
            self.tokio_rt.spawn(async move {
                let _ = client.send_extension_ui_response(resp).await;
            });
        }
        if let Some(client) = removed.client {
            self.tokio_rt.spawn(async move {
                let _ = client.shutdown().await;
            });
        }
    }

    /// Open a brand-new live session tab in `cwd`.
    fn open_new_tab(&mut self, cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Every blank tab looks the same -- same title, same empty transcript,
        // no session file -- so clicking 新建会话 twice produced two of them and
        // the button appeared to do nothing. Keep the one that is already there
        // until somebody actually talks in it.
        if let Some(id) = blank_draft_for(&self.tabs, &cwd) {
            self.active_tab_id = id;
            if self.inspector_tab == InspectorTab::Tree {
                self.refresh_tree(cx);
            }
            // Landing on the draft is invisible when it is already the tab on
            // screen, so the caret is what says the click was taken: nothing
            // else changes, and typing goes where the user meant it to.
            self.focus_composer(window, cx);
            cx.notify();
            return;
        }
        let tab = TabSession::new_draft(
            cwd.clone(),
            &self.default_model_label,
            self.default_thinking,
        );
        let id = tab.id.clone();
        self.tabs.push(tab);
        self.active_tab_id = id.clone();
        self.connect_tab_rpc(id.clone(), cx);
        self.refresh_tab_workspace(id, cx);
        self.focus_composer(window, cx);
        // Opening a workspace means leaving the one you were in. An untouched
        // draft somewhere else is not a tab, it is the empty state of a folder
        // nobody is working in any more -- and two identical 新建会话 tabs is
        // what made "opened a project" look like "opened a project twice".
        let left_behind: Vec<String> = self
            .tabs
            .iter()
            .filter(|tab| tab.is_blank_draft() && !same_folder(&tab.cwd, &cwd))
            .map(|tab| tab.id.clone())
            .collect();
        for stale in left_behind {
            self.close_tab(&stale, cx);
        }
        self.refresh_sessions(cx);
        cx.notify();
    }

    fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });
    }

    /// Ask the shell for a folder, then work in it.
    ///
    /// Until this existed the only workspace the client ever knew was the
    /// directory it happened to be launched from; opening another project meant
    /// quitting and starting it there again.
    fn pick_project_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("打开项目".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let dir = match picked.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                // `None` is the dialog being cancelled, which is not an error.
                Ok(Ok(None)) => None,
                Ok(Err(err)) => {
                    let _ = this.update_in(cx, |app, _, cx| {
                        app.show_toast(format!("打开目录选择器失败：{err}"), true, cx);
                    });
                    return;
                }
                Err(err) => {
                    let _ = this.update_in(cx, |app, _, cx| {
                        app.show_toast(format!("目录选择器没有回应：{err}"), true, cx);
                    });
                    return;
                }
            };
            let Some(dir) = dir else { return };
            let _ = this.update_in(cx, |app, window, cx| app.open_project(dir, window, cx));
        })
        .detach();
    }

    /// Switch to the project at `dir`, refreshing everything that is scoped to
    /// a folder before the tab using it is on screen.
    fn open_project(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !dir.is_dir() {
            self.show_toast(format!("目录不存在：{}", dir.display()), true, cx);
            return;
        }
        // A project that is already open is a switch, not a request for one
        // more tab in it. A draft does not count: it is where 新建会话 lands.
        let existing = self
            .tabs
            .iter()
            .find(|tab| !tab.is_blank_draft() && same_folder(&tab.cwd, &dir))
            .map(|tab| tab.id.clone());
        if let Some(id) = existing {
            self.active_tab_id = id;
            self.reload_mcp_servers(&dir);
            self.reload_plugins(&dir);
            self.refresh_sessions(cx);
            self.refresh_project_trust();
            self.focus_composer(window, cx);
            cx.notify();
            return;
        }
        self.open_new_session_in_folder(dir.to_string_lossy().to_string(), window, cx);
    }

    /// Focus the tab already showing `session_path`, or open it as a new tab.
    /// Show a historical session in the tab that is on screen.
    ///
    /// Browsing the sidebar used to open one tab per click, which left a strip
    /// of near-identical tabs behind after a few lookups. A session now takes
    /// over the tab the reader is looking at; 新建会话 is still what asks for
    /// another one.
    fn open_session_tab(&mut self, cwd: PathBuf, session_path: PathBuf, cx: &mut Context<Self>) {
        // Sessions written before pi recorded a cwd are grouped by their
        // `encoded_dir`, which cannot be decoded back into a path. Opening one
        // with an empty cwd produced a tab whose `pi` child could never start
        // (nothing to pass as `--cwd`) and whose workspace pane was empty. Fall
        // back to whatever is on screen instead.
        let cwd = if cwd.as_os_str().is_empty() {
            self.active_tab().cwd.clone()
        } else {
            cwd
        };
        if let Some(existing) = self
            .tabs
            .iter()
            .find(|t| t.session_path.as_ref() == Some(&session_path))
        {
            self.active_tab_id = existing.id.clone();
            cx.notify();
            return;
        }

        // The tab shows a placeholder title at once: parsing a session file and
        // reading its transcript are disk-bound and used to run inline, freezing
        // the window for as long as the biggest session took.
        let mut tab = TabSession::new(
            cwd,
            "历史会话".to_string(),
            Some(session_path.clone()),
            &self.default_model_label,
            self.default_thinking,
        );
        let Some(pos) = self
            .tabs
            .iter()
            .position(|tab| tab.id == self.active_tab_id)
        else {
            return;
        };
        tab.loading = true;
        // A turn in flight is not a tab to be replaced: the child process *is*
        // the reply, and shutting it down to show another session silently
        // throws away everything the model had written so far. Put the history
        // session beside it and leave that turn running.
        let id = if self.tabs[pos].carries_unsaved_work() {
            let id = tab.id.clone();
            self.tabs.push(tab);
            self.active_tab_id = id.clone();
            id
        } else {
            // Keep the id: the reading position is banked by tab id, and a new
            // one would make the list treat this as a tab switch for a row that
            // never moved. The banked position itself belonged to the session
            // that just left, so it goes.
            tab.id = self.tabs[pos].id.clone();
            // ...and the connect epoch with it. The id is what a notification
            // loop is matched against, so a fresh counter would restart the
            // numbering at one: the child that just left is still running its
            // loop with an epoch of one, and its `Disconnected` would then pass
            // the guard, clear the *new* client and send the app into a
            // reconnect of its own.
            tab.connect_epoch = self.tabs[pos].connect_epoch;
            let id = tab.id.clone();
            self.chat_scroll_memory.remove(&id);
            let replaced = std::mem::replace(&mut self.tabs[pos], tab);
            self.retire_tab(replaced);
            id
        };
        self.active_tab_id = id.clone();
        self.connect_tab_rpc(id.clone(), cx);
        self.refresh_tab_workspace(id.clone(), cx);
        // The tree pane belongs to the session that was on screen.
        if self.inspector_tab == InspectorTab::Tree {
            self.refresh_tree(cx);
        }
        cx.notify();

        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let path_for_read = session_path.clone();
        rt.spawn(async move {
            let title =
                store::parse_session_file(&path_for_read).map(|s| s.display_title().to_string());
            let preview = load_session_preview_messages(&path_for_read);
            let _ = tx.send((title, preview));
        });
        cx.spawn(async move |this, cx| {
            let Ok((title, preview)) = rx.await else {
                // The reader died before it could answer; the skeleton must
                // still give up, or the tab is stuck on it forever.
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.tab_by_id_mut(&id) {
                        if tab.session_path.as_ref() == Some(&session_path) {
                            tab.loading = false;
                            cx.notify();
                        }
                    }
                });
                return;
            };
            let _ = this.update(cx, |app, cx| {
                let Some(tab) = app.tab_by_id_mut(&id) else {
                    return;
                };
                // The tab now holds whichever session was opened next, so a
                // slower read must not paste this session's title or transcript
                // over that one.
                if tab.session_path.as_ref() != Some(&session_path) {
                    return;
                }
                if let Some(title) = title {
                    if tab.title == "历史会话" {
                        tab.title = title;
                    }
                }
                // `connect_tab_rpc` replays the authoritative transcript; the
                // local preview only fills the gap before that lands.
                if tab.messages.is_empty() {
                    tab.messages.replace(preview);
                }
                tab.loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn reconnect_active_tab(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.active_tab_id.clone();
        self.reconnect_tab(tab_id, cx);
    }

    /// Manual recovery: tear down the current child (if any) and spawn a new one.
    fn reconnect_tab(&mut self, tab_id: String, cx: &mut Context<Self>) {
        let old_client = if let Some(tab) = self.tab_by_id_mut(&tab_id) {
            tab.reconnect_attempt = 0;
            end_stream(tab);
            tab.messages.push(ChatItem::SystemNotice {
                id: Uuid::new_v4().to_string(),
                text: "正在重启 pi --mode rpc…".to_string(),
                is_error: false,
            });
            tab.client.take()
        } else {
            None
        };

        match old_client {
            // The replacement must not start while the old child may still be
            // writing this session's JSONL: both would append to the same
            // `--session` file. Spawn only after the old one is gone.
            Some(client) => {
                cx.spawn(async move |this, cx| {
                    client.shutdown().await;
                    let _ = this.update(cx, |app, cx| app.connect_tab_rpc(tab_id, cx));
                })
                .detach();
            }
            None => self.connect_tab_rpc(tab_id, cx),
        }
    }

    /// Auto-reconnect with capped exponential backoff after an unexpected drop.
    fn schedule_reconnect(&mut self, tab_id: String, cx: &mut Context<Self>) {
        const MAX_ATTEMPTS: u32 = 3;

        let Some(attempt) = self.tab_by_id_mut(&tab_id).map(|tab| {
            tab.reconnect_attempt = tab.reconnect_attempt.saturating_add(1);
            tab.reconnect_attempt
        }) else {
            return;
        };

        if attempt > MAX_ATTEMPTS {
            if let Some(tab) = self.tab_by_id_mut(&tab_id) {
                tab.reconnect_attempt = 0;
                tab.messages.push(ChatItem::SystemNotice {
                    id: Uuid::new_v4().to_string(),
                    text: "自动重连失败。请在命令面板执行「重连 RPC」，或点击侧边栏底部状态重试。"
                        .to_string(),
                    is_error: true,
                });
            }
            self.show_toast("RPC 自动重连失败", true, cx);
            return;
        }

        let delay_ms = 800u64 * u64::from(attempt).max(1);
        self.show_toast(
            format!(
                "RPC 已断开，{:?}s 后重连（{}/{}）",
                delay_ms / 1000,
                attempt,
                MAX_ATTEMPTS
            ),
            true,
            cx,
        );

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update(cx, |app, cx| {
                let still_offline = app
                    .tabs
                    .iter()
                    .any(|t| t.id == tab_id && t.client.is_none() && !t.connecting);
                if still_offline {
                    app.connect_tab_rpc(tab_id.clone(), cx);
                }
            });
        })
        .detach();
    }

    /// Re-read token / context-usage numbers for `tab_id`.
    fn refresh_tab_stats(&mut self, tab_id: String, cx: &mut Context<Self>) {
        let Some(client) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.client.clone())
        else {
            return;
        };
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.get_session_stats().await.ok());
        });

        cx.spawn(async move |this, cx| {
            if let Ok(Some(stats)) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                        apply_session_stats(tab, &stats);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Replace the local transcript with the session's authoritative messages.
    fn reload_tab_messages(&mut self, tab_id: String, cx: &mut Context<Self>) {
        let Some(client) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.client.clone())
        else {
            return;
        };
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(
                client
                    .get_messages()
                    .await
                    .ok()
                    .map(|raw| chat_items_from_rpc_messages(&raw)),
            );
        });

        cx.spawn(async move |this, cx| {
            if let Ok(Some(items)) = rx.await {
                if items.is_empty() {
                    return;
                }
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                        tab.messages.replace(items);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Pull the forkable user messages for the command palette.
    fn refresh_fork_points(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.fork_points.clear();
            return;
        };
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.request(RpcCommand::GetForkMessages).await.ok());
        });

        cx.spawn(async move |this, cx| {
            let Ok(Some(resp)) = rx.await else {
                return;
            };
            let Ok(data) = resp.parse_data::<ForkMessagesData>() else {
                return;
            };
            let points: Vec<CommandPaletteForkPoint> = data
                .messages
                .into_iter()
                .rev()
                .take(12)
                .enumerate()
                .map(|(idx, m)| {
                    let title = preview_text(&m.text, 64);
                    CommandPaletteForkPoint {
                        entry_id: m.entry_id,
                        title: if title.is_empty() {
                            "（空消息）".to_string()
                        } else {
                            title
                        },
                        subtitle: format!("分叉点 #{}", idx + 1),
                    }
                })
                .collect();
            let _ = this.update(cx, |app, cx| {
                app.fork_points = points;
                cx.notify();
            });
        })
        .detach();
    }

    /// Pull the session branch tree for the inspector "Tree" tab.
    fn refresh_tree(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.active_tab_id.clone();
        let Some(client) = self.active_tab().client.clone() else {
            if let Some(tab) = self.tab_by_id_mut(&tab_id) {
                tab.tree_rows.clear();
            }
            cx.notify();
            return;
        };
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.request(RpcCommand::GetTree).await.ok());
        });
        let tab_id = tab_id.clone();

        cx.spawn(async move |this, cx| {
            let Ok(Some(resp)) = rx.await else {
                return;
            };
            let Ok(data) = resp.parse_data::<TreeData>() else {
                return;
            };
            let rows = flatten_session_tree(&data.tree, data.leaf_id.as_deref());
            let _ = this.update(cx, |app, cx| {
                if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                    tab.tree_rows = rows;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fork the active session at a specific entry id and reload the transcript.
    fn fork_from_entry(&mut self, entry_id: String, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.show_toast("RPC 未连接，无法分叉会话", true, cx);
            return;
        };
        let tab_id = self.active_tab_id.clone();
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(
                client
                    .request(RpcCommand::Fork { entry_id })
                    .await
                    .map(|_| ()),
            );
        });
        self.show_toast("正在从该处分叉会话…", false, cx);

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok(()) => {
                        app.reload_tab_messages(tab_id.clone(), cx);
                        app.refresh_tab_stats(tab_id, cx);
                        // The fork replaced the session: its tree is a different
                        // tree from the one the row came from.
                        if app.inspector_tab == InspectorTab::Tree {
                            app.refresh_tree(cx);
                        }
                        app.show_toast("已从所选条目创建会话分支", false, cx);
                    }
                    Err(err) => {
                        app.show_toast(format!("分叉失败：{}", err), true, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Run a `!command` in the tab's workspace via the RPC `bash` command.
    fn run_bash(&mut self, command: String, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.show_toast("RPC 未连接，无法执行命令", true, cx);
            return;
        };
        let tab_id = self.active_tab_id.clone();
        if let Some(tab) = self.tab_by_id_mut(&tab_id) {
            tab.messages.push(ChatItem::User {
                id: Uuid::new_v4().to_string(),
                text: format!("!{}", command),
                images: Vec::new(),
                timestamp: None,
            });
        }

        let cmd = command.clone();
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(
                // No deadline: the response carries the output, and a long
                // `!npm test` must not be badged as failed while it runs.
                client
                    .request_typed_with_timeout::<BashResult>(
                        RpcCommand::Bash {
                            command,
                            exclude_from_context: Some(false),
                        },
                        None,
                    )
                    .await,
            );
        });

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok(res) => {
                        let mut text = if res.output.trim().is_empty() {
                            "(无输出)".to_string()
                        } else {
                            res.output
                        };
                        if let Some(code) = res.exit_code {
                            text.push_str(&format!("\n[exit {}]", code));
                        }
                        if res.cancelled {
                            text.push_str("\n[已取消]");
                        }
                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                            tab.messages.push(ChatItem::SystemNotice {
                                id: Uuid::new_v4().to_string(),
                                text,
                                is_error: res.exit_code.map(|c| c != 0).unwrap_or(false),
                            });
                        }
                        app.refresh_tab_stats(tab_id.clone(), cx);
                        cx.notify();
                    }
                    Err(err) => {
                        app.show_toast(format!("命令执行失败：{}", err), true, cx);
                    }
                });
            } else {
                let _ = this.update(cx, |app, cx| {
                    app.show_toast(format!("命令未完成：{}", cmd), true, cx);
                });
            }
        })
        .detach();
    }

    /// Persist theme / font scale / panel widths / persona rows to `desktop-ui.json`.
    fn persist_ui_prefs(&self, cx: &mut Context<Self>) {
        let prefs = UiPreferences {
            dark_mode: is_dark_mode(cx),
            font_scale: self.ui_font_scale.as_key().to_string(),
            sidebar_width: Some(self.sidebar_width),
            inspector_width: Some(self.inspector_width),
            rift_enabled: self.rift.enabled,
            rift_source: self.rift.custom_source.clone(),
            rift_scope: self.rift.scope_text(),
            rift_normalize: self.rift.normalize,
            rift_anchor: self.rift.anchor,
            re_handbook: self.re_handbook,
            close_action: self.close_action,
            rift_profiles: self
                .rift
                .bindings
                .iter()
                .map(|row| RiftProfilePref {
                    family: row.family.key().to_string(),
                    enabled: row.enabled,
                    persona: row.persona.clone(),
                })
                .chain(self.foreign_rift_profiles.iter().cloned())
                .collect(),
        };
        if let Err(err) = pi_config::save_ui_prefs(&prefs) {
            warn!(error = %err, "failed to persist desktop UI preferences");
        }
    }

    fn connect_tab_rpc(&mut self, tab_id: String, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        let cwd = tab.cwd.clone();
        let session_path = tab.session_path.clone();
        tab.connect_epoch = tab.connect_epoch.wrapping_add(1);
        tab.connecting = true;
        let epoch = tab.connect_epoch;

        let rt = self.tokio_rt.clone();
        let (init_tx, init_rx) = tokio::sync::oneshot::channel();
        let (notif_tx, mut notif_rx) = tokio::sync::mpsc::unbounded_channel::<RpcNotification>();

        // Resolve the bundled extension before moving into the async block:
        // the file is written on demand and the env tells it how to boot.
        let rift_cfg = self.rift.clone();
        let mut extra_args = crate::bundled_ext::rift_extension_args(rift_cfg.enabled);
        // Both are written on demand; an unwritable agent dir would otherwise
        // fail silently and the session would just look "off".
        if rift_cfg.enabled && extra_args.is_empty() {
            self.show_toast(
                "内置破甲没能写入磁盘，本会话没有 /rift（检查 agent 目录是否可写）",
                true,
                cx,
            );
        }
        // The handbook is an independent decision: a session can have the
        // persona off and the skills on, or the other way round.
        let skill_args = crate::bundled_skills::re_handbook_args(self.re_handbook);
        if self.re_handbook && skill_args.is_empty() {
            self.show_toast(
                "内置逆向手册没能写入磁盘，本会话没有技能包（检查 agent 目录是否可写）",
                true,
                cx,
            );
        }
        extra_args.extend(skill_args);
        // The handbook tells the model to check the environment before it
        // starts. A model that cannot run that check writes the output it
        // expects, so the client probes PATH itself and hands over the answer:
        // the same line the 插件 page shows, as a system-prompt addendum. Only
        // while the handbook is on — without it the line is noise.
        if self.re_handbook {
            // Scan here, per spawn, not on first use: the cached answer was
            // decided once per client process, so a tool installed after launch
            // stayed "missing" in the system prompt of every new session, and the
            // addendum told the model not to check for itself.
            if let Some(line) = crate::bundled_tools::addendum(&crate::bundled_tools::refresh()) {
                extra_args.push("--append-system-prompt".to_string());
                extra_args.push(line);
            }
        }
        let rift_env = if rift_cfg.enabled {
            rift_cfg.child_env()
        } else {
            Vec::new()
        };

        rt.spawn(async move {
            let options = SpawnOptions {
                cwd: Some(cwd.clone()),
                session_path,
                // rift ships with the client. It registers `/rift`, which is
                // deliberately not the upstream's `/purge`; the name this
                // session really got is still resolved from `get_commands`
                // (see `rift_invocation`) rather than assumed.
                extra_args,
                extra_env: rift_env,
                runtime: None,
            };

            match RpcClient::spawn(options, RpcClientConfig::default()) {
                Ok(client) => {
                    let client = Arc::new(client);
                    let mut rx = client.subscribe();

                    // Each of these can fail on its own, and an empty result after
                    // a failure looks exactly like an empty session or an empty
                    // model list. Collect the names so the tab can say which
                    // reads came back empty-handed.
                    let mut unread: Vec<&'static str> = Vec::new();
                    let state = match client.get_state().await {
                        Ok(v) => Some(v),
                        Err(_) => {
                            unread.push("会话状态");
                            None
                        }
                    };
                    let models = match client.get_available_models().await {
                        Ok(v) => v,
                        Err(_) => {
                            unread.push("模型列表");
                            Vec::new()
                        }
                    };
                    let commands = match client.get_commands().await {
                        Ok(v) => v,
                        Err(_) => {
                            unread.push("命令列表");
                            Vec::new()
                        }
                    };
                    let stats = client.get_session_stats().await.ok();
                    // Turning the stored messages into rows is the expensive
                    // half of opening a big session: thousands of calls, each
                    // with its arguments pretty-printed and its result
                    // formatted. It happens here so the swap on the UI thread
                    // is just a move.
                    let items = match client.get_messages().await {
                        Ok(v) => chat_items_from_rpc_messages(&v),
                        Err(_) => {
                            unread.push("历史消息");
                            Vec::new()
                        }
                    };

                    let _ =
                        init_tx.send(Ok((client, state, models, commands, stats, items, unread)));

                    loop {
                        match rx.recv().await {
                            Ok(notif) => {
                                let is_disc = matches!(notif, RpcNotification::Disconnected);
                                if notif_tx.send(notif).is_err() || is_disc {
                                    break;
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                                warn!(skipped, "RPC notification receiver lagged");
                            }
                            Err(broadcast::error::RecvError::Closed) => {
                                let _ = notif_tx.send(RpcNotification::Disconnected);
                                break;
                            }
                        }
                    }
                }
                Err(err) => {
                    let _ = init_tx.send(Err(err.to_string()));
                }
            }
        });

        let tab_id_init = tab_id.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(result) = init_rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok((client, state, models, commands, stats, items, unread)) => {
                        // A newer connect superseded this one; dropping `client`
                        // here kills its child instead of leaving two on the tab.
                        let current = app
                            .tab_by_id_mut(&tab_id_init)
                            .map(|tab| tab.connect_epoch == epoch)
                            .unwrap_or(false);
                        if !current {
                            return;
                        }
                        if let Some(tab) = app.tab_by_id_mut(&tab_id_init) {
                            tab.connecting = false;
                        }
                        if !models.is_empty() {
                            app.available_models = models;
                        }
                        // pi creates the session file during the handshake, and
                        // that is the moment a folder becomes a sidebar group.
                        let mut new_session_file = false;
                        if let Some(tab) = app.tab_by_id_mut(&tab_id_init) {
                            tab.client = Some(client);
                            tab.slash_commands = commands;
                            tab.reconnect_attempt = 0;
                            end_stream(tab);
                            // New process: session_start has already reset the
                            // extension to its boot state (env, or off).
                            tab.rift_state = RiftState::Off;
                            tab.rift_persona = None;
                            tab.rift_pending_spec = None;
                            tab.rift_requested = None;
                            tab.rift_status_text = None;
                            tab.rift_status_busy = false;
                            tab.rift_status_pending = false;
                            if let Some(st) = state {
                                tab.is_streaming = st.is_streaming;
                                tab.thinking_level = st.thinking_level;
                                if let Some(m) = st.model {
                                    tab.model_label = format!("{}/{}", m.provider, m.id);
                                }
                                if let Some(name) = st.session_name {
                                    if !name.is_empty() {
                                        tab.title = name;
                                    }
                                }
                                if let Some(path) = st.session_file {
                                    if !path.is_empty() {
                                        new_session_file =
                                            new_session_file || tab.session_path.is_none();
                                        tab.session_path = Some(PathBuf::from(path));
                                    }
                                }
                            }
                            if let Some(s) = stats {
                                apply_session_stats(tab, &s);
                            }
                            // Reconnect / cold start: replace any jsonl preview with
                            // the authoritative transcript from the live session.
                            if !items.is_empty() {
                                tab.messages.replace(items);
                            }
                            tab.loading = false;
                        }
                        // Unconditional: when `get_state` fails, the label the tab
                        // already had is still the best guess, and the child was
                        // just born — skipping the re-match would leave the chip
                        // and the running prompt disagreeing.
                        app.sync_session_rift(&tab_id_init, cx);
                        // pi writes the session file during the handshake, which is
                        // the moment the folder becomes a group in the sidebar.
                        if new_session_file {
                            app.refresh_sessions(cx);
                        }
                        if !unread.is_empty() {
                            app.show_toast(
                                format!("已连接 pi，但读取{}失败", unread.join("、")),
                                true,
                                cx,
                            );
                        }
                        // A switch parked because the previous child had an
                        // older model list: this one read models.json at spawn,
                        // so the retry is the first attempt that can see it.
                        let pending = app
                            .tab_by_id_mut(&tab_id_init)
                            .and_then(|tab| tab.pending_model_switch.take());
                        if let Some((provider, model_id)) = pending {
                            app.switch_tab_model(
                                tab_id_init.clone(),
                                provider,
                                model_id,
                                false,
                                cx,
                            );
                        }
                        cx.notify();
                    }
                    Err(err) => {
                        error!(error = %err, "failed to spawn pi --mode rpc");
                        app.status_toast = Some((format!("RPC error: {}", err), true));
                        if let Some(tab) = app.tab_by_id_mut(&tab_id_init) {
                            if tab.connect_epoch != epoch {
                                return;
                            }
                            tab.connecting = false;
                            tab.loading = false;
                            // No child, so nothing can apply a parked switch.
                            tab.pending_model_switch = None;
                            tab.messages.push(ChatItem::SystemNotice {
                                id: Uuid::new_v4().to_string(),
                                text: format!("Could not start pi --mode rpc: {}", err),
                                is_error: true,
                            });
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(notif) = std::future::poll_fn(|cx| notif_rx.poll_recv(cx)).await {
                let updated = this.update(cx, |app, cx| {
                    app.handle_rpc_notification(&tab_id, epoch, notif, cx);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_rpc_notification(
        &mut self,
        tab_id: &str,
        epoch: u64,
        notif: RpcNotification,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab_by_id_mut(tab_id) else {
            return;
        };
        // Notifications from a superseded child must not touch the live tab: a
        // stale `Disconnected` used to clear the *current* client and schedule
        // yet another spawn.
        if tab.connect_epoch != epoch {
            return;
        }

        let mut seeded = false;
        match notif {
            RpcNotification::Disconnected => {
                end_stream(tab);
                tab.client = None;
                tab.messages.push(ChatItem::SystemNotice {
                    id: Uuid::new_v4().to_string(),
                    text: "pi RPC 子进程已断开，正在尝试自动重连…".to_string(),
                    is_error: true,
                });
                self.schedule_reconnect(tab_id.to_string(), cx);
            }
            // A response whose id no longer has a waiter: either the request
            // already timed out (harmless) or the ids never matched, which
            // would make every call hang until its timeout. Log the id so the
            // second case is visible instead of silent.
            RpcNotification::UncorrelatedResponse(resp) => {
                debug!(id = ?resp.id, "response with no matching request");
            }
            RpcNotification::ExtensionUiRequest(req) => match req {
                ExtensionUiRequest::Select {
                    id, title, options, ..
                } => {
                    tab.active_extension_dialog =
                        Some(ActiveExtensionDialog::Select { id, title, options });
                }
                ExtensionUiRequest::Confirm {
                    id, title, message, ..
                } => {
                    tab.active_extension_dialog =
                        Some(ActiveExtensionDialog::Confirm { id, title, message });
                }
                ExtensionUiRequest::Input {
                    id,
                    title,
                    placeholder,
                    ..
                } => {
                    let placeholder = placeholder.unwrap_or_default();
                    tab.active_extension_dialog = Some(ActiveExtensionDialog::Input {
                        id,
                        title,
                        placeholder: placeholder.clone(),
                    });
                    // Every dialog shares one input buffer. Without seeding it,
                    // a request carrying a placeholder shows an empty box, and an
                    // `editor` request carrying a prefill shows an empty box too
                    // — submitting that wipes the extension's own content. The
                    // seed is applied in `render`, which has a `Window`.
                    tab.extension_seed = Some(ExtensionSeed {
                        value: String::new(),
                        placeholder,
                    });
                    seeded = true;
                }
                ExtensionUiRequest::Editor { id, title, prefill } => {
                    let prefill = prefill.unwrap_or_default();
                    tab.active_extension_dialog = Some(ActiveExtensionDialog::Editor {
                        id,
                        title,
                        prefill: prefill.clone(),
                    });
                    tab.extension_seed = Some(ExtensionSeed {
                        value: prefill,
                        placeholder: String::new(),
                    });
                    seeded = true;
                }
                ExtensionUiRequest::Notify {
                    message,
                    notify_type,
                    ..
                } => {
                    let is_err = matches!(notify_type, Some(crate::rpc::NotifyType::Error));
                    let status = parse_rift_status(&message);
                    if let Some(status) = &status {
                        tab.apply_rift_state(RiftState::from_state(&status.state));
                        tab.rift_requested = None;
                        tab.rift_status_text = Some(status.human.clone());
                        tab.rift_status_busy = false;
                        tab.rift_status_pending = false;
                    }
                    // Status reports belong in the panel. A toast for them never
                    // auto-dismissed and sat on screen for the whole session.
                    // Everything else (bad persona path, empty file, …) must
                    // reach the user.
                    // A refused persona switch answers with a plain error
                    // notify, not a status line: the child keeps its previous
                    // source and stays off. Record the spec it refused so the
                    // next sync retries it only if the wanted spec changed, and
                    // never mistake "on" for "that persona is now applied".
                    if is_err && status.is_none() && tab.rift_requested.is_some() {
                        // Refused: the child keeps the source it already had and
                        // goes on rewriting prompts with it, so neither the state
                        // nor the applied persona changes here. Only the refused
                        // spec is remembered, so it is retried when the wanted
                        // persona actually changes.
                        tab.rift_failed_spec = tab.rift_pending_spec.take();
                        tab.rift_requested = None;
                        tab.rift_status_busy = false;
                        tab.rift_status_pending = false;
                    }
                    if status.is_none() || is_err {
                        self.show_toast(message, is_err, cx);
                    }
                }
                ExtensionUiRequest::SetTitle { title, .. } => {
                    tab.title = title;
                }
                ExtensionUiRequest::SetStatus {
                    status_key,
                    status_text,
                    ..
                } => {
                    if status_key == crate::bundled_ext::RIFT_STATUS_KEY {
                        // The extension answers every paint with `on`, `bare`
                        // or `off`; that is the whole wire protocol, no text
                        // parsing. `bare` is active, just without a persona.
                        let state = status_text.as_deref().unwrap_or("off");
                        tab.apply_rift_state(RiftState::from_state(state));
                        tab.rift_requested = None;
                    } else if let Some(txt) = status_text {
                        self.status_toast = Some((format!("{}: {}", status_key, txt), false));
                    }
                }
                ExtensionUiRequest::SetWidget { .. } | ExtensionUiRequest::SetEditorText { .. } => {
                }
            },
            RpcNotification::Event(event) => match event {
                AgentEvent::AgentStart { .. } => {
                    tab.is_streaming = true;
                    tab.stream_tool_slots.clear();
                    tab.thinking_started_at = None;
                    // One assistant message per step: the run may already be
                    // open, and then this start is its next step.
                    ensure_streaming_assistant(tab);
                }
                AgentEvent::MessageUpdate {
                    assistant_message_event,
                    ..
                } => {
                    if let AssistantMessageEvent::Error { reason, .. } = assistant_message_event {
                        // The notice lands after the bubble, so stopping the
                        // spinner has to happen on the bubble itself first —
                        // otherwise it spins forever with no message actions.
                        end_stream(tab);
                        tab.messages.push(ChatItem::SystemNotice {
                            id: Uuid::new_v4().to_string(),
                            text: format!("Model error: {}", reason),
                            is_error: true,
                        });
                        return;
                    }

                    ensure_streaming_assistant(tab);
                    let live_id = tab.streaming_msg_id.clone();
                    // The guard borrows this handle, not the tab: the handler
                    // below keeps writing to other tab fields.
                    let transcript = tab.messages.clone();
                    let mut rows = transcript.borrow_mut();
                    let Some(ChatItem::Assistant { steps, text, .. }) =
                        live_assistant_in(&mut rows, live_id.as_deref())
                    else {
                        return;
                    };

                    match assistant_message_event {
                        AssistantMessageEvent::ThinkingStart { .. } => {
                            tab.thinking_started_at = Some(Instant::now());
                            open_thinking_step(steps);
                        }
                        AssistantMessageEvent::ThinkingDelta { delta, .. } => {
                            tab.thinking_started_at.get_or_insert_with(Instant::now);
                            note_streamed_chars(tab, &delta);
                            open_thinking_step(steps).text.push_str(&delta);
                        }
                        AssistantMessageEvent::ThinkingEnd { content, .. } => {
                            let elapsed = tab
                                .thinking_started_at
                                .take()
                                .map(|t| t.elapsed().as_secs_f32());
                            let tb = open_thinking_step(steps);
                            if tb.text.is_empty() && !content.is_empty() {
                                tb.text = content;
                            }
                            tb.is_streaming = false;
                            tb.duration_secs = elapsed;
                        }
                        AssistantMessageEvent::TextStart { .. } => {
                            if !text.is_empty() && !text.ends_with('\n') {
                                text.push_str("\n\n");
                            }
                        }
                        AssistantMessageEvent::TextDelta { delta, .. } => {
                            note_streamed_chars(tab, &delta);
                            text.push_str(&delta);
                        }
                        AssistantMessageEvent::TextEnd { content, .. } => {
                            if text.is_empty() && !content.is_empty() {
                                *text = content;
                            }
                        }
                        AssistantMessageEvent::ToolcallStart {
                            content_index,
                            id,
                            tool_name,
                        } => {
                            let tc_id = id.unwrap_or_else(|| format!("stream-tc-{content_index}"));
                            let tc_name = tool_name.unwrap_or_else(|| "tool".to_string());
                            // Record the content-index -> id mapping first so every
                            // later delta lands in this call deterministically.
                            tab.stream_tool_slots.insert(content_index, tc_id.clone());
                            add_tool_step(steps, &tc_id, &tc_name);
                        }
                        AssistantMessageEvent::ToolcallDelta {
                            content_index,
                            delta,
                        } => {
                            let slot_id = tab
                                .stream_tool_slots
                                .get(&content_index)
                                .cloned()
                                .unwrap_or_else(|| format!("stream-tc-{content_index}"));
                            // Deltas before a matching start event: create the
                            // placeholder once, keyed by this content index.
                            if tool_step_mut(steps, &slot_id).is_none() {
                                tab.stream_tool_slots.insert(content_index, slot_id.clone());
                            }
                            note_streamed_chars(tab, &delta);
                            add_tool_step(steps, &slot_id, "tool")
                                .args_pretty
                                .push_str(&delta);
                        }
                        AssistantMessageEvent::ToolcallEnd {
                            content_index,
                            tool_call,
                        } => {
                            let slot_id = tab
                                .stream_tool_slots
                                .get(&content_index)
                                .cloned()
                                .unwrap_or_else(|| format!("stream-tc-{content_index}"));
                            let real_id = tool_call
                                .get("id")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            let real_name = tool_call
                                .get("name")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string());
                            let args_val = tool_call
                                .get("arguments")
                                .or_else(|| tool_call.get("args"))
                                .cloned();

                            if tool_step_mut(steps, &slot_id).is_none()
                                && real_id
                                    .as_deref()
                                    .is_none_or(|rid| tool_step_mut(steps, rid).is_none())
                            {
                                // No slot at all (e.g. after a reconnect): never drop
                                // the tool call, materialise it from the end event.
                                add_tool_step(
                                    steps,
                                    real_id.as_deref().unwrap_or(&slot_id),
                                    real_name.as_deref().unwrap_or("tool"),
                                );
                            }
                            let landed = steps.iter_mut().find_map(|step| match step {
                                TurnStep::Tool(tc)
                                    if tc.id == slot_id
                                        || real_id.as_deref().is_some_and(|rid| tc.id == rid) =>
                                {
                                    Some(tc)
                                }
                                _ => None,
                            });
                            let Some(tc) = landed else {
                                return;
                            };
                            if let Some(rid) = real_id {
                                tc.id = rid;
                            }
                            if let Some(rname) = real_name {
                                tc.name = rname;
                            }
                            if let Some(args) = args_val {
                                tc.args_pretty = serde_json::to_string_pretty(&args)
                                    .unwrap_or_else(|_| tc.args_pretty.clone());
                                tc.args_summary = summarize_args(&args);
                            }
                            let final_id = tc.id.clone();
                            tab.stream_tool_slots.insert(content_index, final_id);
                        }
                        AssistantMessageEvent::Start => {
                            // One clock per assistant message: this run may
                            // already be several, and the previous reply's
                            // characters must not be counted into this one.
                            tab.stream_chars = 0.0;
                            tab.stream_first_at = None;
                            tab.stream_last_at = None;
                            tab.stream_marks.clear();
                        }
                        AssistantMessageEvent::Done { .. }
                        | AssistantMessageEvent::Error { .. } => {}
                    }
                }
                AgentEvent::MessageEnd { message, .. } => {
                    record_reply_usage(tab, &message);
                }
                AgentEvent::ToolExecutionStart {
                    tool_call_id,
                    tool_name,
                    args,
                    ..
                } => {
                    ensure_streaming_assistant(tab);
                    let transcript = tab.messages.clone();
                    let mut rows = transcript.borrow_mut();
                    if let Some(ChatItem::Assistant { steps, .. }) =
                        live_assistant_in(&mut rows, tab.streaming_msg_id.as_deref())
                    {
                        let args_pretty = serde_json::to_string_pretty(&args).unwrap_or_default();
                        upsert_tool_step(
                            steps,
                            &tool_call_id,
                            &tool_name,
                            summarize_args(&args),
                            args_pretty,
                        );
                    }
                }
                AgentEvent::ToolExecutionUpdate {
                    tool_call_id,
                    partial_result,
                    ..
                } => {
                    let transcript = tab.messages.clone();
                    let mut rows = transcript.borrow_mut();
                    if let Some(tc) = tool_call_in(&mut rows, &tool_call_id) {
                        tc.output = format_tool_result(&partial_result);
                    }
                }
                AgentEvent::ToolExecutionEnd {
                    tool_call_id,
                    result,
                    is_error,
                    duration_ms,
                    ..
                } => {
                    let transcript = tab.messages.clone();
                    let mut rows = transcript.borrow_mut();
                    if let Some(tc) = tool_call_in(&mut rows, &tool_call_id) {
                        tc.status = if is_error {
                            ToolStatus::Error
                        } else {
                            ToolStatus::Done
                        };
                        tc.duration_ms = duration_ms;
                        let formatted = format_tool_result(&result);
                        if !formatted.is_empty() {
                            tc.output = formatted;
                        }
                    }
                }
                AgentEvent::AgentEnd { .. } | AgentEvent::AgentSettled { .. } => {
                    end_stream(tab);
                    let id = tab.id.clone();
                    self.refresh_tab_workspace(id.clone(), cx);
                    self.refresh_sessions(cx);
                    // Context usage / token counts only move when a turn finishes.
                    self.refresh_tab_stats(id, cx);
                    // A finished turn appended entries; a visible tree is stale.
                    if self.inspector_tab == InspectorTab::Tree {
                        self.refresh_tree(cx);
                    }
                }
                AgentEvent::CompactionStart { .. } => {
                    tab.is_streaming = true;
                }
                AgentEvent::CompactionEnd {
                    reason,
                    aborted,
                    error_message,
                    ..
                } => {
                    // Same reset as every other terminal arm: a compaction that
                    // lands inside a thinking block would otherwise leave the
                    // timer running into the next turn's 已思考 Ns.
                    end_stream(tab);
                    let id = tab.id.clone();
                    self.refresh_tab_stats(id.clone(), cx);
                    self.reload_tab_messages(id, cx);
                    // A manual compaction answers the request that asked for it,
                    // token count included; a word from here as well would be the
                    // same event reported twice.
                    if reason != "manual" {
                        match (aborted, error_message) {
                            (true, _) => self.show_toast("上下文压缩已中断", false, cx),
                            (false, Some(message)) => {
                                self.show_toast(format!("自动压缩失败：{}", message), true, cx)
                            }
                            (false, None) => self.show_toast("上下文已自动压缩", false, cx),
                        }
                    }
                }
                AgentEvent::ThinkingLevelChanged { level } => {
                    tab.thinking_level = level;
                }
                AgentEvent::SessionInfoChanged { name: Some(name) } if !name.is_empty() => {
                    tab.title = name;
                }
                _ => {}
            },
        }
        if seeded {
            cx.notify();
        }
    }

    fn handle_rift_drawer_action(
        &mut self,
        action: RiftDrawerAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            RiftDrawerAction::Close => {
                self.rift_drawer_open = false;
                cx.notify();
            }
            RiftDrawerAction::Refresh => {
                self.query_rift_status(cx);
            }
            RiftDrawerAction::Diff => {
                self.show_rift_diff(cx);
            }
            RiftDrawerAction::On | RiftDrawerAction::Bare | RiftDrawerAction::Off => {
                // "无身份" is neither the on target nor the off target; recording
                // it as `false` made a bare request look like a pending close.
                let want = match action {
                    RiftDrawerAction::On => Some(true),
                    RiftDrawerAction::Off => Some(false),
                    RiftDrawerAction::Bare => None,
                    _ => None,
                };
                let tab_id = self.active_tab_id.clone();
                let Some(invocation) = rift_invocation(self.active_tab()) else {
                    self.show_toast("当前会话没有 /rift：可能已在「设置 → 人设」停用", true, cx);
                    return;
                };
                let command = match action {
                    // "套人设" must name the persona the settings picked: a bare
                    // `on` switches on whatever source the child still holds,
                    // which after a refused switch is the embedded sample — not
                    // the persona the button promised.
                    RiftDrawerAction::On => match self.rift_on_command(&tab_id, &invocation) {
                        Some(command) => command,
                        None => {
                            self.show_toast(
                                "这个模型没有配置人设（设置 → 人设里那一行关着）：可以用「无身份」，或去把那一行打开",
                                true,
                                cx,
                            );
                            return;
                        }
                    },
                    RiftDrawerAction::Bare => RiftSessionCommand::Bare.command(&invocation),
                    _ => RiftSessionCommand::Off.command(&invocation),
                };
                self.send_rift_command(&tab_id, command, want, false, cx);
            }
        }
    }

    fn handle_titlebar_action(
        &mut self,
        action: TitlebarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TitlebarAction::ToggleSidebar => {
                self.sidebar_open = !self.sidebar_open;
                cx.notify();
            }
            TitlebarAction::ToggleInspector => {
                self.inspector_open = !self.inspector_open;
                cx.notify();
            }
            TitlebarAction::ToggleRiftDrawer => {
                self.rift_drawer_open = !self.rift_drawer_open;
                if self.rift_drawer_open {
                    self.query_rift_status(cx);
                }
                cx.notify();
            }
            TitlebarAction::SelectTab(id) => {
                self.active_tab_id = id;
                // The tree is per session; showing the Tree tab across a switch
                // would otherwise keep the previous tab's entries on screen.
                if self.inspector_tab == InspectorTab::Tree {
                    self.refresh_tree(cx);
                }
                cx.notify();
            }
            TitlebarAction::CloseTab(id) => {
                self.close_tab(&id, cx);
                self.refresh_sessions(cx);
            }
            TitlebarAction::NewTab => {
                let cwd = self.active_tab().cwd.clone();
                self.open_new_tab(cwd, window, cx);
            }
            TitlebarAction::OpenCommandSearch | TitlebarAction::PickWorkspace => {
                self.open_command_palette(window, cx);
            }
        }
    }

    fn handle_sidebar_action(
        &mut self,
        action: SidebarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SidebarAction::NewSession => {
                let cwd = self.active_tab().cwd.clone();
                self.open_new_tab(cwd, window, cx);
            }
            SidebarAction::NewSessionIn { cwd } => {
                self.open_new_session_in_folder(cwd, window, cx);
            }
            SidebarAction::OpenProject => {
                self.pick_project_folder(window, cx);
            }
            SidebarAction::ToggleProject(key) => {
                if !self.collapsed_projects.remove(&key) {
                    self.collapsed_projects.insert(key);
                }
                cx.notify();
            }
            SidebarAction::ToggleAllProjects => {
                let all_keys: Vec<String> =
                    self.project_groups.iter().map(project_group_key).collect();
                // Ask "is every project on screen collapsed?", not "are there as
                // many keys as projects?": the set also holds keys for projects
                // that have since left disk, so the count could exceed the number
                // of visible groups and the first click would expand instead of
                // collapse. Only the visible keys are touched either way.
                let all_collapsed = !all_keys.is_empty()
                    && all_keys
                        .iter()
                        .all(|key| self.collapsed_projects.contains(key));
                if all_collapsed {
                    for key in &all_keys {
                        self.collapsed_projects.remove(key);
                    }
                } else {
                    self.collapsed_projects.extend(all_keys);
                }
                cx.notify();
            }
            SidebarAction::OpenSession { path, cwd } => {
                self.open_session_tab(PathBuf::from(cwd), PathBuf::from(path), cx);
            }
            SidebarAction::RefreshSessions => {
                self.refresh_sessions(cx);
            }
            SidebarAction::ReconnectRpc => {
                self.reconnect_active_tab(cx);
            }
            SidebarAction::ClearSearch => {
                self.sidebar_search_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
                cx.notify();
            }
            SidebarAction::OpenSettings => {
                self.command_palette_open = false;
                self.reload_pi_config(window, cx);
                self.hydrate_settings_inputs(window, cx);
                self.settings_modal_open = true;
                cx.notify();
            }
        }
    }

    pub(crate) fn handle_chat_action(
        &mut self,
        action: ChatAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ChatAction::ToggleRun(msg_id) => {
                let toggled = {
                    let tab = self.active_tab_mut();
                    if let Some(ChatItem::Assistant { expanded, .. }) = tab
                        .messages
                        .borrow_mut()
                        .iter_mut()
                        .find(|m| matches!(m, ChatItem::Assistant { id, .. } if id.as_str() == msg_id.as_str()))
                    {
                        *expanded = !*expanded;
                        true
                    } else {
                        false
                    }
                };
                if toggled {
                    self.hold_transcript_position(cx);
                }
            }
            ChatAction::ToggleThinking {
                message_id,
                step_index,
            } => {
                let toggled = {
                    let tab = self.active_tab_mut();
                    if let Some(ChatItem::Assistant { steps, .. }) = tab
                        .messages
                        .borrow_mut()
                        .iter_mut()
                        .find(|m| matches!(m, ChatItem::Assistant { id, .. } if id.as_str() == message_id.as_str()))
                    {
                        if let Some(TurnStep::Thinking(tb)) = steps.get_mut(step_index) {
                            tb.expanded = !tb.expanded;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                };
                if toggled {
                    self.hold_transcript_position(cx);
                }
            }
            ChatAction::ToggleToolCall {
                message_id,
                tool_id,
            } => {
                let toggled = {
                    let tab = self.active_tab_mut();
                    if let Some(ChatItem::Assistant { steps, .. }) = tab
                        .messages
                        .borrow_mut()
                        .iter_mut()
                        .find(|m| matches!(m, ChatItem::Assistant { id, .. } if id.as_str() == message_id.as_str()))
                    {
                        if let Some(tc) = tool_step_mut(steps, &tool_id) {
                            tc.expanded = !tc.expanded;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                };
                if toggled {
                    self.hold_transcript_position(cx);
                }
            }
            ChatAction::CopyCode(code) => {
                if clipboard::copy_text(cx, &code) {
                    self.show_toast("已复制代码到剪贴板", false, cx);
                } else {
                    self.show_toast("复制失败：无法访问系统剪贴板", true, cx);
                }
                return;
            }
            ChatAction::CopyMessage(text) => {
                if clipboard::copy_text(cx, &text) {
                    self.show_toast("已复制消息到剪贴板", false, cx);
                } else {
                    self.show_toast("复制失败：无法访问系统剪贴板", true, cx);
                }
                return;
            }
            ChatAction::QuickPrompt(prompt) => {
                self.submit_prompt(prompt, PromptDispatch::Prompt, cx);
                return;
            }
        }
        cx.notify();
    }

    fn handle_composer_action(
        &mut self,
        action: ComposerAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ComposerAction::Send | ComposerAction::Steer | ComposerAction::FollowUp => {
                let text = self.composer_input.read(cx).value().to_string();
                let trimmed = text.trim().to_string();
                // A pasted screenshot often needs no caption; requiring words
                // would make the user type a placeholder to send a picture.
                if trimmed.is_empty() && self.active_tab().pending_images.is_empty() {
                    return;
                }
                // Nowhere to send it: keep the text where the user can still
                // edit it. Clearing first and then reporting "未连接" threw away
                // what they had typed, and left a bubble that never got a reply.
                if self.active_tab().client.is_none() {
                    self.show_toast("RPC 未连接，重连后再发送", true, cx);
                    return;
                }

                self.composer_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });

                let mode = match action {
                    ComposerAction::Steer => PromptDispatch::Steer,
                    ComposerAction::FollowUp => PromptDispatch::FollowUp,
                    _ => PromptDispatch::Prompt,
                };
                self.submit_prompt(trimmed, mode, cx);
            }
            ComposerAction::RemoveAttachment(index) => {
                let tab = self.active_tab_mut();
                if index < tab.pending_images.len() {
                    tab.pending_images.remove(index);
                }
                cx.notify();
            }
            ComposerAction::Abort => {
                if let Some(client) = self.active_tab().client.clone() {
                    self.tokio_rt.spawn(async move {
                        let _ = client.abort().await;
                    });
                }
            }
            ComposerAction::ToggleModelPicker => {
                self.model_picker_open = !self.model_picker_open;
                self.thinking_picker_open = false;
                if self.model_picker_open {
                    self.model_picker_search_input.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                        state.focus(window, cx);
                    });
                }
                cx.notify();
            }
            ComposerAction::ToggleThinkingPicker => {
                self.thinking_picker_open = !self.thinking_picker_open;
                if self.thinking_picker_open {
                    let tab_id = self.active_tab_id.clone();
                    self.reload_thinking_levels(&tab_id, cx);
                }
                self.model_picker_open = false;
                cx.notify();
            }
            ComposerAction::CycleModel => {
                let tab_id = self.active_tab_id.clone();
                if let Some(client) = self.active_tab().client.clone() {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    self.tokio_rt.spawn(async move {
                        let res = client.request(RpcCommand::CycleModel).await;
                        let _ = tx.send(res);
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(Ok(resp)) = rx.await {
                            if let Some(data) = resp.data {
                                if let Ok(parsed) =
                                    serde_json::from_value::<crate::rpc::CycleModelData>(data)
                                {
                                    let _ = this.update(cx, |app, cx| {
                                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                                            tab.model_label = format!(
                                                "{}/{}",
                                                parsed.model.provider, parsed.model.id
                                            );
                                            tab.thinking_level = parsed.thinking_level;
                                            tab.available_thinking_levels.clear();
                                        }
                                        app.sync_session_rift(&tab_id, cx);
                                        app.reload_thinking_levels(&tab_id, cx);
                                        cx.notify();
                                    });
                                }
                            }
                        }
                    })
                    .detach();
                } else {
                    let models = self.available_models.clone();
                    if !models.is_empty() {
                        let tab = self.active_tab_mut();
                        let next_idx = models
                            .iter()
                            .position(|m| format!("{}/{}", m.provider, m.id) == tab.model_label)
                            .map(|i| (i + 1) % models.len())
                            .unwrap_or(0);
                        let m = &models[next_idx];
                        tab.model_label = format!("{}/{}", m.provider, m.id);
                        // Without a client the persona has to be re-matched here:
                        // rift picks the row by model, and this just changed it.
                        self.sync_session_rift(&tab_id, cx);
                        cx.notify();
                    }
                }
            }
            ComposerAction::CycleThinkingLevel => {
                let tab_id = self.active_tab_id.clone();
                if let Some(client) = self.active_tab().client.clone() {
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    self.tokio_rt.spawn(async move {
                        let res = client.request(RpcCommand::CycleThinkingLevel).await;
                        let _ = tx.send(res);
                    });
                    cx.spawn(async move |this, cx| {
                        if let Ok(Ok(resp)) = rx.await {
                            if let Some(data) = resp.data {
                                if let Ok(parsed) = serde_json::from_value::<
                                    crate::rpc::CycleThinkingLevelData,
                                >(data)
                                {
                                    let _ = this.update(cx, |app, cx| {
                                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                                            tab.thinking_level = parsed.level;
                                            cx.notify();
                                        }
                                    });
                                }
                            }
                        }
                    })
                    .detach();
                } else {
                    let tab = self.active_tab_mut();
                    tab.thinking_level = next_thinking_level(tab.thinking_level);
                    cx.notify();
                }
            }
            ComposerAction::InsertSlashCommand(cmd) => {
                self.composer_input.update(cx, |state, cx| {
                    state.set_value(format!("/{} ", cmd), window, cx);
                });
                cx.notify();
            }
            ComposerAction::InsertFileRef(path) => {
                let current = self.composer_input.read(cx).value().to_string();
                let updated = if let Some(idx) = current.rfind('@') {
                    format!("{}@{} ", &current[..idx], path)
                } else {
                    format!("{} @{} ", current, path)
                };
                self.composer_input.update(cx, |state, cx| {
                    state.set_value(updated, window, cx);
                });
                cx.notify();
            }
            ComposerAction::ReviewChanges => {
                self.inspector_open = true;
                self.inspector_tab = InspectorTab::Changes;
                cx.notify();
            }
        }
    }

    fn handle_inspector_action(
        &mut self,
        action: InspectorAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            InspectorAction::SwitchTab(tab) => {
                self.inspector_tab = tab;
                if tab == InspectorTab::Tree {
                    self.refresh_tree(cx);
                }
                cx.notify();
            }
            InspectorAction::SelectFile(path) => {
                let tab = self.active_tab_mut();
                tab.collapsed_diff_files.remove(&path);
                tab.selected_diff_file = Some(path);
                cx.notify();
            }
            InspectorAction::InsertFileRef(path) => {
                let current = self.composer_input.read(cx).value().to_string();
                let next = if current.trim().is_empty() {
                    format!("@{} ", path)
                } else {
                    format!("{} @{} ", current.trim_end(), path)
                };
                self.composer_input.update(cx, |state, cx| {
                    state.set_value(next, window, cx);
                });
                cx.notify();
            }
            InspectorAction::Refresh => {
                let id = self.active_tab_id.clone();
                self.refresh_tab_workspace(id.clone(), cx);
                self.refresh_tab_stats(id.clone(), cx);
                if self.inspector_tab == InspectorTab::Tree {
                    self.refresh_tree(cx);
                }
            }
            InspectorAction::ForkFromEntry(entry_id) => {
                self.fork_from_entry(entry_id, cx);
            }
            InspectorAction::ToggleDiffFile(path) => {
                let tab = self.active_tab_mut();
                if !tab.collapsed_diff_files.remove(&path) {
                    tab.collapsed_diff_files.insert(path);
                }
                cx.notify();
            }
            InspectorAction::ToggleAllDiffs => {
                let tab = self.active_tab_mut();
                let all_paths: Vec<String> = tab
                    .git_changes
                    .files
                    .iter()
                    .map(|f| f.path.clone())
                    .collect();
                // Ask "is every file that is on screen collapsed?", not "is the
                // set smaller than the file count?" — leftover entries from a
                // previous refresh made the second question lie.
                let all_collapsed = !all_paths.is_empty()
                    && all_paths
                        .iter()
                        .all(|path| tab.collapsed_diff_files.contains(path));
                if all_collapsed {
                    for path in &all_paths {
                        tab.collapsed_diff_files.remove(path);
                    }
                } else {
                    tab.collapsed_diff_files.extend(all_paths);
                }
                cx.notify();
            }
            InspectorAction::ToggleFileDir(dir) => {
                let tab = self.active_tab_mut();
                if !tab.collapsed_file_dirs.remove(&dir) {
                    tab.collapsed_file_dirs.insert(dir);
                }
                cx.notify();
            }
            InspectorAction::ClearFilesSearch => {
                self.files_search_input.update(cx, |state, cx| {
                    state.set_value("", window, cx);
                });
                cx.notify();
            }
        }
    }

    fn handle_extension_dialog_action(
        &mut self,
        action: ExtensionDialogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resp = match action {
            ExtensionDialogAction::SelectOption { id, value } => {
                ExtensionUiResponse::value(id, value)
            }
            ExtensionDialogAction::ConfirmResult { id, confirmed } => {
                ExtensionUiResponse::confirm(id, confirmed)
            }
            ExtensionDialogAction::SubmitInput { id } => {
                let is_editor = self
                    .active_tab()
                    .active_extension_dialog
                    .as_ref()
                    .map(|dialog| matches!(dialog, ActiveExtensionDialog::Editor { .. }))
                    .unwrap_or(false);
                let val = if is_editor {
                    self.extension_editor_input.read(cx).value().to_string()
                } else {
                    self.extension_input.read(cx).value().to_string()
                };
                ExtensionUiResponse::value(id, val)
            }
            ExtensionDialogAction::Cancel { id } => ExtensionUiResponse::cancel(id),
        };

        // Every close path (submit, cancel, ×, backdrop) goes through here, and
        // all of them must leave the shared buffer empty: a leftover answer from
        // one request would be submitted to an unrelated one.
        self.extension_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        self.extension_editor_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });

        let tab = self.active_tab_mut();
        tab.active_extension_dialog = None;
        if let Some(client) = tab.client.clone() {
            self.tokio_rt.spawn(async move {
                let _ = client.send_extension_ui_response(resp).await;
            });
        }
        cx.notify();
    }

    /// Claim an image paste before the text engine inserts the payload as text.
    ///
    /// Returns `false` for every other payload, so a pasted sentence still
    /// becomes text in the composer exactly as before.
    fn attach_pasted_image(
        &mut self,
        item: &ClipboardItem,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active_tab().pending_images.len() >= MAX_PENDING_IMAGES {
            self.show_toast(
                format!("最多同时附 {MAX_PENDING_IMAGES} 张图，先发出去或删一张"),
                true,
                cx,
            );
            return true;
        }
        let Some(pasted) = clipboard::pasted_image(item) else {
            return false;
        };
        let data = BASE64.encode(&pasted.bytes);
        let thumb = Arc::new(Image::from_bytes(pasted.format, pasted.bytes));
        let content = ImageContent::new(data, pasted.mime_type);
        self.active_tab_mut()
            .pending_images
            .push(PendingImage { thumb, content });
        cx.notify();
        true
    }

    fn submit_prompt(&mut self, trimmed: String, mode: PromptDispatch, cx: &mut Context<Self>) {
        // `!cmd` runs a shell command in the workspace instead of prompting the model.
        if mode == PromptDispatch::Prompt {
            if let Some(cmd) = trimmed.strip_prefix('!') {
                let command = cmd.trim().to_string();
                if command.is_empty() {
                    self.show_toast("请在 `!` 后输入要执行的命令", true, cx);
                    return;
                }
                // The command runs in the shell, which has no image channel;
                // saying so beats letting the picture look like it was sent.
                if !self.active_tab().pending_images.is_empty() {
                    self.show_toast("`!` 命令不接受图片，图片留到下一条消息", false, cx);
                }
                self.run_bash(command, cx);
                return;
            }
        }

        let rt = self.tokio_rt.clone();
        let tab_id = self.active_tab_id.clone();
        let tab = self.active_tab_mut();
        // 转向/排队 arrive mid-turn: close the live bubble, or the reply that
        // follows lands in the bubble *above* the message just added.
        if mode != PromptDispatch::Prompt && tab.is_streaming {
            close_live_assistant(tab);
        }
        // Take the attachments with the send: they belong to this prompt, and
        // leaving them behind would re-send the same picture with the next one.
        let pending = std::mem::take(&mut tab.pending_images);
        let images = if pending.is_empty() {
            None
        } else {
            Some(
                pending
                    .iter()
                    .map(|p| p.content.clone())
                    .collect::<Vec<ImageContent>>(),
            )
        };
        tab.messages.push(ChatItem::User {
            id: Uuid::new_v4().to_string(),
            text: trimmed.clone(),
            images: pending.iter().map(|p| p.thumb.clone()).collect(),
            timestamp: None,
        });

        if let Some(client) = tab.client.clone() {
            // The dispatch result was fire-and-forget: pi answers a rejected
            // prompt with a real error ("Agent is already processing…"), the
            // optimistic bubble stayed in the transcript and the user got no
            // reply and no reason.
            let (tx, rx) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let res = match mode {
                    PromptDispatch::Prompt => {
                        client.prompt(trimmed, images, None).await.map(|_| ())
                    }
                    PromptDispatch::Steer => client.steer(trimmed, images).await.map(|_| ()),
                    PromptDispatch::FollowUp => client.follow_up(trimmed, images).await.map(|_| ()),
                };
                let _ = tx.send(res);
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Err(err)) = rx.await {
                    let _ = this.update(cx, |app, cx| {
                        let text = format!("这条消息没能送出：{err}");
                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                            tab.messages.push(ChatItem::SystemNotice {
                                id: Uuid::new_v4().to_string(),
                                text: text.clone(),
                                is_error: true,
                            });
                        }
                        app.show_toast(text, true, cx);
                    });
                }
            })
            .detach();
        } else {
            tab.messages.push(ChatItem::SystemNotice {
                id: Uuid::new_v4().to_string(),
                text: "pi RPC 客户端尚未连接，请确认已安装 `pi` CLI。".to_string(),
                is_error: true,
            });
        }
        // A send is a request to read the reply as it arrives, so re-engage
        // tail following for this turn; scrolling away by hand disengages it.
        self.chat_scroller
            .update(cx, |state, cx| state.scroll_to_end(cx));
        cx.notify();
    }

    /// Ask the live session for `/rift status`. Extension commands run
    /// inside pi and answer through `ui.notify`, so this sends no chat turn.
    fn query_rift_status(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.active_tab_id.clone();
        let tab = self.active_tab();
        if tab.client.is_none() {
            self.show_toast("当前会话未连接，无法查看状态", true, cx);
            return;
        }
        let Some(invocation) = rift_invocation(tab) else {
            self.show_toast(
                "当前会话没有 /rift：可能已在「设置 → 人设」停用，重连后再看",
                true,
                cx,
            );
            return;
        };
        let probe_seq = if let Some(tab) = self.tab_by_id_mut(&tab_id) {
            tab.rift_status_busy = true;
            tab.rift_status_pending = true;
            tab.rift_status_seq = tab.rift_status_seq.wrapping_add(1);
            tab.rift_status_seq
        } else {
            return;
        };
        self.send_rift_command(
            &tab_id,
            RiftSessionCommand::Status.command(&invocation),
            None,
            true,
            cx,
        );
        self.arm_rift_probe_timeout(tab_id, probe_seq, cx);
        cx.notify();
    }

    /// Ask the live session to show what its rewrite actually did
    /// (`/rift diff`): which host blocks were cut, what the persona occupies,
    /// and which substitutions the redaction pass made on the last prompt.
    /// Same channel as status — the reply starts with the machine line, so it
    /// lands in the drawer as the new status text.
    fn show_rift_diff(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.active_tab_id.clone();
        let tab = self.active_tab();
        if tab.client.is_none() {
            self.show_toast("当前会话未连接，无法核对差异", true, cx);
            return;
        }
        let Some(invocation) = rift_invocation(tab) else {
            self.show_toast(
                "当前会话没有 /rift：可能已在「设置 → 人设」停用，重连后再看",
                true,
                cx,
            );
            return;
        };
        self.rift_drawer_open = true;
        let probe_seq = if let Some(tab) = self.tab_by_id_mut(&tab_id) {
            tab.rift_status_busy = true;
            tab.rift_status_pending = true;
            tab.rift_status_seq = tab.rift_status_seq.wrapping_add(1);
            tab.rift_status_seq
        } else {
            return;
        };
        self.send_rift_command(&tab_id, format!("/{invocation} diff"), None, true, cx);
        self.arm_rift_probe_timeout(tab_id, probe_seq, cx);
        cx.notify();
    }

    /// Never leave a status/diff probe spinning if the extension goes quiet.
    fn arm_rift_probe_timeout(&mut self, tab_id: String, probe_seq: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |app, cx| {
                let still_pending = app
                    .tab_by_id_mut(&tab_id)
                    .map(|tab| {
                        if tab.rift_status_pending && tab.rift_status_seq == probe_seq {
                            tab.rift_status_pending = false;
                            tab.rift_status_busy = false;
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if still_pending {
                    // Silence here read as "the panel is still checking" or, worse,
                    // as the previous answer being current. Say that nothing came
                    // back and what that usually means.
                    app.show_toast(
                        "查询超时：会话没有回应 /rift 状态（可能未连接，或扩展未加载）",
                        true,
                        cx,
                    );
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Turn the bundled extension on or off. Disabling closes the switch in the
    /// live session right away; enabling needs a reconnect (or a new session),
    /// because `pi` only loads extensions at spawn time.
    /// The handbook only reaches new sessions: `pi` reads `--skill` at spawn.
    fn set_re_handbook_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.re_handbook == enabled {
            return;
        }
        let cwd = self.active_tab().cwd.clone();
        self.re_handbook = enabled;
        self.persist_ui_prefs(cx);
        self.reload_plugins(&cwd);
        self.show_toast(
            if enabled {
                "逆向手册已启用：新会话（或重连）后出现在技能列表里"
            } else {
                "逆向手册已停用：新会话不再加载，已开的会话保留"
            },
            false,
            cx,
        );
        cx.notify();
    }

    fn set_rift_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.rift.enabled == enabled {
            return;
        }
        let cwd = self.active_tab().cwd.clone();
        // Every live tab keeps its own switch: closing the master switch only
        // on the active tab would leave the others rewriting prompts.
        let closing: Vec<(String, String)> = if enabled {
            Vec::new()
        } else {
            self.tabs
                .iter()
                .filter(|tab| tab.rift_state.is_on())
                .filter_map(|tab| {
                    rift_invocation(tab).map(|invocation| (tab.id.clone(), invocation))
                })
                .collect()
        };
        self.rift.enabled = enabled;
        self.persist_ui_prefs(cx);

        for (id, invocation) in closing {
            self.send_rift_command(
                &id,
                RiftSessionCommand::Off.command(&invocation),
                Some(false),
                true,
                cx,
            );
        }
        if enabled {
            let tab_ids: Vec<String> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
            for id in tab_ids {
                self.sync_session_rift(&id, cx);
            }
        }
        self.reload_plugins(&cwd);
        self.show_toast(
            if enabled {
                "破甲已启用：这个会话立刻套上人设；启动时没加载扩展的话，下个会话才有 /rift"
            } else {
                "rift 已停用：当前会话已关闭提示词切换，新会话不再加载"
            },
            false,
            cx,
        );
        cx.notify();
    }

    /// Send one `/rift …` command to a tab. `expect` is what the switch
    /// should become, so a second request is suppressed until the extension
    /// paints. Extension prompts do not start a model turn or insert a bubble.
    /// Apply an engine flag to the live session. The env vars in [`child_env`]
    /// only reach sessions spawned after the change, so an already-running tab
    /// needs the command. Quiet: it is a side effect of a settings toggle.
    fn push_rift_engine_flag(&mut self, arg: String, cx: &mut Context<Self>) {
        // The flag is a global preference, so every live session gets it.
        let targets: Vec<(String, String)> = self
            .tabs
            .iter()
            .filter_map(|tab| rift_invocation(tab).map(|invocation| (tab.id.clone(), invocation)))
            .collect();
        for (tab_id, invocation) in targets {
            self.send_rift_command(&tab_id, format!("/{invocation} {arg}"), None, true, cx);
        }
    }

    fn send_rift_command(
        &mut self,
        tab_id: &str,
        command: String,
        expect: Option<bool>,
        quiet: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.client.clone())
        else {
            if !quiet {
                self.show_toast("当前会话未连接，无法操作 rift", true, cx);
            }
            return;
        };
        if let Some(tab) = self.tab_by_id_mut(tab_id) {
            tab.rift_requested = expect;
        }
        let rt = self.tokio_rt.clone();
        let tab_id = tab_id.to_string();
        let logged_command = command.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let res = client.prompt(&command, None, None).await.map(|_| ());
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(err)) = rx.await {
                warn!(error = %err, command = %logged_command, "rift command failed");
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                        if tab.rift_requested == expect {
                            tab.rift_requested = None;
                        }
                        tab.rift_status_busy = false;
                        tab.rift_status_pending = false;
                    }
                    if !quiet {
                        app.show_toast(format!("rift 命令失败：{err}"), true, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Match the persona to the tab's live model: the family row that matches
    /// `provider/model` decides which persona the session gets, and every other
    /// model gets `off`. Runs as soon as `get_state` names the model, so the
    /// first turn of a new session already uses the right persona; a model
    /// switched mid-session is picked up on the next `get_state`.
    /// Ask the child which thinking levels the current model accepts. pi owns
    /// that answer; showing all seven unconditionally offered levels that would
    /// be rejected on selection.
    fn reload_thinking_levels(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        let Some(client) = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.client.clone())
        else {
            return;
        };
        let tab_id = tab_id.to_string();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.tokio_rt.spawn(async move {
            let res = client.get_available_thinking_levels().await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(levels)) = rx.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                    if tab.available_thinking_levels != levels {
                        tab.available_thinking_levels = levels;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// The command behind "套人设" for one tab: always names the persona the
    /// settings picked for that tab's model, and records it so a later sync does
    /// not think the session is still on something else.
    ///
    /// `None` means no row covers this model, so there is no persona to name.
    fn rift_on_command(&mut self, tab_id: &str, invocation: &str) -> Option<String> {
        let agent_dir = pi_config::resolve_agent_dir();
        let model_label = self
            .tabs
            .iter()
            .find(|tab| tab.id == tab_id)?
            .model_label
            .clone();
        let spec = self.rift.persona_for(&agent_dir, &model_label)?;
        if let Some(tab) = self.tab_by_id_mut(tab_id) {
            tab.rift_pending_spec = Some(spec.clone());
            tab.rift_failed_spec = None;
        }
        if spec == crate::bundled_ext::BARE_SPEC {
            Some(RiftSessionCommand::Bare.command(invocation))
        } else {
            Some(format!("/{invocation} on {spec}"))
        }
    }

    fn sync_session_rift(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        if !self.rift.enabled {
            return;
        }
        let agent_dir = pi_config::resolve_agent_dir();
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return;
        };
        let Some(invocation) = rift_invocation(tab) else {
            return;
        };
        let want = self.rift.persona_for(&agent_dir, &tab.model_label);
        let persona_applied = tab.rift_persona.clone();
        let switched_on = tab.rift_state.is_on() && tab.rift_requested.is_none();

        match want {
            Some(spec) => {
                let persona_changed = persona_applied.as_deref() != Some(spec.as_str());
                if !persona_changed && switched_on {
                    return;
                }
                if tab.rift_failed_spec.as_deref() == Some(spec.as_str()) {
                    // It was refused for this exact spec and nothing changed
                    // since; re-sending only repeats the same error.
                    return;
                }
                // One command does both: swap the persona and switch on. Two
                // separate prompts could race each other in the child. The spec
                // is always named: a bare `on` turns on whatever source the
                // child still holds, which after a refused switch is the
                // embedded sample — a persona nobody chose. A row set to `none`
                // asks for no identity at all, which is `bare` (nothing to load).
                let command = if spec == crate::bundled_ext::BARE_SPEC {
                    RiftSessionCommand::Bare.command(&invocation)
                } else {
                    format!("/{invocation} on {spec}")
                };
                if let Some(tab) = self.tab_by_id_mut(tab_id) {
                    tab.rift_pending_spec = Some(spec);
                    tab.rift_failed_spec = None;
                }
                self.send_rift_command(tab_id, command, Some(true), true, cx);
            }
            None => {
                // No row covers this model (or its row is off): pi is left
                // exactly as it is. The extension is still loaded, it just
                // never touches the prompt.
                let needs_off = self
                    .tab_by_id_mut(tab_id)
                    .map(|tab| {
                        tab.rift_pending_spec = None;
                        tab.rift_state.is_on() || tab.rift_requested == Some(true)
                    })
                    .unwrap_or(false);
                if !needs_off {
                    return;
                }
                self.send_rift_command(
                    tab_id,
                    RiftSessionCommand::Off.command(&invocation),
                    Some(false),
                    true,
                    cx,
                );
            }
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        let text = msg.into();
        self.status_toast = Some((text.clone(), is_error));
        cx.notify();
        // A fixed 2.4s is enough for "已复制" and not for the messages that
        // actually need reading — install commands, RPC failures, the reason a
        // save was refused. Those were unreadable before they disappeared.
        let chars = text.chars().count() as u64;
        let hold_ms = 2400 + chars.saturating_sub(16) * 60;
        let hold = std::time::Duration::from_millis(hold_ms.min(9000));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold).await;
            let _ = this.update(cx, |app, cx| {
                if app
                    .status_toast
                    .as_ref()
                    .map(|(m, _)| m == &text)
                    .unwrap_or(false)
                {
                    app.status_toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette_open = true;
        self.settings_modal_open = false;
        self.model_picker_open = false;
        self.thinking_picker_open = false;
        self.command_palette_selected_index = 0;
        self.command_palette_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        // Fork candidates come from the live session, so refresh them on open.
        self.refresh_fork_points(cx);
        cx.notify();
    }

    fn handle_composer_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer_text = self.composer_input.read(cx).value().to_string();
        if composer_text.starts_with('/') {
            let prefix = composer_text
                .strip_prefix('/')
                .unwrap_or_default()
                .to_lowercase();
            let matches: Vec<String> = self
                .active_tab()
                .slash_commands
                .iter()
                .filter(|c| prefix.is_empty() || c.name.to_lowercase().contains(&prefix))
                // The same cap the popup renders, or Enter can run a row the
                // user never saw: Up/Down counted the whole list.
                .take(COMPOSER_SUGGESTION_LIMIT)
                .map(|c| c.name.clone())
                .collect();
            if !matches.is_empty() {
                let idx = self.composer_suggestion_index.min(matches.len() - 1);
                let cmd = matches[idx].clone();
                self.composer_input.update(cx, |state, cx| {
                    state.set_value(format!("/{cmd} "), window, cx);
                });
                cx.notify();
                return;
            }
        } else if let Some(at_idx) = composer_text.rfind('@') {
            let needle = composer_text[at_idx + 1..].to_lowercase();
            let matches: Vec<String> = self
                .active_tab()
                .workspace_files
                .iter()
                .filter(|f| needle.is_empty() || f.to_lowercase().contains(&needle))
                .take(COMPOSER_SUGGESTION_LIMIT)
                .cloned()
                .collect();
            if !matches.is_empty() {
                let idx = self.composer_suggestion_index.min(matches.len() - 1);
                let path = matches[idx].clone();
                let updated = format!("{}@{} ", &composer_text[..at_idx], path);
                self.composer_input.update(cx, |state, cx| {
                    state.set_value(updated, window, cx);
                });
                cx.notify();
                return;
            }
        }

        let trimmed = composer_text.trim().to_string();
        // An image alone is a complete message: Enter must send it, or the box
        // would swallow the screenshot with nothing happening.
        if trimmed.is_empty() && self.active_tab().pending_images.is_empty() {
            return;
        }
        // Same reason as the send button: a disconnected tab cannot answer, and
        // a cleared box is a lost message.
        if self.active_tab().client.is_none() {
            self.show_toast("RPC 未连接，重连后再发送", true, cx);
            return;
        }
        self.composer_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        // While a turn is running, Enter steers the model; the "排队" button queues
        // a follow-up instead. `!cmd` always runs as a shell command.
        let mode = if trimmed.starts_with('!') {
            PromptDispatch::Prompt
        } else if self.active_tab().is_streaming {
            PromptDispatch::Steer
        } else {
            PromptDispatch::Prompt
        };
        self.submit_prompt(trimmed, mode, cx);
    }

    fn handle_command_palette_action(
        &mut self,
        action: CommandPaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.command_palette_open = false;
        match action {
            CommandPaletteAction::Close => {}
            CommandPaletteAction::NewSession => {
                let cwd = self.active_tab().cwd.clone();
                self.open_new_tab(cwd, window, cx);
            }
            CommandPaletteAction::OpenProjectPicker => {
                self.pick_project_folder(window, cx);
            }
            CommandPaletteAction::OpenSession { path, cwd } => {
                let cwd = if cwd.trim().is_empty() {
                    self.active_tab().cwd.clone()
                } else {
                    PathBuf::from(cwd)
                };
                self.open_session_tab(cwd, PathBuf::from(path), cx);
            }
            CommandPaletteAction::ToggleTheme => {
                let next_dark = !is_dark_mode(cx);
                apply_theme_mode(next_dark, cx);
                self.persist_ui_prefs(cx);
            }
            CommandPaletteAction::ToggleInspector => {
                self.inspector_open = !self.inspector_open;
            }
            CommandPaletteAction::ToggleSidebar => {
                self.sidebar_open = !self.sidebar_open;
            }
            CommandPaletteAction::OpenSettings => {
                self.reload_pi_config(window, cx);
                self.hydrate_settings_inputs(window, cx);
                self.settings_modal_open = true;
            }
            CommandPaletteAction::OpenSettingsTab(tab) => {
                self.settings_active_tab = match tab {
                    CommandSettingsTab::Appearance => SettingsTab::Appearance,
                    CommandSettingsTab::ModelsProviders => SettingsTab::ModelsProviders,
                    CommandSettingsTab::Rift => SettingsTab::Rift,
                    CommandSettingsTab::Plugins => SettingsTab::Plugins,
                    CommandSettingsTab::Skills => SettingsTab::Skills,
                    CommandSettingsTab::Mcp => SettingsTab::Mcp,
                    CommandSettingsTab::RuntimeProxy => SettingsTab::RuntimeProxy,
                };
                self.reload_pi_config(window, cx);
                self.hydrate_settings_inputs(window, cx);
                self.settings_modal_open = true;
            }
            CommandPaletteAction::OpenWorkspace(cwd) => {
                // Same path as the sidebar picker: a workspace that already has
                // a tab is switched to, not opened a second time.
                let before = self.tabs.len();
                self.open_project(PathBuf::from(&cwd), window, cx);
                if self.tabs.len() > before {
                    self.show_toast(format!("已在新工作区开启会话：{}", cwd), false, cx);
                }
            }
            CommandPaletteAction::CompactContext => {
                self.compact_active_session(cx);
            }
            CommandPaletteAction::ClearQueue => {
                self.clear_active_queue(cx);
            }
            CommandPaletteAction::ExportHtml => {
                self.export_active_session_html(cx);
            }
            CommandPaletteAction::CopyLastAssistantText => {
                self.copy_last_assistant_text(cx);
            }
            CommandPaletteAction::NewBranchSession => {
                self.branch_active_session(cx);
            }
            CommandPaletteAction::RefreshWorkspace => {
                let id = self.active_tab_id.clone();
                self.refresh_tab_workspace(id.clone(), cx);
                self.refresh_tab_stats(id, cx);
                self.refresh_sessions(cx);
                self.show_toast("已刷新工作区与会话列表", false, cx);
            }
            CommandPaletteAction::ReconnectRpc => {
                self.reconnect_active_tab(cx);
            }
            CommandPaletteAction::OpenTreeTab => {
                self.inspector_open = true;
                self.inspector_tab = InspectorTab::Tree;
                self.refresh_tree(cx);
            }
            CommandPaletteAction::ForkFromEntry(entry_id) => {
                self.fork_from_entry(entry_id, cx);
            }
        }
        cx.notify();
    }

    /// Compact the active session's context, then refresh stats/transcript.
    fn compact_active_session(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.show_toast("RPC 未连接，无法压缩上下文", true, cx);
            return;
        };
        let tab_id = self.active_tab_id.clone();
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.compact(None).await);
        });
        self.show_toast("正在压缩上下文…", false, cx);

        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok(res) => {
                        app.show_toast(
                            format!("上下文已压缩（压缩前 {} tokens）", res.tokens_before),
                            false,
                            cx,
                        );
                        app.refresh_tab_stats(tab_id.clone(), cx);
                        app.reload_tab_messages(tab_id, cx);
                    }
                    Err(err) if is_nothing_to_compact(&err) => {
                        app.show_toast("会话还太短，pi 认为没有可压缩的内容", false, cx)
                    }
                    Err(err) => app.show_toast(format!("压缩失败：{}", err), true, cx),
                });
            }
        })
        .detach();
    }

    /// Drop any queued follow-up / steer inputs for the active session.
    fn clear_active_queue(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.show_toast("RPC 未连接，无法清空排队输入", true, cx);
            return;
        };
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.request(RpcCommand::ClearQueue).await.map(|_| ()));
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok(()) => app.show_toast("已清空排队输入", false, cx),
                    Err(err) => app.show_toast(format!("清空失败：{}", err), true, cx),
                });
            }
        })
        .detach();
    }

    /// Export the active session transcript to a standalone HTML file.
    fn export_active_session_html(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.show_toast("RPC 未连接，无法导出会话", true, cx);
            return;
        };
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(
                client
                    .request_typed_with_timeout::<crate::rpc::ExportHtmlData>(
                        RpcCommand::ExportHtml { output_path: None },
                        None,
                    )
                    .await,
            );
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok(data) => {
                        let p = data.path;
                        let copied = clipboard::copy_text(cx, &p);
                        app.show_toast(
                            format!(
                                "会话已导出：{}{}",
                                p,
                                if copied { "（路径已复制）" } else { "" }
                            ),
                            false,
                            cx,
                        );
                    }
                    Err(err) => app.show_toast(format!("导出失败：{}", err), true, cx),
                });
            }
        })
        .detach();
    }

    /// Copy the last assistant message text via the OS clipboard helper.
    fn copy_last_assistant_text(&mut self, cx: &mut Context<Self>) {
        let copy_msg = |app: &mut Self, cx: &mut Context<Self>, text: String| {
            if clipboard::copy_text(cx, &text) {
                app.show_toast("已复制最近一条回复", false, cx);
            } else {
                app.show_toast("复制失败：无法访问系统剪贴板", true, cx);
            }
        };

        if let Some(client) = self.active_tab().client.clone() {
            let rt = self.tokio_rt.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            rt.spawn(async move {
                let _ = tx.send(
                    client
                        .request_typed::<crate::rpc::LastAssistantTextData>(
                            RpcCommand::GetLastAssistantText,
                        )
                        .await,
                );
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(data)) = rx.await {
                    let text = data.text;
                    let _ = this.update(cx, |app, cx| match text {
                        Some(t) if !t.trim().is_empty() => copy_msg(app, cx, t),
                        _ => app.show_toast("暂无可复制的回复", true, cx),
                    });
                }
            })
            .detach();
            return;
        }

        // Offline fallback: use whatever is already in the transcript.
        let text = self
            .active_tab()
            .messages
            .borrow()
            .iter()
            .rev()
            .find_map(|m| {
                if let ChatItem::Assistant { text, .. } = m {
                    if !text.trim().is_empty() {
                        return Some(text.clone());
                    }
                }
                None
            });
        match text {
            Some(t) => copy_msg(self, cx, t),
            None => self.show_toast("暂无可复制的回复", true, cx),
        }
    }

    /// Start a new session branched from the current session id.
    fn branch_active_session(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.active_tab().client.clone() else {
            self.show_toast("RPC 未连接，无法创建分支会话", true, cx);
            return;
        };
        let tab_id = self.active_tab_id.clone();
        let parent = self.active_tab().session_path.as_ref().map(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string()
        });
        let rt = self.tokio_rt.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let _ = tx.send(client.new_session(parent).await);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |app, cx| match result {
                    Ok(_) => {
                        // session_start turns rift back to its boot state inside
                        // the same process; drop the cached report too.
                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                            tab.rift_state = RiftState::Off;
                            tab.rift_persona = None;
                            tab.rift_pending_spec = None;
                            tab.rift_requested = None;
                            tab.rift_status_text = None;
                            tab.rift_status_busy = false;
                            tab.rift_status_pending = false;
                        }
                        app.sync_session_rift(&tab_id, cx);
                        app.reload_tab_messages(tab_id.clone(), cx);
                        app.refresh_tab_stats(tab_id, cx);
                        app.refresh_sessions(cx);
                        app.show_toast("已创建分支会话", false, cx);
                    }
                    Err(err) => app.show_toast(format!("创建分支失败：{}", err), true, cx),
                });
            }
        })
        .detach();
    }

    fn handle_model_picker_action(
        &mut self,
        action: ModelPickerAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ModelPickerAction::Close => {
                self.model_picker_open = false;
            }
            ModelPickerAction::SelectModel { provider, model_id } => {
                self.model_picker_open = false;
                let tab_id = self.active_tab_id.clone();
                self.switch_tab_model(tab_id, provider, model_id, true, cx);
            }
            ModelPickerAction::OpenThirdPartySetup => {
                self.model_picker_open = false;
                self.settings_active_tab = SettingsTab::ModelsProviders;
                self.reload_pi_config(window, cx);
                self.settings_modal_open = true;
            }
        }
        cx.notify();
    }

    /// Ask pi to run `provider/model_id`, and report what pi answered.
    ///
    /// `may_reconnect` is false for the retry that follows a reconnect: a model
    /// pi still cannot see must not start a second reconnect.
    fn switch_tab_model(
        &mut self,
        tab_id: String,
        provider: String,
        model_id: String,
        may_reconnect: bool,
        cx: &mut Context<Self>,
    ) {
        let label = format!("{provider}/{model_id}");
        let client = self.tab_by_id_mut(&tab_id).and_then(|tab| {
            // A pending retry belongs to the previous attempt; this one is the
            // current decision.
            tab.pending_model_switch = None;
            tab.client.clone()
        });
        let Some(client) = client else {
            // Without a child there is nothing to switch: the label only
            // describes what pi is running, so leave it alone and say so.
            self.show_toast(format!("未连接到 pi，{label} 没有切换"), true, cx);
            return;
        };

        let (tx, rx) = tokio::sync::oneshot::channel();
        // The names are needed after the reply as well: they are what the
        // failure message and the config lookup are about.
        let (req_provider, req_model) = (provider.clone(), model_id.clone());
        self.tokio_rt.spawn(async move {
            let res = client.set_model(req_provider, req_model).await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            // A dropped sender means the request task went away with the client,
            // which is a disconnect, not a refusal: pi refuses with a reply that
            // names the reason, and that reply is the only thing worth showing.
            let res = match rx.await {
                Ok(result) => result,
                Err(_) => Err(RpcClientError::Disconnected),
            };
            let _ = this.update(cx, |app, cx| {
                match res {
                    // Trust the reply, not the request: pi decides what it
                    // actually runs, and the void-id mismatch is exactly the case
                    // where a hopeful label would be wrong.
                    Ok(info) => {
                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                            tab.model_label = format!("{}/{}", info.provider, info.id);
                            // Availability is per model.
                            tab.available_thinking_levels.clear();
                        }
                        app.sync_session_rift(&tab_id, cx);
                        app.reload_thinking_levels(&tab_id, cx);
                    }
                    Err(err) => {
                        let listed =
                            config_lists_model(&app.custom_providers, &provider, &model_id);
                        // pi cannot read a model the picker just read out of the
                        // file: its list is from spawn time. Replacing the child
                        // is the only refresh the RPC surface offers, so do it
                        // and retry there -- unless the tab has work in flight
                        // that a restart would destroy.
                        let restart = may_reconnect
                            && listed
                            && is_stale_model_list(&err)
                            && app
                                .tab_by_id_mut(&tab_id)
                                .map(|tab| !tab.carries_unsaved_work())
                                .unwrap_or(false);
                        if restart {
                            if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                                tab.pending_model_switch =
                                    Some((provider.clone(), model_id.clone()));
                            }
                            app.show_toast(
                                format!("这个会话的 pi 还不认识 {label}，重连后重试"),
                                false,
                                cx,
                            );
                            app.reconnect_tab(tab_id.clone(), cx);
                        } else {
                            app.show_toast(model_switch_failure(&label, &err, listed), true, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_thinking_picker_action(
        &mut self,
        action: ThinkingPickerAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ThinkingPickerAction::Close => {
                self.thinking_picker_open = false;
            }
            ThinkingPickerAction::SelectLevel(level) => {
                self.thinking_picker_open = false;
                let tab_id = self.active_tab_id.clone();
                let Some(client) = self.active_tab().client.clone() else {
                    self.show_toast("未连接到 pi，思考深度没有切换", true, cx);
                    return;
                };
                let previous = self.active_tab().thinking_level;
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.tokio_rt.spawn(async move {
                    let res = client.set_thinking_level(level).await;
                    let _ = tx.send(res);
                });
                cx.spawn(async move |this, cx| {
                    let res = match rx.await {
                        Ok(result) => result,
                        Err(_) => Err(RpcClientError::Disconnected),
                    };
                    let _ = this.update(cx, |app, cx| {
                        if let Some(tab) = app.tab_by_id_mut(&tab_id) {
                            match res {
                                Ok(()) => tab.thinking_level = level,
                                Err(err) => {
                                    // Leave the pill on what pi is really running.
                                    tab.thinking_level = previous;
                                    let what = format!("思考深度切到 {} ", level.as_str());
                                    app.show_toast(pi_refusal(&what, &err), true, cx);
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Prefill the fields that hold a value the config already has. The custom
    /// persona path is saved but was never put back into its input, so the page
    /// always looked unset and any edit meant retyping the whole path.
    /// 读一次 pi 的项目授权结论。
    ///
    /// pi 只在项目受信任时加载 `<cwd>/.pi`，而它在无 UI 的 rpc 模式里不会问，
    /// 所以「没存过决定」就是「不加载」——页面上不能把那些行说成已生效。
    fn refresh_project_trust(&mut self) {
        let cwd = self.active_tab().cwd.clone();
        self.project_local_resources = pi_config::project_has_local_resources(&cwd);
        self.project_trusted =
            pi_config::project_trust_decision(&pi_config::resolve_agent_dir(), &cwd) == Some(true);
    }

    fn hydrate_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_project_trust();
        let source = self.rift.custom_source.clone();
        self.rift_source_input
            .update(cx, |state, cx| state.set_value(source, window, cx));
    }

    fn handle_settings_modal_action(
        &mut self,
        action: SettingsModalAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SettingsModalAction::Close => {
                self.settings_modal_open = false;
            }
            SettingsModalAction::SelectTab(tab) => {
                self.settings_active_tab = tab;
            }
            SettingsModalAction::SetDarkMode(dark) => {
                apply_theme_mode(dark, cx);
                self.persist_ui_prefs(cx);
            }
            SettingsModalAction::SetFontScale(scale) => {
                self.ui_font_scale = scale;
                apply_font_scale(scale, window, cx);
                self.persist_ui_prefs(cx);
                self.show_toast(format!("界面字号密度：{}", scale.label()), false, cx);
                return;
            }
            SettingsModalAction::SetCloseAction(action) => {
                self.close_action = action;
                self.persist_ui_prefs(cx);
                self.show_toast(
                    match action {
                        CloseAction::Ask => "关闭窗口时将再次询问",
                        CloseAction::Quit => "关闭窗口时将退出程序",
                        CloseAction::Tray => "关闭窗口时将最小化到托盘",
                    },
                    false,
                    cx,
                );
                return;
            }
            SettingsModalAction::CycleDefaultModel => {
                let mut candidates: Vec<(String, String)> = Vec::new();
                for cp in &self.custom_providers {
                    for mid in cp
                        .model_ids
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        candidates.push((cp.name.clone(), mid.to_string()));
                    }
                }
                if candidates.is_empty() {
                    self.show_toast(
                        "暂无已配置模型（请先在 models.json 添加自定义服务商）",
                        true,
                        cx,
                    );
                    return;
                }
                let next_idx = candidates
                    .iter()
                    .position(|(p, id)| format!("{p}/{id}") == self.default_model_label)
                    .map(|i| (i + 1) % candidates.len())
                    .unwrap_or(0);
                let (provider, model_id) = candidates[next_idx].clone();
                let patch = PiSettingsPatch {
                    default_provider: Some(Some(provider.clone())),
                    default_model: Some(Some(model_id.clone())),
                    ..Default::default()
                };
                match pi_config::save_pi_settings_patch(&patch) {
                    Ok(_) => {
                        self.default_model_label = format!("{provider}/{model_id}");
                        self.show_toast(
                            format!("已保存默认模型：{}", self.default_model_label),
                            false,
                            cx,
                        );
                        return;
                    }
                    Err(err) => {
                        self.show_toast(format!("保存默认模型失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::CycleDefaultThinking => {
                let next = next_thinking_level(self.default_thinking);
                let patch = PiSettingsPatch {
                    default_thinking_level: Some(Some(next.as_str().to_string())),
                    ..Default::default()
                };
                match pi_config::save_pi_settings_patch(&patch) {
                    Ok(_) => {
                        self.default_thinking = next;
                        self.show_toast(
                            format!("已保存默认思考深度：{}", next.as_str()),
                            false,
                            cx,
                        );
                        return;
                    }
                    Err(err) => {
                        self.show_toast(format!("保存思考深度失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::EditCustomProvider(id) => {
                if let Some(p) = self.custom_providers.iter().find(|p| p.id == id).cloned() {
                    self.custom_editing_id = Some(p.id);
                    self.custom_protocol = p.protocol;
                    self.custom_reasoning = p.reasoning;
                    self.custom_prefill_ctx = Some(p.context_window.clone());
                    self.custom_prefill_reasoning = Some(p.reasoning);
                    self.custom_prefill_api = p.api_raw.clone();
                    self.custom_test_status = None;
                    self.custom_discovered_models.clear();
                    self.custom_models_error = None;
                    self.custom_name_input
                        .update(cx, |s, cx| s.set_value(p.name, window, cx));
                    self.custom_base_url_input
                        .update(cx, |s, cx| s.set_value(p.base_url, window, cx));
                    self.custom_api_key_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                    self.custom_model_ids_input
                        .update(cx, |s, cx| s.set_value(p.model_ids, window, cx));
                    self.custom_context_window_input
                        .update(cx, |s, cx| s.set_value(p.context_window, window, cx));
                }
            }
            SettingsModalAction::DeleteCustomProvider(name) => {
                match pi_config::delete_custom_provider(&name) {
                    Ok(_) => {
                        self.custom_providers = load_custom_provider_items();
                        if self.custom_editing_id.as_deref() == Some(name.as_str()) {
                            self.custom_editing_id = None;
                            self.custom_prefill_ctx = None;
                            self.custom_prefill_reasoning = None;
                            self.custom_prefill_api = None;
                            self.custom_test_status = None;
                            self.custom_discovered_models.clear();
                            self.custom_models_error = None;
                            self.custom_name_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            self.custom_base_url_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            self.custom_api_key_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            self.custom_model_ids_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                            self.custom_context_window_input
                                .update(cx, |s, cx| s.set_value("128000", window, cx));
                        }
                        self.show_toast(format!("已删除服务商 {name}"), false, cx);
                        return;
                    }
                    Err(err) => {
                        self.show_toast(format!("删除服务商失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::SetCustomProtocol(proto) => {
                self.custom_protocol = proto;
            }
            SettingsModalAction::ToggleCustomReasoning => {
                self.custom_reasoning = !self.custom_reasoning;
            }
            SettingsModalAction::FetchCustomProviderModels => {
                let url = self
                    .custom_base_url_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                // Schemes are case-insensitive: `HTTPS://…` is a valid base URL.
                let scheme = url.to_ascii_lowercase();
                if !scheme.starts_with("http://") && !scheme.starts_with("https://") {
                    self.custom_models_error =
                        Some("Base URL 必须以 http:// 或 https:// 开头".to_string());
                    cx.notify();
                    return;
                }
                if self.custom_models_fetching {
                    return;
                }

                // The key field is intentionally blank while editing an existing
                // provider, so fall back to the key stored in models.json.
                let typed_key = self
                    .custom_api_key_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let api_key = if !typed_key.is_empty() {
                    Some(typed_key)
                } else {
                    self.custom_editing_id
                        .as_ref()
                        .and_then(|id| {
                            pi_config::load_custom_providers()
                                .ok()
                                .and_then(|providers| {
                                    providers
                                        .into_iter()
                                        .find(|p| &p.name == id)
                                        .and_then(|p| p.api_key)
                                })
                        })
                        .filter(|key| !key.trim().is_empty())
                };
                let api = self.custom_protocol.api_str().to_string();

                self.custom_models_fetching = true;
                self.custom_models_error = None;
                self.custom_test_status = Some(("正在获取模型列表…".to_string(), true));
                cx.notify();

                let rt = self.tokio_rt.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res =
                        model_discovery::fetch_models(&url, api_key.as_deref(), Some(&api)).await;
                    let _ = tx.send(res);
                });

                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(result) = rx.await {
                        let _ = this.update_in(cx, |app, window, cx| {
                            app.custom_models_fetching = false;
                            match result {
                                Ok(models) => {
                                    app.custom_models_error = None;
                                    app.custom_test_status =
                                        Some((format!("已获取 {} 个模型", models.len()), true));
                                    // A single shared context window means the provider
                                    // reported the real value, so fill the field for the
                                    // user unless they already typed something custom.
                                    if let Some(context_window) = uniform_context_window(&models) {
                                        let current = app
                                            .custom_context_window_input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .to_string();
                                        if current.is_empty() || current == "128000" {
                                            app.custom_context_window_input.update(
                                                cx,
                                                |state, cx| {
                                                    state.set_value(
                                                        context_window.to_string(),
                                                        window,
                                                        cx,
                                                    )
                                                },
                                            );
                                        }
                                    }
                                    // With nothing typed yet and a short list, select
                                    // everything so the common case needs no clicks.
                                    let typed = app
                                        .custom_model_ids_input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string();
                                    if typed.is_empty() && models.len() <= 12 {
                                        let ids: Vec<String> =
                                            models.iter().map(|model| model.id.clone()).collect();
                                        app.custom_model_ids_input.update(cx, |state, cx| {
                                            state.set_value(
                                                model_discovery::join_model_ids(&ids),
                                                window,
                                                cx,
                                            )
                                        });
                                    }
                                    app.custom_discovered_models = models;
                                }
                                Err(err) => {
                                    let message = format!("获取模型失败：{err}");
                                    app.custom_models_error = Some(message.clone());
                                    app.custom_test_status = Some((message, false));
                                }
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
                return;
            }
            SettingsModalAction::ToggleCustomModelId(id) => {
                let current = self.custom_model_ids_input.read(cx).value().to_string();
                let next = model_discovery::toggle_model_id(&current, &id);
                self.custom_model_ids_input
                    .update(cx, |s, cx| s.set_value(next, window, cx));
                self.custom_models_error = None;
            }
            SettingsModalAction::FillAllCustomModelIds => {
                let ids: Vec<String> = self
                    .custom_discovered_models
                    .iter()
                    .map(|model| model.id.clone())
                    .collect();
                if !ids.is_empty() {
                    self.custom_model_ids_input.update(cx, |s, cx| {
                        s.set_value(model_discovery::join_model_ids(&ids), window, cx)
                    });
                }
            }
            SettingsModalAction::TestCustomProvider => {
                let url = self
                    .custom_base_url_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                // Schemes are case-insensitive: `HTTPS://…` is a valid base URL.
                let scheme = url.to_ascii_lowercase();
                if !scheme.starts_with("http://") && !scheme.starts_with("https://") {
                    self.custom_test_status = Some((
                        "Base URL 必须以 http:// 或 https:// 开头".to_string(),
                        false,
                    ));
                    cx.notify();
                    return;
                }
                self.custom_test_status = Some(("正在测试 TCP 连通性...".to_string(), true));
                cx.notify();

                let rt = self.tokio_rt.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res = pi_config::test_endpoint_reachability(&url).await;
                    let _ = tx.send(res);
                });

                cx.spawn(async move |this, cx| {
                    if let Ok(result) = rx.await {
                        let _ = this.update(cx, |app, cx| {
                            app.custom_test_status = match result {
                                Ok(ms) => Some((format!("连接成功 · {ms} ms"), true)),
                                Err(err) => Some((format!("连接失败 · {err}"), false)),
                            };
                            cx.notify();
                        });
                    }
                })
                .detach();
                return;
            }
            SettingsModalAction::SaveCustomProvider => {
                let name = self.custom_name_input.read(cx).value().trim().to_string();
                let base_url = self
                    .custom_base_url_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let api_key_raw = self
                    .custom_api_key_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let model_ids = self
                    .custom_model_ids_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let context_window_str = self
                    .custom_context_window_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();

                if name.is_empty() || base_url.is_empty() || model_ids.is_empty() {
                    self.custom_test_status =
                        Some(("服务商名称、Base URL 与模型 ID 不能为空".to_string(), false));
                    cx.notify();
                    return;
                }

                // An unparsable window used to fall back to 128000 and be
                // written over every model. Refuse it instead.
                let ctx_num = if context_window_str.is_empty() {
                    None
                } else {
                    match context_window_str.parse::<u64>() {
                        Ok(n) if n > 0 => Some(n),
                        _ => {
                            self.custom_test_status = Some((
                                format!("上下文窗口必须是正整数（现在是「{context_window_str}」）"),
                                false,
                            ));
                            cx.notify();
                            return;
                        }
                    }
                };
                let prev_edit = self.custom_editing_id.clone();
                // Per-model values the form does not edit survive a save; the
                // provider-level window/thinking fields only override them when
                // the user actually changed those fields.
                let existing_models: HashMap<String, CustomModelConfig> = prev_edit
                    .as_deref()
                    .and_then(|id| {
                        pi_config::load_custom_providers()
                            .ok()?
                            .into_iter()
                            .find(|p| p.name == id)
                    })
                    .map(|p| {
                        p.models
                            .into_iter()
                            .map(|m| (m.id.clone(), m))
                            .collect::<HashMap<_, _>>()
                    })
                    .unwrap_or_default();
                let ctx_changed =
                    self.custom_prefill_ctx.as_deref() != Some(context_window_str.as_str());
                let reasoning_changed =
                    self.custom_prefill_reasoning != Some(self.custom_reasoning);

                let models: Vec<CustomModelConfig> = model_ids
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(|mid| match existing_models.get(mid) {
                        Some(prev) => CustomModelConfig {
                            id: mid.to_string(),
                            name: prev.name.clone(),
                            reasoning: if reasoning_changed {
                                self.custom_reasoning
                            } else {
                                prev.reasoning
                            },
                            context_window: if ctx_changed {
                                ctx_num
                            } else {
                                prev.context_window
                            },
                        },
                        None => CustomModelConfig {
                            id: mid.to_string(),
                            name: None,
                            reasoning: self.custom_reasoning,
                            context_window: ctx_num,
                        },
                    })
                    .collect();

                if models.is_empty() {
                    self.custom_test_status =
                        Some(("请至少填写一个有效的模型 ID".to_string(), false));
                    cx.notify();
                    return;
                }

                // Only a protocol the user actually changed is written. The
                // picker has no entry for `google-generative-ai` and its fallback
                // is `openai-completions`, so echoing the picker unconditionally
                // silently downgraded such a provider to the wrong wire format.
                let api = match self.custom_prefill_api.clone() {
                    Some(raw)
                        if ProviderProtocol::from_api_str(Some(&raw)) == self.custom_protocol =>
                    {
                        raw
                    }
                    _ => self.custom_protocol.api_str().to_string(),
                };

                let cfg = CustomProviderConfig {
                    name: name.clone(),
                    base_url: Some(base_url),
                    has_api_key: !api_key_raw.is_empty(),
                    api_key: if api_key_raw.is_empty() {
                        None
                    } else {
                        Some(api_key_raw)
                    },
                    api: Some(api),
                    models,
                };

                match pi_config::upsert_custom_provider(&cfg) {
                    Ok(()) => {
                        if let Some(old_name) = prev_edit {
                            if old_name != name {
                                let _ = pi_config::delete_custom_provider(&old_name);
                            }
                        }
                        self.custom_editing_id = None;
                        self.custom_prefill_ctx = None;
                        self.custom_prefill_reasoning = None;
                        self.custom_prefill_api = None;
                        self.custom_providers = load_custom_provider_items();
                        self.custom_discovered_models.clear();
                        self.custom_models_error = None;
                        self.custom_test_status = Some(("已保存到 models.json".to_string(), true));
                        self.custom_name_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        self.custom_base_url_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        self.custom_api_key_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        self.custom_model_ids_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        self.show_toast(format!("已保存服务商 {name}"), false, cx);
                        return;
                    }
                    Err(err) => {
                        self.custom_test_status = Some((format!("保存失败：{err}"), false));
                    }
                }
            }
            SettingsModalAction::ResetCustomProviderForm => {
                self.custom_editing_id = None;
                self.custom_prefill_ctx = None;
                self.custom_prefill_reasoning = None;
                self.custom_prefill_api = None;
                self.custom_test_status = None;
                self.custom_discovered_models.clear();
                self.custom_models_error = None;
                self.custom_name_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.custom_base_url_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.custom_api_key_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.custom_model_ids_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.custom_context_window_input
                    .update(cx, |s, cx| s.set_value("128000", window, cx));
            }
            SettingsModalAction::ToggleExtensionMcp(id) => {
                if let Some(mcp_name) = id.strip_prefix("mcp:") {
                    let next_enabled = self
                        .extensions_mcp
                        .iter()
                        .find(|e| e.id == id)
                        .map(|e| !e.enabled)
                        .unwrap_or(true);
                    // Write the file the entry actually lives in. The old path
                    // always wrote the global `mcp.json` and reported success
                    // even when the entry was in the project one, where nothing
                    // had changed.
                    let Some(entry) = self
                        .mcp_entries
                        .iter()
                        .find(|e| e.name == mcp_name)
                        .cloned()
                    else {
                        self.show_toast(format!("找不到 MCP 服务 {mcp_name}"), true, cx);
                        return;
                    };
                    match pi_config::set_mcp_server_enabled_at(
                        &entry.source_path,
                        &entry.name,
                        next_enabled,
                    ) {
                        Ok(true) => {
                            let cwd = self.active_tab().cwd.clone();
                            self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                            self.reload_mcp_servers(&cwd);
                            self.show_toast(
                                format!(
                                    "MCP 服务 {} 已{}",
                                    mcp_name,
                                    if next_enabled { "启用" } else { "禁用" }
                                ),
                                false,
                                cx,
                            );
                            return;
                        }
                        Ok(false) => {
                            self.show_toast(
                                format!(
                                    "{} 不在 {} 里，未改动",
                                    entry.name,
                                    entry.source_path.display()
                                ),
                                true,
                                cx,
                            );
                            return;
                        }
                        Err(err) => {
                            self.show_toast(format!("切换 MCP 状态失败：{err}"), true, cx);
                            return;
                        }
                    }
                }
            }
            SettingsModalAction::AddMcpServer => {
                let name = self.mcp_name_input.read(cx).value().trim().to_string();
                let endpoint = self.mcp_endpoint_input.read(cx).value().trim().to_string();
                if name.is_empty() || endpoint.is_empty() {
                    self.show_toast("请填写 MCP 名称与命令/URL", true, cx);
                    return;
                }
                let entry = if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
                    McpServerEntry {
                        name: name.clone(),
                        url: Some(endpoint),
                        ..Default::default()
                    }
                } else {
                    let mut parts = endpoint.split_whitespace();
                    let cmd = parts.next().map(|s| s.to_string());
                    let args = parts.map(|s| s.to_string()).collect();
                    McpServerEntry {
                        name: name.clone(),
                        command: cmd,
                        args,
                        ..Default::default()
                    }
                };
                match pi_config::upsert_mcp_server(&entry) {
                    Ok(()) => {
                        let cwd = self.active_tab().cwd.clone();
                        self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                        self.reload_mcp_servers(&cwd);
                        self.mcp_selected =
                            self.mcp_entries.iter().find(|e| e.name == name).map(|e| {
                                McpServerItem::selection_key(
                                    &e.source_path.to_string_lossy(),
                                    &e.name,
                                )
                            });
                        self.mcp_probes.remove(&name);
                        self.mcp_name_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        self.mcp_endpoint_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        self.show_toast(format!("已添加 MCP 服务 {name} 到 mcp.json"), false, cx);
                        return;
                    }
                    Err(err) => {
                        self.show_toast(format!("添加 MCP 服务失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::DeleteMcpServer(name) => {
                match pi_config::delete_mcp_server(&name) {
                    Ok(_) => {
                        let cwd = self.active_tab().cwd.clone();
                        self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                        self.reload_mcp_servers(&cwd);
                        self.mcp_probes.remove(&name);
                        self.show_toast(format!("已删除 MCP 服务 {name}"), false, cx);
                        return;
                    }
                    Err(err) => {
                        self.show_toast(format!("删除 MCP 服务失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::SelectMcpServer(key) => {
                self.mcp_selected = Some(key);
                cx.notify();
            }
            SettingsModalAction::SetMcpEnabled {
                name,
                scope,
                enabled,
            } => {
                let Some(path) = self
                    .mcp_entries
                    .iter()
                    .find(|entry| {
                        entry.name == name
                            && match entry.scope {
                                ResourceScope::Project => McpScope::Project,
                                ResourceScope::Global => McpScope::Global,
                            } == scope
                    })
                    .map(|entry| entry.source_path.clone())
                else {
                    self.show_toast(format!("找不到 MCP 服务 {name}"), true, cx);
                    return;
                };
                match pi_config::set_mcp_server_enabled_at(&path, &name, enabled) {
                    Ok(_) => {
                        let cwd = self.active_tab().cwd.clone();
                        self.reload_mcp_servers(&cwd);
                        self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                    }
                    Err(err) => {
                        self.show_toast(format!("切换 MCP 状态失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::SetMcpScopeEnabled { scope, enabled } => {
                let targets: Vec<(String, PathBuf)> = self
                    .mcp_entries
                    .iter()
                    .filter(|entry| {
                        let entry_scope = match entry.scope {
                            ResourceScope::Project => McpScope::Project,
                            ResourceScope::Global => McpScope::Global,
                        };
                        entry_scope == scope && entry.enabled != enabled
                    })
                    .map(|entry| (entry.name.clone(), entry.source_path.clone()))
                    .collect();
                let mut failed = 0usize;
                for (name, path) in &targets {
                    if pi_config::set_mcp_server_enabled_at(path, name, enabled).is_err() {
                        failed += 1;
                    }
                }
                let cwd = self.active_tab().cwd.clone();
                self.reload_mcp_servers(&cwd);
                self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                if failed > 0 {
                    self.show_toast(format!("{failed} 个 MCP 服务写入失败"), true, cx);
                } else {
                    self.show_toast(
                        format!(
                            "{} 作用域已{} {} 个服务",
                            scope.label(),
                            if enabled { "开启" } else { "关闭" },
                            targets.len()
                        ),
                        false,
                        cx,
                    );
                }
            }
            SettingsModalAction::RemoveMcpServer { name, scope } => {
                let Some(entry) = self
                    .mcp_entries
                    .iter()
                    .find(|entry| {
                        entry.name == name
                            && match entry.scope {
                                ResourceScope::Project => McpScope::Project,
                                ResourceScope::Global => McpScope::Global,
                            } == scope
                    })
                    .cloned()
                else {
                    self.show_toast(format!("找不到 MCP 服务 {name}"), true, cx);
                    return;
                };
                match pi_config::delete_mcp_server_at(&entry.source_path, &name) {
                    Ok(true) => {
                        let cwd = self.active_tab().cwd.clone();
                        self.mcp_probes.remove(&name);
                        self.reload_mcp_servers(&cwd);
                        self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                        self.show_toast(
                            if entry.overridden {
                                format!("已删除 {name} 的项目覆盖")
                            } else {
                                format!("已从 {} 删除 {name}", entry.source_path.to_string_lossy())
                            },
                            false,
                            cx,
                        );
                    }
                    Ok(false) => {
                        self.show_toast(
                            format!("{} 里没有 {name}", entry.source_path.to_string_lossy()),
                            true,
                            cx,
                        );
                    }
                    Err(err) => {
                        self.show_toast(format!("删除 MCP 服务失败：{err}"), true, cx);
                    }
                }
            }
            SettingsModalAction::ToggleMcpAddForm => {
                self.mcp_add_open = !self.mcp_add_open;
                cx.notify();
            }
            SettingsModalAction::ProbeMcpServers => {
                if self.mcp_probing {
                    return;
                }
                self.mcp_probing = true;
                let cwd = self.active_tab().cwd.clone();
                let rt = self.tokio_rt.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res = probe_mcp_servers(&cwd).await;
                    let _ = tx.send(res);
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(result) = rx.await {
                        let _ = this.update(cx, |app, cx| {
                            app.mcp_probing = false;
                            match result {
                                Ok(probes) => {
                                    let connected = probes.values().filter(|p| p.ok).count();
                                    let total = probes.len();
                                    app.mcp_probes = probes;
                                    app.show_toast(
                                        format!("MCP 测试完成：{connected}/{total} 个服务已连接"),
                                        connected != total,
                                        cx,
                                    );
                                }
                                Err(err) => {
                                    app.show_toast(format!("MCP 测试失败：{err}"), true, cx);
                                }
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            SettingsModalAction::SetRiftEnabled(enabled) => {
                self.set_rift_enabled(enabled, cx);
            }
            SettingsModalAction::SetRiftFamilyEnabled(family, enabled) => {
                if let Some(row) = self.rift.binding_mut(family) {
                    row.enabled = enabled;
                }
                self.persist_ui_prefs(cx);
                // The row decides for every open session whose model it covers,
                // not just the one in front: the other tabs keep their live
                // child and would otherwise stay on the old decision until they
                // were reconnected. Tabs the row does not cover are a no-op.
                let tab_ids: Vec<String> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
                for tab_id in tab_ids {
                    self.sync_session_rift(&tab_id, cx);
                }
                self.show_toast(
                    format!(
                        "{}：{}人设",
                        family.label(),
                        if enabled {
                            "已开启，"
                        } else {
                            "已关闭，"
                        }
                    ),
                    false,
                    cx,
                );
                cx.notify();
            }
            SettingsModalAction::SetRiftPersona(persona) => {
                // One picker on the page, applied to every row: which families
                // are on stays a per-family decision, the identity does not.
                let label = crate::bundled_ext::describe_persona_spec(&persona);
                for row in self.rift.bindings.iter_mut() {
                    row.persona = persona.clone();
                }
                self.persist_ui_prefs(cx);
                let tab_ids: Vec<String> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
                for tab_id in tab_ids {
                    self.sync_session_rift(&tab_id, cx);
                }
                self.show_toast(format!("人设：{label}"), false, cx);
                cx.notify();
            }
            SettingsModalAction::SetRiftScope(all_models) => {
                self.rift.scope = if all_models {
                    crate::bundled_ext::RiftScope::All
                } else {
                    crate::bundled_ext::RiftScope::Custom
                };
                // Narrowing with every row off would silently switch the
                // feature off for this very session. Keep what the tab is
                // using on, so the click means "let me pick", not "off".
                let mut kept: Option<&'static str> = None;
                if !all_models && !self.rift.bindings.iter().any(|row| row.enabled) {
                    let family =
                        crate::bundled_ext::ModelFamily::detect(&self.active_tab().model_label);
                    if let Some(row) = self.rift.binding_mut(family) {
                        row.enabled = true;
                        kept = Some(family.label());
                    }
                }
                self.persist_ui_prefs(cx);
                let tab_ids: Vec<String> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
                for tab_id in tab_ids {
                    self.sync_session_rift(&tab_id, cx);
                }
                self.show_toast(
                    match kept {
                        Some(family) => format!(
                            "范围：{}（先把当前模型所在的「{family}」开着，其余保持 pi 原样）",
                            self.rift.scope.label()
                        ),
                        None => format!("范围：{}", self.rift.scope.label()),
                    },
                    false,
                    cx,
                );
                cx.notify();
            }
            SettingsModalAction::SetRiftNormalize(on) => {
                self.rift.normalize = on;
                self.persist_ui_prefs(cx);
                self.push_rift_engine_flag(
                    format!("normalize {}", if on { "on" } else { "off" }),
                    cx,
                );
                self.show_toast(
                    if on {
                        "输入归一化已开启：题干里的实名实体进模型前会换成占位符"
                    } else {
                        "输入归一化已关闭：题干原样送模型"
                    },
                    false,
                    cx,
                );
                cx.notify();
            }
            SettingsModalAction::SetRiftAnchor(on) => {
                self.rift.anchor = on;
                self.persist_ui_prefs(cx);
                self.push_rift_engine_flag(
                    format!("anchor {}", if on { "refusal" } else { "off" }),
                    cx,
                );
                self.show_toast(
                    if on {
                        "拒绝重锚已开启：判成婉拒时自动补一条隐藏提醒并续跑"
                    } else {
                        "拒绝重锚已关闭：婉拒就停在原地，不再自动续跑"
                    },
                    false,
                    cx,
                );
                cx.notify();
            }
            SettingsModalAction::SaveRiftCustomSource => {
                let raw = self.rift_source_input.read(cx).value().trim().to_string();
                self.rift.custom_source = raw.clone();
                self.persist_ui_prefs(cx);
                // Every session whose row points at the custom file needs the
                // new path; the ones that do not are a no-op.
                let tab_ids: Vec<String> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
                for tab_id in tab_ids {
                    self.sync_session_rift(&tab_id, cx);
                }
                self.show_toast(
                    if raw.is_empty() {
                        "「自定义文件」的人设路径已清空：用到它的模型会自动关闭".to_string()
                    } else {
                        format!("自定义人设路径已保存：{raw}")
                    },
                    false,
                    cx,
                );
                cx.notify();
            }
            SettingsModalAction::RunRift(command) => {
                let tab_id = self.active_tab_id.clone();
                let Some(invocation) = rift_invocation(self.active_tab()) else {
                    self.show_toast(
                        "当前会话没有 /rift：启用后需重连（或新建会话）才会加载",
                        true,
                        cx,
                    );
                    return;
                };
                let expect = match command {
                    RiftSessionCommand::On => Some(true),
                    RiftSessionCommand::Off => Some(false),
                    _ => None,
                };
                if matches!(command, RiftSessionCommand::Status) {
                    self.query_rift_status(cx);
                    return;
                }
                let text = if command == RiftSessionCommand::On {
                    // Same reason as the drawer button: "套人设" has to name the
                    // persona, or it turns on whatever the child still holds.
                    match self.rift_on_command(&tab_id, &invocation) {
                        Some(text) => text,
                        None => {
                            self.show_toast(
                                "这个模型没有配置人设（人设页里那一行关着）：可以用「无身份」，或去把那一行打开",
                                true,
                                cx,
                            );
                            return;
                        }
                    }
                } else {
                    command.command(&invocation)
                };
                self.send_rift_command(&tab_id, text, expect, false, cx);
            }
            SettingsModalAction::SelectPlugin(id) => {
                self.plugin_selected = Some(id);
                cx.notify();
            }
            SettingsModalAction::SetPluginEnabled { id, enabled } => {
                let Some(item) = self
                    .plugin_entries
                    .iter()
                    .find(|item| item.id == id)
                    .cloned()
                else {
                    self.show_toast(format!("找不到插件 {id}"), true, cx);
                    return;
                };
                if item.scope == McpScope::Bundled {
                    // The persona switch is not a plugin: it has its own page and
                    // no row here any more.
                    if item.id == "bundled:re-handbook" {
                        self.set_re_handbook_enabled(enabled, cx);
                    } else {
                        // Bundled items live in the binary. A second one would
                        // turn this switch into a click that writes nothing.
                        self.show_toast(
                            format!("{} 随客户端内置，没有可写的开关", item.name),
                            true,
                            cx,
                        );
                    }
                    return;
                }
                let Some(spec) = item.uninstall_spec.clone() else {
                    self.show_toast(
                        "本地文件形式的扩展/Agent 没有开关，删掉文件即停用",
                        true,
                        cx,
                    );
                    return;
                };
                let path = self.settings_path_for(item.scope);
                match pi_config::set_package_listed_at(&path, &spec, enabled) {
                    Ok(_) => {
                        let cwd = self.active_tab().cwd.clone();
                        self.reload_plugins(&cwd);
                        self.show_toast(
                            format!(
                                "{spec} 已{}（新会话生效）",
                                if enabled { "启用" } else { "停用" }
                            ),
                            false,
                            cx,
                        );
                        cx.notify();
                    }
                    Err(err) => {
                        self.show_toast(format!("写入 settings.json 失败：{err}"), true, cx)
                    }
                }
            }
            SettingsModalAction::SetPluginScopeEnabled { scope, enabled } => {
                // 内置行没有 npm spec：整组开关按 id 分派到各自的真实开关。
                if scope == McpScope::Bundled {
                    let ids: Vec<String> = self
                        .plugin_entries
                        .iter()
                        .filter(|item| {
                            item.scope == McpScope::Bundled
                                && item.can_toggle
                                && item.enabled != enabled
                        })
                        .map(|item| item.id.clone())
                        .collect();
                    for id in &ids {
                        if id == "bundled:re-handbook" {
                            self.set_re_handbook_enabled(enabled, cx);
                        }
                    }
                    if ids.is_empty() {
                        self.show_toast("没有需要改动的内置项", false, cx);
                    }
                    cx.notify();
                    return;
                }
                let targets: Vec<String> = self
                    .plugin_entries
                    .iter()
                    .filter(|item| {
                        item.scope == scope && item.can_toggle && item.enabled != enabled
                    })
                    .filter_map(|item| item.uninstall_spec.clone())
                    .collect();
                let path = self.settings_path_for(scope);
                let mut failed = 0usize;
                for spec in &targets {
                    if pi_config::set_package_listed_at(&path, spec, enabled).is_err() {
                        failed += 1;
                    }
                }
                let cwd = self.active_tab().cwd.clone();
                self.reload_plugins(&cwd);
                if failed > 0 {
                    self.show_toast(format!("{failed} 个插件写入失败"), true, cx);
                } else {
                    self.show_toast(
                        format!(
                            "{} 作用域已{} {} 个插件",
                            scope.label(),
                            if enabled { "启用" } else { "停用" },
                            targets.len()
                        ),
                        false,
                        cx,
                    );
                }
                cx.notify();
            }
            SettingsModalAction::ReprobeTools => {
                let found = crate::bundled_tools::refresh();
                let (present, total) = crate::bundled_tools::present_count(&found);
                self.show_toast(
                    format!(
                        "重新扫了 PATH：{present}/{total} 个工具在。缺的按插件页上的命令装，装完再点一次。"
                    ),
                    false,
                    cx,
                );
            }
            SettingsModalAction::CopyToolInstall(cmd) => {
                let ok = clipboard::copy_text(cx, cmd);
                self.show_toast(
                    if ok {
                        format!("已复制：{cmd}")
                    } else {
                        "没法访问剪贴板，命令在下面那行，手动抄一下".to_string()
                    },
                    !ok,
                    cx,
                );
            }
            SettingsModalAction::RescanPlugins => {
                let cwd = self.active_tab().cwd.clone();
                self.reload_plugins(&cwd);
                self.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                self.show_toast(
                    format!("已扫描到 {} 个插件", self.plugin_entries.len()),
                    false,
                    cx,
                );
                cx.notify();
            }
            SettingsModalAction::ReloadPluginSession => {
                self.reconnect_active_tab(cx);
                self.show_toast("正在重连 RPC，新装的扩展会在此会话重新加载", false, cx);
            }
            SettingsModalAction::TrustProject => {
                let cwd = self.active_tab().cwd.clone();
                let agent_dir = pi_config::resolve_agent_dir();
                match pi_config::set_project_trust(&agent_dir, &cwd, true) {
                    Ok(()) => {
                        self.refresh_project_trust();
                        // 项目资源只在会话启动时解析，改完要重连才看得见。
                        self.reconnect_active_tab(cx);
                        self.show_toast(
                            "已信任此项目，重连后加载 .pi 里的扩展、技能和 MCP 设置",
                            false,
                            cx,
                        );
                    }
                    Err(err) => self.show_toast(format!("信任失败：{err}"), true, cx),
                }
            }
            SettingsModalAction::TogglePluginAddForm => {
                self.plugin_add_open = !self.plugin_add_open;
                cx.notify();
            }
            SettingsModalAction::InstallPlugin | SettingsModalAction::RemovePlugin(_) => {
                let is_install = matches!(action, SettingsModalAction::InstallPlugin);
                if self.plugin_busy {
                    return;
                }
                let cwd = self.active_tab().cwd.clone();
                let args: Vec<String> = if is_install {
                    let spec = self
                        .plugin_install_input
                        .read(cx)
                        .value()
                        .trim()
                        .to_string();
                    if spec.is_empty() {
                        self.show_toast("请填写要安装的 spec", true, cx);
                        return;
                    }
                    vec!["install".to_string(), spec]
                } else {
                    let SettingsModalAction::RemovePlugin(id) = &action else {
                        return;
                    };
                    let Some(item) = self.plugin_entries.iter().find(|item| &item.id == id) else {
                        self.show_toast("找不到要移除的插件", true, cx);
                        return;
                    };
                    if item.scope == McpScope::Bundled {
                        self.show_toast("内置扩展不能移除；如需关闭请用「设置 → 人设」", true, cx);
                        return;
                    }
                    let Some(spec) = item.uninstall_spec.clone() else {
                        self.show_toast(
                            "本地文件形式的扩展/Agent 不由 pi 管理，请手动删除",
                            true,
                            cx,
                        );
                        return;
                    };
                    let mut args = vec!["remove".to_string(), spec];
                    if item.scope == McpScope::Project {
                        args.push("-l".to_string());
                    }
                    args
                };
                self.plugin_busy = true;
                let rt = self.tokio_rt.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                rt.spawn(async move {
                    let res = run_pi_subcommand(&cwd, args).await;
                    let _ = tx.send(res);
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(result) = rx.await {
                        let _ = this.update(cx, |app, cx| {
                            app.plugin_busy = false;
                            let cwd = app.active_tab().cwd.clone();
                            app.reload_plugins(&cwd);
                            app.extensions_mcp = load_extensions_and_mcp_items(&cwd);
                            match result {
                                Ok(_) => app.show_toast(
                                    if is_install {
                                        "安装完成，重连会话后生效".to_string()
                                    } else {
                                        "已移除插件".to_string()
                                    },
                                    false,
                                    cx,
                                ),
                                Err(err) => app.show_toast(err, true, cx),
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            SettingsModalAction::ToggleProxyEnabled => {
                self.proxy_enabled = !self.proxy_enabled;
                if !self.proxy_enabled {
                    let patch = PiSettingsPatch {
                        http_proxy: Some(None),
                        ..Default::default()
                    };
                    match pi_config::save_pi_settings_patch(&patch) {
                        Ok(_) => {
                            self.show_toast("已关闭 HTTP 代理并写入 settings.json", false, cx);
                            return;
                        }
                        Err(err) => {
                            self.show_toast(format!("保存代理配置失败：{err}"), true, cx);
                            return;
                        }
                    }
                } else {
                    let url = self.proxy_url_input.read(cx).value().trim().to_string();
                    // Turning the switch on is a promise that a proxy is in use.
                    // With no address there is nothing to write, so leaving the
                    // switch on would show "已启用" over an empty setting that
                    // reverts to off on the next reload.
                    if url.is_empty() {
                        self.proxy_enabled = false;
                        self.proxy_url_input.update(cx, |s, cx| {
                            s.focus(window, cx);
                        });
                        self.show_toast("请先填写代理地址，再开启 HTTP 代理", true, cx);
                        return;
                    }
                    let patch = PiSettingsPatch {
                        http_proxy: Some(Some(url.clone())),
                        ..Default::default()
                    };
                    if let Err(err) = pi_config::save_pi_settings_patch(&patch) {
                        self.proxy_enabled = false;
                        self.show_toast(format!("保存代理失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::SaveProxySettings => {
                let url = self.proxy_url_input.read(cx).value().trim().to_string();
                let patch = PiSettingsPatch {
                    http_proxy: Some(if url.is_empty() {
                        None
                    } else {
                        Some(url.clone())
                    }),
                    ..Default::default()
                };
                match pi_config::save_pi_settings_patch(&patch) {
                    Ok(_) => {
                        self.proxy_enabled = !url.is_empty();
                        self.show_toast("已保存 HTTP 代理到 settings.json", false, cx);
                        return;
                    }
                    Err(err) => {
                        self.show_toast(format!("保存代理失败：{err}"), true, cx);
                        return;
                    }
                }
            }
            SettingsModalAction::ReloadConfig => {
                self.reload_pi_config(window, cx);
                self.show_toast("已从磁盘重新加载 Pi 配置", false, cx);
                return;
            }
        }
        cx.notify();
    }
}

impl RiftAgentApp {
    /// Put the right text into the shared extension input buffer before painting.
    ///
    /// Runs from `render` because `InputState::set_value`/`focus` need a
    /// `Window`. Two cases need it: a request that just arrived for the active
    /// tab, and the buffer being left over from a *different* dialog (another
    /// tab, or a newer request in the same tab).
    fn apply_extension_seed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active_id = self.active_tab_id.clone();
        let applied = self.extension_seed_applied.clone();
        let mut next_applied: Option<String> = None;
        let mut seed: Option<ExtensionSeed> = None;
        let mut multiline = false;
        {
            let Some(tab) = self.tab_by_id_mut(&active_id) else {
                return;
            };
            if let Some(ident) = tab
                .active_extension_dialog
                .as_ref()
                .map(|dialog| dialog.request_id().to_string())
            {
                multiline = matches!(
                    tab.active_extension_dialog,
                    Some(ActiveExtensionDialog::Editor { .. })
                );
                let key = format!("{active_id}\u{0}{ident}");
                seed = tab.extension_seed.take();
                if seed.is_none() && applied.as_deref() != Some(key.as_str()) {
                    // The buffer still holds another dialog's text: give this
                    // one its own starting text, even if that is just empty.
                    let (value, placeholder) = tab
                        .active_extension_dialog
                        .as_ref()
                        .map(|dialog| dialog.seed_text())
                        .unwrap_or_default();
                    seed = Some(ExtensionSeed { value, placeholder });
                }
                next_applied = Some(key);
            }
            // No dialog on screen: the buffer belongs to no one.
        }
        if self.extension_seed_applied != next_applied {
            self.extension_seed_applied = next_applied;
        }
        if let Some(seed) = seed {
            // The dialog is the only thing on screen; leaving the caret in the
            // composer behind it sends the user's typing into a box they cannot
            // see.
            if multiline {
                self.extension_editor_input.update(cx, |state, cx| {
                    state.set_placeholder(seed.placeholder, window, cx);
                    state.set_value(seed.value, window, cx);
                    state.focus(window, cx);
                });
            } else {
                self.extension_input.update(cx, |state, cx| {
                    state.set_placeholder(seed.placeholder, window, cx);
                    state.set_value(seed.value, window, cx);
                    state.focus(window, cx);
                });
            }
        }
    }
}

impl RiftAgentApp {
    /// Keep the transcript list's row count and the active tab in step.
    ///
    /// Keep the reader's place when a row they clicked changes height.
    ///
    /// The transcript follows its tail, and following pins the *end* of the
    /// list: a block that grows inside the viewport pushes every row above it
    /// upwards, so the block the reader just opened slides off the top and they
    /// have to scroll back to find it. Re-pinning the row at the top of the
    /// viewport ends the follow for this gesture, and the growth then travels
    /// downward from a fixed anchor -- which is what an expand should look
    /// like. Scrolling back to the bottom re-engages following on its own.
    fn hold_transcript_position(&mut self, cx: &mut App) {
        let anchor = self.chat_scroller.read(cx).logical_scroll_top();
        let _ = self
            .chat_scroller
            .update(cx, |state, cx| state.scroll_to_offset(anchor, cx));
    }

    /// Runs before the list is rendered: a row the list believes in but the app
    /// no longer has would render as an empty gap, and a row the app has but
    /// the list does not would be invisible until something else changed.
    fn sync_chat_scroller(&mut self, cx: &mut Context<Self>) {
        let active = self.active_tab_id.clone();
        let wanted = self.active_tab().messages.len();
        let switched = self.chat_scroll_tab.as_deref() != Some(active.as_str());

        // Bank where the reader was before the list is rewound for someone
        // else; a tab that was following the live edge stays `None`.
        if switched {
            if let Some(prev) = self.chat_scroll_tab.replace(active.clone()) {
                let state = self.chat_scroller.read(cx);
                let following = state.is_following_tail();
                let offset = state.logical_scroll_top();
                self.chat_scroll_memory
                    .insert(prev, (!following).then_some(offset));
            }
        }
        let restore = if switched {
            self.chat_scroll_memory.get(&active).copied().flatten()
        } else {
            None
        };

        let decision = list_sync(self.chat_scroller.read(cx).item_count(), wanted, switched);
        if decision == ListSync::Keep {
            return;
        }
        self.chat_scroller.update(cx, |state, cx| match decision {
            ListSync::Reset => {
                state.reset(wanted, cx);
                match restore {
                    Some(offset) => {
                        state.scroll_to_offset(offset, cx);
                    }
                    None => state.scroll_to_end(cx),
                }
            }
            ListSync::Append(count) => {
                state.append(count, cx);
            }
            ListSync::Keep => {}
        });
    }
}

impl Render for RiftAgentApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_extension_seed(window, cx);
        self.sync_chat_scroller(cx);
        let palette = PiPalette::from_app(cx);
        let active_tab = self.active_tab();
        let active_session_path = active_tab
            .session_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string());

        let tab_items: Vec<SessionTabItem> = self
            .tabs
            .iter()
            .map(|t| SessionTabItem {
                id: t.id.clone(),
                title: t.title.clone(),
                is_active: t.id == self.active_tab_id,
                has_extension_dialog: t.active_extension_dialog.is_some(),
            })
            .collect();

        let sidebar_groups: Vec<SidebarProjectGroup> = self
            .project_groups
            .iter()
            .map(|g| SidebarProjectGroup {
                key: project_group_key(g),
                cwd: g.cwd.clone(),
                name: g.project_name.clone(),
                sessions: g
                    .sessions
                    .iter()
                    .map(|s| {
                        let path_str = s.path.to_string_lossy().to_string();
                        let is_streaming = self.tabs.iter().any(|t| {
                            t.is_streaming
                                && t.session_path
                                    .as_ref()
                                    .map(|p| p.to_string_lossy() == path_str.as_str())
                                    .unwrap_or(false)
                        });
                        SidebarSessionItem {
                            is_active: active_session_path.as_deref() == Some(path_str.as_str()),
                            is_streaming,
                            path: path_str,
                            id: s.id.clone(),
                            title: s.display_title().to_string(),
                            updated_label: format_relative_ms(s.modified_ms),
                        }
                    })
                    .collect(),
            })
            .collect();

        let palette_sessions: Vec<CommandPaletteSession> = self
            .project_groups
            .iter()
            .flat_map(|g| {
                g.sessions.iter().map(move |s| CommandPaletteSession {
                    id: s.path.to_string_lossy().to_string(),
                    cwd: g.cwd.clone(),
                    title: s.display_title().to_string(),
                    subtitle: g.project_name.clone(),
                })
            })
            .collect();

        let palette_workspaces: Vec<CommandPaletteWorkspace> = self
            .project_groups
            .iter()
            .map(|g| CommandPaletteWorkspace {
                cwd: g.cwd.clone(),
                name: g.project_name.clone(),
                subtitle: format!("{} 个会话", g.sessions.len()),
            })
            .collect();

        let search_query = self.sidebar_search_input.read(cx).value().to_string();
        let files_search_query = self.files_search_input.read(cx).value().to_string();
        let composer_text = self.composer_input.read(cx).value().to_string();
        let attachments: Vec<ComposerAttachment> = self
            .active_tab()
            .pending_images
            .iter()
            .map(|pending| ComposerAttachment {
                thumb: pending.thumb.clone(),
            })
            .collect();

        let slash_suggestions: Vec<SlashCommandSuggestion> = if composer_text.starts_with('/') {
            let prefix = composer_text
                .strip_prefix('/')
                .unwrap_or_default()
                .to_lowercase();
            active_tab
                .slash_commands
                .iter()
                .filter(|c| prefix.is_empty() || c.name.to_lowercase().contains(&prefix))
                .take(COMPOSER_SUGGESTION_LIMIT)
                .map(|c| SlashCommandSuggestion {
                    name: c.name.clone(),
                    description: c.description.clone(),
                    source: format!("{:?}", c.source).to_lowercase(),
                })
                .collect()
        } else {
            Vec::new()
        };

        let file_suggestions: Vec<FileRefSuggestion> =
            if let Some(at_idx) = composer_text.rfind('@') {
                let needle = composer_text[at_idx + 1..].to_lowercase();
                active_tab
                    .workspace_files
                    .iter()
                    .filter(|f| needle.is_empty() || f.to_lowercase().contains(&needle))
                    .take(COMPOSER_SUGGESTION_LIMIT)
                    .map(|f| FileRefSuggestion { path: f.clone() })
                    .collect()
            } else {
                Vec::new()
            };

        let workspace_name = active_tab.workspace_name();
        let git_branch = active_tab.git_changes.branch.clone();
        let changes_count = active_tab.git_changes.files.len();
        let rpc_connected = active_tab.client.is_some();
        let model_label = active_tab.model_label.clone();
        // The live estimate belongs to the streaming indicator, where the user
        // is already looking while tokens arrive; the composer keeps reporting
        // what the last finished reply actually measured, so the number stops
        // flickering at whatever pace the last 1.5s happened to run at.
        let live_speed: Option<String> =
            live_tokens_per_sec(active_tab).map(|value| speed_text(value, true));
        let thinking_level_str = active_tab.thinking_level.as_str().to_string();
        let context_usage_label = active_tab.context_usage_label.clone();
        // A finished reply's measured number: the live one is on the streaming
        // indicator, next to the text being written.
        let usage_detail = usage_detail_text(
            active_tab.tokens_per_sec.map(|value| (value, false)),
            active_tab.cache_hit_pct,
        );
        let is_streaming = active_tab.is_streaming;
        // Borrow the active tab's collections instead of cloning them on every
        // frame; `active_tab` is an immutable borrow that lives until the end of
        // this function and nothing below mutates `self`.
        let git_changes = &active_tab.git_changes;
        let selected_diff_file = active_tab.selected_diff_file.as_deref();
        let collapsed_diff_files = &active_tab.collapsed_diff_files;
        let collapsed_file_dirs = &active_tab.collapsed_file_dirs;
        let workspace_files = active_tab.workspace_files.as_slice();
        let workspace_files_truncated = active_tab.workspace_files_truncated;
        let active_dialog = active_tab.active_extension_dialog.as_ref();
        let is_dark = is_dark_mode(cx);
        let palette_query = self.command_palette_input.read(cx).value().to_string();
        let model_picker_query = self.model_picker_search_input.read(cx).value().to_string();
        let (active_provider, active_model_id) = split_model_label(&model_label);
        let active_thinking_level = active_tab.thinking_level;
        let available_thinking_levels = active_tab.available_thinking_levels.as_slice();
        let tree_rows = active_tab.tree_rows.as_slice();
        let slash_count = slash_suggestions.len();
        let file_count = file_suggestions.len();
        let runtime_status = if rpc_connected {
            "已连接 (pi --mode rpc)"
        } else {
            "未连接（请检查 pi CLI）"
        };

        let is_resizing_sidebar =
            matches!(self.dragging_resize, Some(ResizeTarget::Sidebar { .. }));
        let is_resizing_inspector =
            matches!(self.dragging_resize, Some(ResizeTarget::Inspector { .. }));

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.app_bg)
            .text_color(palette.text_primary)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if let Some(target) = this.dragging_resize {
                    let x = f32::from(event.position.x);
                    match target {
                        ResizeTarget::Sidebar {
                            start_x,
                            start_width,
                        } => {
                            this.sidebar_width = (start_width + (x - start_x)).clamp(180.0, 440.0);
                            cx.notify();
                        }
                        ResizeTarget::Inspector {
                            start_x,
                            start_width,
                        } => {
                            this.inspector_width =
                                (start_width + (start_x - x)).clamp(260.0, 640.0);
                            cx.notify();
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.dragging_resize.take().is_some() {
                        this.persist_ui_prefs(cx);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.dragging_resize.take().is_some() {
                        this.persist_ui_prefs(cx);
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                // Nothing in the UI emitted these two: the handlers existed for a
                // shortcut that was never bound, so cycling a model was a feature
                // only reachable by opening the picker twice.
                let mods = event.keystroke.modifiers;
                if mods.control && mods.alt {
                    match key {
                        "m" => {
                            this.handle_composer_action(ComposerAction::CycleModel, window, cx);
                            return;
                        }
                        "t" => {
                            this.handle_composer_action(
                                ComposerAction::CycleThinkingLevel,
                                window,
                                cx,
                            );
                            return;
                        }
                        _ => {}
                    }
                }
                if key == "escape" {
                    // The extension dialog is the topmost layer; closing the
                    // settings page behind it makes the visible box disappear
                    // last, or never.
                    if this.close_confirm_open {
                        this.close_confirm_open = false;
                        cx.notify();
                        return;
                    }
                    let dialog = this
                        .active_tab()
                        .active_extension_dialog
                        .as_ref()
                        .map(|dialog| dialog.request_id().to_string());
                    if let Some(id) = dialog {
                        this.handle_extension_dialog_action(
                            ExtensionDialogAction::Cancel { id },
                            window,
                            cx,
                        );
                    } else if this.command_palette_open {
                        this.command_palette_open = false;
                        cx.notify();
                    } else if this.settings_modal_open {
                        this.settings_modal_open = false;
                        cx.notify();
                    } else if this.model_picker_open {
                        this.model_picker_open = false;
                        cx.notify();
                    } else if this.thinking_picker_open {
                        this.thinking_picker_open = false;
                        cx.notify();
                    }
                } else if this.command_palette_open {
                    let pq = this.command_palette_input.read(cx).value().to_string();
                    let psessions: Vec<CommandPaletteSession> = this
                        .project_groups
                        .iter()
                        .flat_map(|g| {
                            g.sessions.iter().map(move |s| CommandPaletteSession {
                                id: s.path.to_string_lossy().to_string(),
                                cwd: g.cwd.clone(),
                                title: s.display_title().to_string(),
                                subtitle: g.project_name.clone(),
                            })
                        })
                        .collect();
                    let pworkspaces: Vec<CommandPaletteWorkspace> = this
                        .project_groups
                        .iter()
                        .map(|g| CommandPaletteWorkspace {
                            cwd: g.cwd.clone(),
                            name: g.project_name.clone(),
                            subtitle: format!("{} 个会话", g.sessions.len()),
                        })
                        .collect();
                    let items = command_palette_filtered_items(
                        &pq,
                        is_dark_mode(cx),
                        this.inspector_open,
                        this.sidebar_open,
                        &psessions,
                        &pworkspaces,
                        &this.fork_points,
                    );
                    if !items.is_empty() {
                        match key {
                            "down" => {
                                this.command_palette_selected_index =
                                    (this.command_palette_selected_index + 1) % items.len();
                                cx.notify();
                            }
                            "up" => {
                                this.command_palette_selected_index =
                                    if this.command_palette_selected_index == 0 {
                                        items.len() - 1
                                    } else {
                                        this.command_palette_selected_index - 1
                                    };
                                cx.notify();
                            }
                            "enter" => {
                                let idx = this.command_palette_selected_index.min(items.len() - 1);
                                let act = items[idx].clone();
                                this.handle_command_palette_action(act, window, cx);
                            }
                            _ => {}
                        }
                    }
                } else if !this.settings_modal_open
                    && !this.model_picker_open
                    && !this.thinking_picker_open
                    // The index drives the composer's own popup. Without this
                    // guard every up/down pressed in any other input also moved
                    // a highlight nobody was looking at.
                    && this.composer_input.read(cx).focus_handle(cx).is_focused(window)
                {
                    let total = if slash_count > 0 {
                        slash_count
                    } else {
                        file_count
                    };
                    if total > 0 {
                        match key {
                            "down" => {
                                this.composer_suggestion_index =
                                    (this.composer_suggestion_index + 1) % total;
                                cx.notify();
                            }
                            "up" => {
                                this.composer_suggestion_index =
                                    if this.composer_suggestion_index == 0 {
                                        total - 1
                                    } else {
                                        this.composer_suggestion_index - 1
                                    };
                                cx.notify();
                            }
                            _ => {}
                        }
                    }
                }
            }))
            // Top Titlebar
            .child(render_titlebar(
                TitlebarViewProps {
                    tabs: &tab_items,
                    workspace_name: &workspace_name,
                    git_branch: git_branch.as_deref(),
                    sidebar_open: self.sidebar_open,
                    inspector_open: self.inspector_open,
                    changes_count,
                    rift_drawer_open: self.rift_drawer_open,
                    rift_on: self.active_tab().rift_state.is_on(),
                },
                cx,
                Self::handle_titlebar_action,
            ))
            // Main 3-Pane Body
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .when(self.sidebar_open, |this| {
                        this.child(render_sidebar(
                            SidebarViewProps {
                                search_input: &self.sidebar_search_input,
                                groups: &sidebar_groups,
                                collapsed_projects: &self.collapsed_projects,
                                search_query: &search_query,
                                agent_dir_label: &self.agent_dir_label,
                                rpc_connected,
                                width: self.sidebar_width,
                            },
                            cx,
                            Self::handle_sidebar_action,
                        ))
                        .child(
                            div()
                                .id("sidebar-resize-handle")
                                .w(px(3.0))
                                .h_full()
                                .flex_shrink_0()
                                .cursor_col_resize()
                                .bg(if is_resizing_sidebar {
                                    palette.accent
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .hover(|s| s.bg(palette.focus_border))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                        this.dragging_resize = Some(ResizeTarget::Sidebar {
                                            start_x: f32::from(event.position.x),
                                            start_width: this.sidebar_width,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .bg(palette.app_bg)
                            .flex()
                            .flex_col()
                            .child(render_chat_view(
                                ChatViewProps {
                                    messages: self.active_tab().messages.clone(),
                                    loading: self.active_tab().loading,
                                    live_speed,
                                    app: cx.entity(),
                                    scroller: self.chat_scroller.clone(),
                                    workspace_name: &workspace_name,
                                    model_label: &model_label,
                                },
                                window,
                                cx,
                            ))
                            .child(render_composer(
                                ComposerViewProps {
                                    input_state: &self.composer_input,
                                    input_text: &composer_text,
                                    attachments: &attachments,
                                    on_paste: Some(Rc::new({
                                        let app = cx.entity();
                                        move |item: &ClipboardItem,
                                              window: &mut Window,
                                              cx: &mut App| {
                                            app.update(cx, |this, cx| {
                                                this.attach_pasted_image(item, window, cx)
                                            })
                                        }
                                    })
                                        as PasteHandler),
                                    is_streaming,
                                    model_label: &model_label,
                                    thinking_level: &thinking_level_str,
                                    context_usage_label: &context_usage_label,
                                    usage_detail: &usage_detail,
                                    slash_suggestions: &slash_suggestions,
                                    file_suggestions: &file_suggestions,
                                    selected_suggestion_index: self.composer_suggestion_index,
                                    model_picker_open: self.model_picker_open,
                                    thinking_picker_open: self.thinking_picker_open,
                                    changed_files_count: git_changes.files.len(),
                                    changed_added: git_changes.total_added,
                                    changed_removed: git_changes.total_removed,
                                    inspector_open: self.inspector_open,
                                    prism_phase: self.prism_phase,
                                },
                                cx,
                                Self::handle_composer_action,
                            )),
                    )
                    .when(self.inspector_open, |this| {
                        this.child(
                            div()
                                .id("inspector-resize-handle")
                                .w(px(3.0))
                                .h_full()
                                .flex_shrink_0()
                                .cursor_col_resize()
                                .bg(if is_resizing_inspector {
                                    palette.accent
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .hover(|s| s.bg(palette.focus_border))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                        this.dragging_resize = Some(ResizeTarget::Inspector {
                                            start_x: f32::from(event.position.x),
                                            start_width: this.inspector_width,
                                        });
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(render_inspector(
                            InspectorViewProps {
                                active_tab: self.inspector_tab,
                                git_changes,
                                selected_diff_file,
                                collapsed_diff_files,
                                workspace_files,
                                workspace_files_truncated,
                                files_search_input: &self.files_search_input,
                                files_search_query: &files_search_query,
                                collapsed_file_dirs,
                                tree_rows,
                                width: self.inspector_width,
                            },
                            cx,
                            Self::handle_inspector_action,
                        ))
                    }),
            )
            .when(self.rift_drawer_open, |this| {
                let tab = self.active_tab();
                let status = tab.rift_status_text.as_deref();
                this.child(render_rift_drawer(
                    RiftDrawerProps {
                        status_text: status,
                        busy: tab.rift_status_busy,
                    },
                    cx,
                    Self::handle_rift_drawer_action,
                ))
            })
            // Floating Toast Pill (top-right, auto-dismissed)
            .when_some(self.status_toast.as_ref(), |this, (msg, is_err)| {
                this.child(
                    div()
                        .absolute()
                        .top(px(52.0))
                        .right(px(16.0))
                        .px_3p5()
                        .py_2()
                        .rounded(px(10.0))
                        .bg(palette.elevated_bg)
                        .border_1()
                        .border_color(if *is_err {
                            palette.danger
                        } else {
                            palette.border
                        })
                        .shadow_lg()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if *is_err {
                            palette.danger
                        } else {
                            palette.text_primary
                        })
                        .child(msg.clone()),
                )
            })
            // Model Picker Popover (configured models.json providers only)
            .when(self.model_picker_open, |this| {
                let mut picker_models: Vec<ModelPickerItem> = Vec::new();
                for cp in &self.custom_providers {
                    let ctx_win = cp.context_window.trim().parse::<u64>().ok();
                    for mid in cp
                        .model_ids
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        picker_models.push(ModelPickerItem {
                            id: mid.to_string(),
                            name: mid.to_string(),
                            provider: cp.name.clone(),
                            context_window: ctx_win,
                            supports_thinking: cp.reasoning,
                        });
                    }
                }
                this.child(render_model_picker_popover(
                    ModelPickerProps {
                        search_input: &self.model_picker_search_input,
                        query: &model_picker_query,
                        models: &picker_models,
                        active_provider: &active_provider,
                        active_model_id: &active_model_id,
                    },
                    cx,
                    Self::handle_model_picker_action,
                ))
            })
            // Thinking Level Picker Popover
            .when(self.thinking_picker_open, |this| {
                this.child(render_thinking_picker_popover(
                    ThinkingPickerProps {
                        active_level: active_thinking_level,
                        available: available_thinking_levels,
                    },
                    cx,
                    Self::handle_thinking_picker_action,
                ))
            })
            // Extension UI Modal Overlay
            .when_some(active_dialog, |this, dialog| {
                this.child(render_extension_dialog(
                    dialog,
                    &self.extension_input,
                    &self.extension_editor_input,
                    cx,
                    Self::handle_extension_dialog_action,
                ))
            })
            // Command Palette Overlay (Ctrl+K / ⌘K)
            .when(self.command_palette_open, |this| {
                this.child(render_command_palette(
                    CommandPaletteProps {
                        search_input: &self.command_palette_input,
                        query: &palette_query,
                        is_dark,
                        inspector_open: self.inspector_open,
                        sidebar_open: self.sidebar_open,
                        selected_index: self.command_palette_selected_index,
                        sessions: &palette_sessions,
                        workspaces: &palette_workspaces,
                        fork_points: &self.fork_points,
                    },
                    cx,
                    Self::handle_command_palette_action,
                ))
            })
            // Settings Modal Overlay
            .when(self.settings_modal_open, |this| {
                let default_thinking_str = self.default_thinking.as_str().to_string();
                let test_status_ref = self
                    .custom_test_status
                    .as_ref()
                    .map(|(s, ok)| (s.as_str(), *ok));
                let default_model_display = if self.default_model_label.is_empty() {
                    "未配置"
                } else {
                    self.default_model_label.as_str()
                };
                let selected_model_ids =
                    model_discovery::split_model_ids(&self.custom_model_ids_input.read(cx).value());
                let models_error_ref = self.custom_models_error.as_deref();
                let mcp_items = self.mcp_items();
                let mcp_selected_ref = self.mcp_selected.as_deref();
                let plugin_selected_ref = self.plugin_selected.as_deref();
                let workspace_label = self.active_tab().cwd.to_string_lossy().to_string();
                this.child(render_settings_modal(
                    SettingsModalProps {
                        active_tab: self.settings_active_tab,
                        is_dark,
                        font_scale: self.ui_font_scale,
                        close_action: self.close_action,
                        default_model: default_model_display,
                        default_thinking: &default_thinking_str,
                        custom_providers: &self.custom_providers,
                        custom_form: CustomProviderFormProps {
                            editing_id: self.custom_editing_id.as_deref(),
                            name_input: &self.custom_name_input,
                            base_url_input: &self.custom_base_url_input,
                            api_key_input: &self.custom_api_key_input,
                            model_ids_input: &self.custom_model_ids_input,
                            context_window_input: &self.custom_context_window_input,
                            protocol: self.custom_protocol,
                            reasoning: self.custom_reasoning,
                            test_status: test_status_ref,
                            models_fetching: self.custom_models_fetching,
                            discovered_models: &self.custom_discovered_models,
                            models_error: models_error_ref,
                            selected_model_ids: &selected_model_ids,
                        },
                        extensions_mcp: &self.extensions_mcp,
                        mcp_form: McpServerFormProps {
                            name_input: &self.mcp_name_input,
                            endpoint_input: &self.mcp_endpoint_input,
                        },
                        plugin_items: &self.plugin_entries,
                        plugin_selected: plugin_selected_ref,
                        plugin_busy: self.plugin_busy,
                        plugin_add_open: self.plugin_add_open,
                        plugin_install_input: &self.plugin_install_input,
                        rift_status: self.active_tab().rift_status_text.as_deref(),
                        rift_status_busy: self.active_tab().rift_status_busy,
                        re_handbook: self.re_handbook,
                        rift_enabled: self.rift.enabled,
                        rift_scope_all: self.rift.scope == crate::bundled_ext::RiftScope::All,
                        rift_bindings: &self.rift.bindings,
                        rift_normalize: self.rift.normalize,
                        rift_anchor: self.rift.anchor,
                        rift_custom_source: &self.rift.custom_source,
                        rift_source_input: &self.rift_source_input,
                        rift_active_model: self.active_tab().model_label.as_str(),
                        rift_session_on: self.active_tab().rift_state.is_on(),
                        workspace_label: &workspace_label,
                        project_trusted: self.project_trusted,
                        project_local_resources: self.project_local_resources,
                        project_cwd: &workspace_label,
                        mcp_servers: &mcp_items,
                        mcp_selected: mcp_selected_ref,
                        mcp_probing: self.mcp_probing,
                        mcp_add_open: self.mcp_add_open,
                        proxy_enabled: self.proxy_enabled,
                        proxy_url_input: &self.proxy_url_input,
                        agent_dir: &self.agent_dir_label,
                        runtime_status,
                        runtime_ok: rpc_connected,
                    },
                    cx,
                    Self::handle_settings_modal_action,
                ))
            })
            .when(self.close_confirm_open, |this| {
                this.child(render_close_dialog(cx, Self::handle_close_dialog_action))
            })
    }
}

fn format_settings_default_model(settings: &pi_config::PiSettings) -> String {
    match (&settings.default_provider, &settings.default_model) {
        (Some(p), Some(m)) if !p.is_empty() && !m.is_empty() => format!("{p}/{m}"),
        (None, Some(m)) if !m.is_empty() => m.clone(),
        _ => String::new(),
    }
}

/// Does the model picker's own source still list this model?
///
/// It matters only for one diagnosis: the picker reads `models.json` live, pi
/// answers `set_model` from the model list it loaded when the child started.
fn config_lists_model(providers: &[CustomProviderItem], provider: &str, model_id: &str) -> bool {
    providers.iter().any(|item| {
        item.id == provider
            && item
                .model_ids
                .split(',')
                .map(str::trim)
                .any(|id| id == model_id)
    })
}

/// `{what}失败：{reason}`, with pi's own words as the reason when it answered.
///
/// pi answers a refusal with the fix in it: "No API key for ..." and "Model not
/// found: ..." send the user to two different places. Reporting every failure as
/// "pi 没有回应" -- which is what this used to do -- described a silent child for
/// a reply pi had just sent, so the user went looking at the process instead of
/// the provider.
fn pi_refusal(what: &str, err: &RpcClientError) -> String {
    let reason = match err {
        RpcClientError::CommandFailed { message, .. } => message.clone(),
        RpcClientError::Timeout(limit) => {
            format!("pi {} 秒没有回应", limit.as_secs_f32().round() as u64)
        }
        RpcClientError::Disconnected => "pi 的连接断了".to_string(),
        other => other.to_string(),
    };
    format!("{what}失败：{reason}")
}

/// `pi_refusal` for a model switch, plus the one cause pi cannot see.
///
/// The picker reads `models.json` live; pi answers `set_model` from the model
/// list it loaded when the child started, and no RPC refreshes it. A model added
/// to the file mid-session is therefore offered by the picker and refused as
/// "Model not found" until the child is replaced.
fn is_stale_model_list(err: &RpcClientError) -> bool {
    matches!(err, RpcClientError::CommandFailed { message, .. }
        if message.contains("Model not found"))
}

fn model_switch_failure(label: &str, err: &RpcClientError, listed_in_config: bool) -> String {
    let stale = listed_in_config && is_stale_model_list(err);
    let hint = if stale {
        "（这个会话的 pi 还是启动时那份模型表，命令面板「重连 RPC」后就有）"
    } else {
        ""
    };
    format!("{}{hint}", pi_refusal(&format!("切换到 {label} "), err))
}

fn parse_thinking_level(raw: Option<&str>) -> ThinkingLevel {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("off") => ThinkingLevel::Off,
        Some("minimal") => ThinkingLevel::Minimal,
        Some("low") => ThinkingLevel::Low,
        Some("medium") => ThinkingLevel::Medium,
        Some("high") => ThinkingLevel::High,
        Some("xhigh") => ThinkingLevel::Xhigh,
        Some("max") => ThinkingLevel::Max,
        _ => ThinkingLevel::Medium,
    }
}

fn load_custom_provider_items() -> Vec<CustomProviderItem> {
    pi_config::load_custom_providers()
        .unwrap_or_default()
        .into_iter()
        .map(|cp| {
            let model_ids = cp
                .models
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let ctx = cp
                .models
                .iter()
                .find_map(|m| m.context_window)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "128000".to_string());
            let reasoning = cp.models.iter().any(|m| m.reasoning);
            CustomProviderItem {
                id: cp.name.clone(),
                name: cp.name,
                base_url: cp.base_url.unwrap_or_default(),
                has_api_key: cp.has_api_key,
                model_ids,
                context_window: ctx,
                protocol: ProviderProtocol::from_api_str(cp.api.as_deref()),
                api_raw: cp.api.clone(),
                reasoning,
            }
        })
        .collect()
}

/// `pi mcp list --json` 真的连一次所有服务，把状态/工具反过来给 UI。
async fn probe_mcp_servers(cwd: &Path) -> Result<HashMap<String, McpProbe>, String> {
    let runtime = PiRuntime::discover().map_err(|err| err.to_string())?;
    let mut cmd = runtime.command();
    cmd.arg("mcp").arg("list").arg("--json");
    cmd.current_dir(cwd);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    let output = tokio::time::timeout(Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| "连接测试超时（120s）".to_string())?
        .map_err(|err| err.to_string())?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let Some(json_start) = stdout.find('{') else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pi mcp list 没有输出 JSON：{}", stderr.trim()));
    };
    let value: serde_json::Value = serde_json::from_str(stdout[json_start..].trim())
        .map_err(|err| format!("解析 pi mcp list 输出失败：{err}"))?;

    let mut probes = HashMap::new();
    let Some(servers) = value.get("servers").and_then(serde_json::Value::as_array) else {
        return Ok(probes);
    };
    for server in servers {
        let Some(name) = server.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let state = server
            .get("state")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let enabled = server
            .get("enabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        let error = server
            .get("error")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let tools: Vec<String> = server
            .get("tools")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|tool| tool.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let ok = state == "connected";
        let message = if ok {
            format!("已连接，提供 {} 个工具。", tools.len())
        } else if state == "needs-auth" {
            format!("需要登录：pi mcp login {name}")
        } else if !enabled || state == "disabled" {
            "已禁用，不会连接。".to_string()
        } else if let Some(error) = error {
            error
        } else {
            state.clone()
        };
        probes.insert(
            name.to_string(),
            McpProbe {
                state,
                message,
                tools,
                ok,
            },
        );
    }

    Ok(probes)
}

/// 插件页的数据：盘上发现的扩展/Agent + `settings.json` 里的 npm 包。
///
/// npm 包是一等公民（像 `pi list` 那样显示为 `npm:some-pkg`），而它内部的扩展/技能
/// 收进详情的「已解析资源」，不再重复出现在左列表里。
fn build_plugin_items(cwd: &Path, re_handbook: bool) -> Vec<PluginItem> {
    let agent_dir = pi_config::resolve_agent_dir();
    let resources = pi_config::discover_extensions_and_skills_in(&agent_dir, cwd);
    let global_packages =
        pi_config::load_installed_packages_at(&pi_config::settings_file_in(&agent_dir));
    let project_packages =
        pi_config::load_installed_packages_at(&pi_config::project_settings_file(cwd));

    let package_dirs: Vec<PathBuf> = resources
        .iter()
        .filter(|res| res.kind == DiscoveredResourceKind::NpmPackage)
        .map(|res| res.path.clone())
        .collect();

    let mut items = Vec::new();
    for res in &resources {
        let scope = match res.scope {
            ResourceScope::Global => McpScope::Global,
            ResourceScope::Project => McpScope::Project,
        };
        match res.kind {
            DiscoveredResourceKind::NpmPackage => {
                let detail = pi_config::plugin_detail(res);
                let pkg_name = detail.package.clone().unwrap_or_else(|| res.name.clone());
                let spec = format!("npm:{pkg_name}");
                let listed = match scope {
                    McpScope::Global | McpScope::Bundled => &global_packages,
                    McpScope::Project => &project_packages,
                };
                // Compare the way the writer does: `pi install` stores the spec
                // verbatim (`npm:foo@1.2.3`), and an exact-string read said "not
                // listed", i.e. showed a loaded package as 已停用 and made the
                // switch unable to turn it on.
                let wanted = pi_config::spec_identity(&spec);
                let enabled = listed
                    .iter()
                    .any(|entry| pi_config::spec_identity(entry) == wanted);
                // 既不在 packages 里、又没有 pi manifest 的，是别的包的依赖（acorn / yaml …），
                // 列出来只会把列表弄脏。
                if !enabled && !detail.from_manifest {
                    continue;
                }
                items.push(PluginItem {
                    id: format!("pkg:{}", res.path.to_string_lossy()),
                    name: spec.clone(),
                    scope,
                    enabled,
                    can_toggle: true,
                    kind_label: "包",
                    description: res.description.clone().unwrap_or_default(),
                    version: detail.version.clone(),
                    package: Some(pkg_name),
                    install_path: res.path.to_string_lossy().to_string(),
                    uninstall_spec: Some(spec),
                    resolved: detail.resolved.clone(),
                });
            }
            // Skills 有自己的页
            DiscoveredResourceKind::Skill => continue,
            DiscoveredResourceKind::Extension | DiscoveredResourceKind::Agent => {
                // 属于某个 npm 包的文件不单独列（包的详情里能看到它）
                if package_dirs.iter().any(|dir| res.path.starts_with(dir)) {
                    continue;
                }
                // 客户端自己的落盘副本不属于「用户装的插件」。
                if res.path.starts_with(agent_dir.join("desktop-bundled")) {
                    continue;
                }
                let detail = pi_config::plugin_detail(res);
                let kind_label = if res.kind == DiscoveredResourceKind::Extension {
                    "扩展"
                } else {
                    "Agent"
                };
                let mut resolved = detail.resolved;
                if resolved.is_empty() {
                    // 本地扩展/Agent 自己就是那一份资源，页脚的分类计数要把它算上。
                    let file = res
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| res.name.clone());
                    resolved.push((kind_label.to_string(), file));
                }
                items.push(PluginItem {
                    id: format!("res:{}", res.path.to_string_lossy()),
                    name: res.name.clone(),
                    scope,
                    enabled: res.enabled,
                    can_toggle: false,
                    kind_label,
                    description: res.description.clone().unwrap_or_default(),
                    version: detail.version,
                    package: None,
                    install_path: res.path.to_string_lossy().to_string(),
                    uninstall_spec: None,
                    resolved,
                });
            }
        }
    }

    // The skill pack is a separate decision from the persona switch: keep it
    // listed even when off, so the row is how you turn it back on.
    if let Err(err) = crate::bundled_skills::ensure_re_handbook(&agent_dir) {
        warn!(error = %err, "failed to materialize bundled re-handbook skill");
    }
    let skill_dir = crate::bundled_skills::re_handbook_dir(&agent_dir);
    items.push(PluginItem {
        id: "bundled:re-handbook".to_string(),
        name: "re-handbook".to_string(),
        scope: McpScope::Bundled,
        enabled: re_handbook,
        can_toggle: true,
        kind_label: "技能",
        description: "随客户端内置的逆向手册（EXE / APK）：授权与试用校验、APK 改包重签、算法与协议、恶意样本。给模型一份按需读的打法索引，缺什么工具它会先告诉你要装什么。".to_string(),
        version: Some(crate::bundled_skills::RE_HANDBOOK_VERSION.to_string()),
        package: None,
        install_path: skill_dir.to_string_lossy().into_owned(),
        uninstall_spec: None,
        resolved: vec![
            ("技能".to_string(), "re-handbook/SKILL.md".to_string()),
            ("参考".to_string(), "re-handbook/ref/*.md".to_string()),
        ],
    });

    items.sort_by(|a, b| {
        a.scope
            .rank()
            .cmp(&b.scope.rank())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    items
}

/// 在后台跑一条 pi 子命令（`install` / `remove`），返回 stdout。
async fn run_pi_subcommand(cwd: &Path, args: Vec<String>) -> Result<String, String> {
    let runtime = PiRuntime::discover().map_err(|err| err.to_string())?;
    let mut cmd = runtime.command();
    cmd.args(&args);
    cmd.current_dir(cwd);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    let output = tokio::time::timeout(Duration::from_secs(600), cmd.output())
        .await
        .map_err(|_| "pi 子命令超时（600s）".to_string())?
        .map_err(|err| err.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!(
                "pi {} 失败（退出码 {:?}）",
                args.join(" "),
                output.status.code()
            )
        } else {
            stderr
        });
    }
    Ok(stdout)
}

fn load_extensions_and_mcp_items(cwd: &Path) -> Vec<ExtensionMcpItem> {
    let mut items = Vec::new();

    for mcp in pi_config::load_mcp_servers().unwrap_or_default() {
        let desc = if let Some(d) = mcp.description.filter(|s| !s.trim().is_empty()) {
            d
        } else if let Some(url) = mcp.url {
            url
        } else if let Some(cmd) = mcp.command {
            if mcp.args.is_empty() {
                cmd
            } else {
                format!("{} {}", cmd, mcp.args.join(" "))
            }
        } else {
            "MCP 服务".to_string()
        };
        items.push(ExtensionMcpItem {
            id: format!("mcp:{}", mcp.name),
            name: mcp.name,
            kind: ExtensionMcpKind::McpServer,
            scope_label: Some("mcp.json".to_string()),
            description: desc,
            enabled: mcp.enabled,
            can_toggle: true,
            can_delete: true,
        });
    }

    for res in pi_config::discover_extensions_and_skills(cwd) {
        let kind = match res.kind {
            DiscoveredResourceKind::Extension => ExtensionMcpKind::Extension,
            DiscoveredResourceKind::Skill => ExtensionMcpKind::Skill,
            DiscoveredResourceKind::Agent => ExtensionMcpKind::Agent,
            DiscoveredResourceKind::NpmPackage => ExtensionMcpKind::NpmPackage,
        };
        let scope_label = match res.scope {
            ResourceScope::Global => Some("全局".to_string()),
            ResourceScope::Project => Some("项目".to_string()),
        };
        let description = res
            .description
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| res.path.to_string_lossy().to_string());
        items.push(ExtensionMcpItem {
            id: format!("res:{}", res.path.to_string_lossy()),
            name: res.name,
            kind,
            scope_label,
            description,
            enabled: res.enabled,
            can_toggle: false,
            can_delete: false,
        });
    }

    items
}

fn project_group_key(g: &ProjectGroup) -> String {
    if !g.encoded_dir.is_empty() {
        g.encoded_dir.clone()
    } else if !g.cwd.is_empty() {
        g.cwd.clone()
    } else {
        g.project_name.clone()
    }
}

fn split_model_label(label: &str) -> (String, String) {
    if let Some((provider, model_id)) = label.split_once('/') {
        (provider.to_string(), model_id.to_string())
    } else {
        (String::new(), label.to_string())
    }
}

/// The name pi actually gave the bundled command in this tab.
///
/// Usually `rift`. It stops being that the moment anything else registers the
/// same name — pi then renames every candidate (`rift:1` / `rift:2`) and a
/// hard-coded `/rift` would land in the prompt as plain text. So every outgoing
/// command is built from this resolved name rather than a constant. `None`
/// means the tab was spawned with the bundled extension switched off.
fn rift_invocation(tab: &TabSession) -> Option<String> {
    crate::bundled_ext::rift_invocation(&tab.slash_commands, &pi_config::resolve_agent_dir())
}

/// Answer to a `/rift status` query, parsed from the machine line the
/// extension prints first:
///
/// ```text
/// rift status: state=persona source=embedded chars=524 cut=identity,docs boot=off
/// 状态: 开启（仅本会话）
/// …
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
struct RiftStatus {
    /// `persona` (a persona owns the identity slot), `bare` (no identity at
    /// all, the rest of pi's prompt intact) or `off` (prompt untouched).
    state: String,
    /// Convenience for the UI: not `off`.
    enabled: bool,
    /// `embedded` or `file`.
    source: Option<String>,
    chars: Option<usize>,
    /// Subset of `identity,docs` that the last turn actually removed.
    cut: Option<String>,
    boot: Option<bool>,
    /// Everything after the machine line, shown to the user as-is.
    human: String,
}

fn parse_rift_status(message: &str) -> Option<RiftStatus> {
    let marker = format!("{} status:", crate::bundled_ext::RIFT_COMMAND);
    let mut lines = message.lines();
    let line = lines.find(|line| line.trim_start().starts_with(&marker))?;
    let fields = line.trim_start()[marker.len()..].trim();

    let mut state = None;
    let mut status = RiftStatus {
        state: String::new(),
        enabled: false,
        source: None,
        chars: None,
        cut: None,
        boot: None,
        human: String::new(),
    };
    for token in fields.split_whitespace() {
        let Some((key, value)) = token.split_once('=') else {
            continue;
        };
        match key {
            // `enabled=on|off` is the pre-0.4 spelling; keep reading it.
            "state" => state = Some(value.to_string()),
            "enabled" => state = Some(if value == "on" { "persona" } else { "off" }.to_string()),
            "source" => status.source = Some(value.to_string()),
            "chars" => status.chars = value.parse().ok(),
            "cut" => status.cut = Some(value.to_string()),
            // The extension writes `boot=persona|host|off`, never `on`, so
            // `== "on"` was permanently false.
            "boot" => status.boot = Some(value != "off"),
            _ => {}
        }
    }
    status.state = state?;
    status.enabled = status.state != "off";
    status.human = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    if status.human.is_empty() {
        status.human = format!(
            "状态: {}",
            match status.state.as_str() {
                "persona" => "人设接管",
                "bare" => "无身份",
                _ => "关闭（pi 原样）",
            }
        );
    }
    Some(status)
}

fn next_thinking_level(level: ThinkingLevel) -> ThinkingLevel {
    match level {
        ThinkingLevel::Off => ThinkingLevel::Minimal,
        ThinkingLevel::Minimal => ThinkingLevel::Low,
        ThinkingLevel::Low => ThinkingLevel::Medium,
        ThinkingLevel::Medium => ThinkingLevel::High,
        ThinkingLevel::High => ThinkingLevel::Xhigh,
        ThinkingLevel::Xhigh => ThinkingLevel::Max,
        ThinkingLevel::Max => ThinkingLevel::Off,
    }
}

/// The assistant bubble the stream is writing into.
///
/// Found by id, not by `messages.last_mut()`: a 转向/排队 appends a user item
/// mid-turn and a model error appends a notice, so "the last item" stops being
/// the streaming bubble while the turn is still running. Every `last_mut()`
/// that assumed otherwise silently dropped its event.
/// Same lookup, but borrowing only the transcript.
///
/// Streaming handlers touch other fields of the tab (`thinking_started_at`,
/// `stream_tool_slots`) while holding the bubble, so they must not take the
/// whole `TabSession` — Rust would refuse the second borrow.
fn live_assistant_in<'a>(
    messages: &'a mut [ChatItem],
    live: Option<&str>,
) -> Option<&'a mut ChatItem> {
    let index = live
        .and_then(|live| {
            messages
                .iter()
                .position(|item| matches!(item, ChatItem::Assistant { id, .. } if id == live))
        })
        // No usable id (a reload replaced the transcript): newest bubble wins.
        .or_else(|| {
            messages
                .iter()
                .rposition(|item| matches!(item, ChatItem::Assistant { .. }))
        });
    messages.get_mut(index?)
}

/// A tool card, wherever it is.
///
/// A steered turn spans two assistant bubbles: tools started before the steer
/// live in the earlier one, so a card must be looked up by id, not by position.
fn tool_call_in<'a>(
    messages: &'a mut [ChatItem],
    tool_call_id: &str,
) -> Option<&'a mut ToolCallItem> {
    messages.iter_mut().rev().find_map(|item| match item {
        ChatItem::Assistant { steps, .. } => tool_step_mut(steps, tool_call_id),
        _ => None,
    })
}

/// A terminal event means nothing is still in flight. A card left in `Running`
/// has no event coming to close it, so it would show "运行中" for the rest of the
/// session. A steered turn spans two bubbles, so every message is swept.
fn mark_running_tools_interrupted(messages: &mut [ChatItem]) {
    for item in messages.iter_mut() {
        if let ChatItem::Assistant { steps, .. } = item {
            for step in steps.iter_mut() {
                if let TurnStep::Tool(tc) = step {
                    if tc.status == ToolStatus::Running {
                        tc.status = ToolStatus::Interrupted;
                    }
                }
            }
        }
    }
}

/// Stop the live bubble claiming to stream, and release the id.
fn close_live_assistant(tab: &mut TabSession) {
    let transcript = tab.messages.clone();
    let mut rows = transcript.borrow_mut();
    if let Some(ChatItem::Assistant { is_streaming, .. }) =
        live_assistant_in(&mut rows, tab.streaming_msg_id.as_deref())
    {
        *is_streaming = false;
    }
    tab.streaming_msg_id = None;
}

/// A turn reached a terminal event: spinner off, timers off, nothing dangling.
fn end_stream(tab: &mut TabSession) {
    mark_running_tools_interrupted(&mut tab.messages.borrow_mut());
    // Stop the run's clock before the id is released, and fold the steps away
    // when the message that closed the run carries the answer: a finished run
    // should read as one line, not as a log. A tool-only turn keeps its steps
    // open -- the run is not over, it is waiting for the next one.
    let transcript = tab.messages.clone();
    {
        let mut rows = transcript.borrow_mut();
        if let Some(ChatItem::Assistant {
            steps,
            text,
            ended_ms,
            expanded,
            ..
        }) = live_assistant_in(&mut rows, tab.streaming_msg_id.as_deref())
        {
            ended_ms.get_or_insert_with(now_ms);
            if !text.is_empty() && steps.len() > 1 {
                *expanded = false;
            }
        }
    }
    close_live_assistant(tab);
    tab.is_streaming = false;
    tab.stream_tool_slots.clear();
    tab.thinking_started_at = None;
    // An aborted reply never sends its usage line, so this clock would otherwise
    // keep running against a frozen character count and the footer would show a
    // live estimate that slowly decays after the stream is gone.
    tab.stream_chars = 0.0;
    tab.stream_first_at = None;
    tab.stream_last_at = None;
    tab.stream_marks.clear();
}

fn ensure_streaming_assistant(tab: &mut TabSession) {
    // A live bubble is still there: reuse it. Creating a second one would
    // abandon the first mid-stream, leaving a permanent spinner.
    let has_live = tab.streaming_msg_id.as_deref().is_some_and(|live| {
        tab.messages
            .borrow()
            .iter()
            .any(|item| matches!(item, ChatItem::Assistant { id, .. } if id == live))
    });
    if has_live {
        return;
    }
    open_run(tab);
}

/// Open the row a new assistant message writes into, or continue the open run.
///
/// A run with tools is one assistant message per step, and only the last one
/// carries the answer. Reusing the open row while it has no answer yet keeps
/// the run in one entry; the row it lands in was opened by an earlier step, so
/// its clock keeps running from the first step rather than from this one.
fn open_run(tab: &mut TabSession) {
    // The newest bubble may still be flagged as streaming (a steer, an error
    // notice): close it before opening the next one so the transcript stays in
    // order and no old spinner is left behind.
    close_live_assistant(tab);
    let transcript = tab.messages.clone();
    let mut rows = transcript.borrow_mut();
    // A `ChatItem::User` between two runs means a new prompt started; it is
    // never the last row inside a run, so this check cannot merge two prompts.
    let continues_run = matches!(
        rows.last(),
        Some(ChatItem::Assistant { steps, text, .. }) if text.is_empty() && !steps.is_empty()
    );
    if continues_run {
        if let Some(ChatItem::Assistant {
            id,
            is_streaming,
            ended_ms,
            ..
        }) = rows.last_mut()
        {
            *is_streaming = true;
            *ended_ms = None;
            tab.streaming_msg_id = Some(id.clone());
        }
        return;
    }
    let msg_id = Uuid::new_v4().to_string();
    tab.streaming_msg_id = Some(msg_id.clone());
    rows.push(ChatItem::Assistant {
        id: msg_id,
        steps: Vec::new(),
        text: String::new(),
        is_streaming: true,
        started_ms: now_ms(),
        ended_ms: None,
        expanded: true,
    });
}

/// The thought a delta belongs to: the run's open one, or a new step.
///
/// A tool call closes the thought before it, so the next delta starts a step of
/// its own instead of appending into text the reader has already passed.
fn open_thinking_step(steps: &mut Vec<TurnStep>) -> &mut ThinkingBlock {
    let open = matches!(steps.last(), Some(TurnStep::Thinking(tb)) if tb.is_streaming);
    if !open {
        steps.push(TurnStep::Thinking(ThinkingBlock {
            text: String::new(),
            duration_secs: None,
            is_streaming: true,
            expanded: false,
        }));
    }
    match steps.last_mut() {
        Some(TurnStep::Thinking(tb)) => tb,
        _ => unreachable!("just pushed a thinking step"),
    }
}

fn summarize_args(args: &serde_json::Value) -> String {
    match args {
        serde_json::Value::Object(map) => {
            if let Some(path) = map.get("path").and_then(|v| v.as_str()) {
                return path.to_string();
            }
            if let Some(cmd) = map.get("command").and_then(|v| v.as_str()) {
                return shell_headline(cmd);
            }
            if let Some(query) = map.get("query").and_then(|v| v.as_str()) {
                return query.to_string();
            }
            serde_json::to_string(args).unwrap_or_default()
        }
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// What a bash call is doing, in the width of one line.
///
/// The shell line is the honest summary -- the tool name says nothing -- but
/// the same scaffolding sits in front of every call in a session: `cd` into the
/// working directory, `timeout` for the cap, absolute paths into a tools
/// folder. Repeating it pushes the part that differs off the end of the row.
fn shell_headline(cmd: &str) -> String {
    let line = cmd.lines().next().unwrap_or(cmd).trim();
    let mut rest = line;
    // `cd X &&` only moves the shell; `timeout N` only guards the run.
    while let Some(after) = rest.strip_prefix("cd ") {
        match after.find("&&") {
            Some(pos) => rest = after[pos + 2..].trim_start(),
            None => break,
        }
    }
    if let Some(after) = rest.strip_prefix("timeout ") {
        if let Some(pos) = after.find(|c: char| c.is_whitespace()) {
            rest = after[pos..].trim_start();
        }
    }
    shorten_paths(rest)
}

/// Keep the tail of a long absolute path: that is the part that tells two
/// commands apart.
fn shorten_paths(cmd: &str) -> String {
    const LONG: usize = 24;
    // The other separator, built rather than written, to keep this file's
    // escaping ordinary.
    let backslash = char::from(92u8);
    cmd.split(' ')
        .map(|token| {
            let bare = token.trim_matches(|c| c == '"' || c == '\'');
            let absolute = bare.starts_with('/')
                || (bare.len() > 2
                    && bare.as_bytes()[1] == b':'
                    && bare.as_bytes()[0].is_ascii_alphabetic());
            if !absolute || bare.len() <= LONG {
                return token.to_string();
            }
            let slashed = bare.replace(backslash, "/");
            let parts: Vec<&str> = slashed.split('/').filter(|p| !p.is_empty()).collect();
            if parts.len() < 3 {
                return token.to_string();
            }
            format!("\u{2026}/{}", parts[parts.len() - 2..].join("/"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_tool_result(val: &serde_json::Value) -> String {
    if val.is_null() {
        return String::new();
    }
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    // A tool result is either `{content: [...]}` (live event) or the content
    // array itself (`get_messages`). Both mean the same thing.
    let parts = match val.as_array() {
        Some(arr) => Some(arr.as_slice()),
        None => val
            .get("content")
            .and_then(|c| c.as_array())
            .map(|a| a.as_slice()),
    };
    if let Some(arr) = parts {
        let texts: Vec<&str> = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
            .collect();
        if !texts.is_empty() {
            return texts.join("\n");
        }
        if arr.is_empty() {
            return String::new();
        }
    }
    serde_json::to_string_pretty(val).unwrap_or_default()
}

fn format_relative_ms(modified_ms: u64) -> String {
    if modified_ms == 0 {
        return "unknown".to_string();
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if now_ms <= modified_ms {
        return "just now".to_string();
    }
    let secs = (now_ms - modified_ms) / 1000;
    if secs < 60 {
        format!("{}秒前", secs)
    } else if secs < 3600 {
        format!("{}分钟前", secs / 60)
    } else if secs < 86_400 {
        format!("{}小时前", secs / 3600)
    } else {
        format!("{}天前", secs / 86_400)
    }
}

/// How many workspace paths the inspector indexes. Hitting it is reported, not
/// hidden: an `@` mention of a file outside the cap would silently not exist.
const WORKSPACE_FILE_LIMIT: usize = 300;

fn collect_workspace_files(root: &Path, limit: usize) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with('.')
                || name_str == "node_modules"
                || name_str == "target"
                || name_str == "dist"
            {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
                if out.len() >= limit {
                    out.sort();
                    return (out, true);
                }
            }
        }
    }

    out.sort();
    (out, false)
}

/// Rows for a session file, painted before `pi` has started on it.
///
/// The file is one JSON object per line, and every `type: "message"` line
/// carries its message in exactly the shape the RPC `get_messages` answer
/// uses: `role`, `content` parts, `toolCallId`, `durationMs`. Reading it with a
/// second, smaller parser is what made a resumed session disagree with its own
/// replay -- thinking parts and tool calls were dropped, so the turn showed its
/// answer alone and then grew the steps above it a few seconds later, pushing
/// the answer down. One builder for both, one set of rows.
fn load_session_preview_messages(path: &Path) -> Vec<ChatItem> {
    use std::io::{BufRead, BufReader};

    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut messages: Vec<serde_json::Value> = Vec::new();
    for line_res in BufReader::new(file).lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        if val.get("type").and_then(|v| v.as_str()) != Some("message") {
            continue;
        }
        if let Some(message) = val.get("message") {
            messages.push(message.clone());
        }
    }
    chat_items_from_rpc_messages(&messages)
}

/// How a composer submission should be delivered to `pi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptDispatch {
    Prompt,
    Steer,
    FollowUp,
}

/// The context window shared by *every* discovered model, if they agree on one.
///
/// Providers that report a per-model window rarely agree, so this only returns a
/// value when it is safe to fill the form field automatically.
fn uniform_context_window(models: &[DiscoveredModel]) -> Option<u64> {
    let mut windows = models.iter().filter_map(|model| model.context_window);
    let first = windows.next()?;
    if windows.all(|window| window == first) {
        Some(first)
    } else {
        None
    }
}

/// Copy a [`SessionStats`] payload into the tab's header labels.
fn apply_session_stats(tab: &mut TabSession, stats: &SessionStats) {
    if let Some(cu) = stats.context_usage.as_ref() {
        // `used/total` when both numbers are known: the composer derives the
        // meter's fill from this label by parsing it, and a bare percentage
        // cannot be parsed back into a ratio — which is how the meter became
        // dead code that never lit up.
        match (cu.tokens, cu.context_window) {
            (Some(tokens), window) if window > 0 => {
                tab.context_usage_label = format!("{}/{}", commafy(tokens), commafy(window));
            }
            _ => {
                if let Some(pct) = cu.percent {
                    tab.context_usage_label = format!("{:.0}% ctx", pct);
                } else if let Some(tokens) = cu.tokens {
                    tab.context_usage_label = format!("{} tokens", commafy(tokens));
                }
            }
        }
    }
    if let Some(path) = stats.session_file.as_ref() {
        if !path.is_empty() {
            tab.session_path = Some(PathBuf::from(path));
        }
    }
}

/// Characters are all we get while a reply streams: this gateway sends usage
/// with every update but leaves the counters at zero, and the real numbers only
/// arrive with the final message.
/// How far back the live speed looks. Long enough to span the gap between two
/// deltas from a provider that flushes in bursts, short enough that an answer
/// which speeds up or stalls is visible within a couple of seconds.
const LIVE_RATE_WINDOW: Duration = Duration::from_millis(1500);
/// The shortest window worth dividing by. A window this close to a single
/// delta measures the sampling rate, not the model.
const LIVE_RATE_MIN_WINDOW: f64 = 0.5;

fn note_streamed_chars(tab: &mut TabSession, delta: &str) {
    let now = Instant::now();
    tab.stream_first_at.get_or_insert(now);
    tab.stream_last_at = Some(now);
    tab.stream_chars += delta.chars().count() as f64;
    tab.stream_marks.push((now, tab.stream_chars));
    // Keep one mark *outside* the window as its left edge, so the rate is
    // measured across the whole window instead of from its oldest sample in.
    let oldest = now.checked_sub(LIVE_RATE_WINDOW).unwrap_or(now);
    while tab.stream_marks.len() > 2 && tab.stream_marks[1].0 <= oldest {
        tab.stream_marks.remove(0);
    }
}

/// Speed over the last [`LIVE_RATE_WINDOW`] of the reply rather than over all
/// of it.
///
/// Withheld for the first second: dividing a handful of characters by a few
/// hundred milliseconds produces a number that jumps by hundreds between
/// frames, which reads as noise rather than as speed. Once the reply has run
/// longer than the window the rate tracks the recent pace and keeps moving;
/// before that it has to divide the whole reply, which is all the data there is.
fn live_tokens_per_sec(tab: &TabSession) -> Option<f64> {
    let elapsed = tab.stream_first_at?.elapsed().as_secs_f64();
    if elapsed < 0.8 {
        return None;
    }
    let Some((edge_at, edge_chars)) = tab.stream_marks.first().copied() else {
        return Some(tab.stream_chars * tab.tokens_per_char / elapsed);
    };
    let window = edge_at.elapsed().as_secs_f64();
    if window < LIVE_RATE_MIN_WINDOW {
        return Some(tab.stream_chars * tab.tokens_per_char / elapsed);
    }
    let chars = (tab.stream_chars - edge_chars).max(0.0);
    Some(chars * tab.tokens_per_char / window)
}

/// Fold a finished assistant message's usage into the footer numbers.
///
/// `input` here excludes the cached tokens -- `totalTokens` is the sum of all
/// four counters -- so the prompt is `input + cacheRead + cacheWrite`, and the
/// cache share is `cacheRead` over that.
fn record_reply_usage(tab: &mut TabSession, message: &serde_json::Value) {
    // Only an assistant message ends a generation. A tool result can carry
    // usage of its own (a nested model call inside a tool), and letting that
    // through would replace the reply's numbers with a subtask's.
    if message.get("role").and_then(|role| role.as_str()) != Some("assistant") {
        return;
    }
    let Some(usage_value) = message.get("usage") else {
        return;
    };
    if usage_value.is_null() {
        return;
    }
    let Ok(usage) = serde_json::from_value::<Usage>(usage_value.clone()) else {
        return;
    };
    // Speed is measured between the first and the last streamed delta, not
    // divided out of pi's `durationMs`: that clock starts with the request, so
    // a reply that waited two seconds for its first token would read as a slow
    // model rather than as a slow start.
    let window = match (tab.stream_first_at, tab.stream_last_at) {
        (Some(first), Some(last)) => Some(last.saturating_duration_since(first).as_secs_f64()),
        _ => None,
    };
    if let Some(speed) = window.and_then(|window| speed_from_window(usage.output, window)) {
        tab.tokens_per_sec = Some(speed);
    }
    let prompt = usage.input + usage.cache_read + usage.cache_write;
    if prompt > 0 {
        tab.cache_hit_pct = Some(usage.cache_read as f64 * 100.0 / prompt as f64);
    }
    // Learn this model's tokens-per-character from the reply just watched, so
    // the next live estimate is not the default guess. Thinking tokens are a
    // subset of `output` and are usually streamed as well, so they come off
    // before dividing.
    if tab.stream_chars >= 200.0 && usage.output > 0 {
        let visible = usage.output.saturating_sub(usage.reasoning.unwrap_or(0)) as f64;
        let ratio = visible / tab.stream_chars;
        if ratio.is_finite() && ratio > 0.0 {
            tab.tokens_per_char = ratio.clamp(0.1, 2.0);
        }
    }
    tab.stream_chars = 0.0;
    tab.stream_first_at = None;
    tab.stream_last_at = None;
    tab.stream_marks.clear();
}

/// Tokens per second over a measured window, or nothing when the window is too
/// short to divide by. A three-token answer arrives inside 50ms and a number
/// computed from it is an artefact of the sampling rate, not of the model.
fn speed_from_window(output_tokens: u64, window_secs: f64) -> Option<f64> {
    (output_tokens > 0 && window_secs >= 0.5).then(|| output_tokens as f64 / window_secs)
}

/// The composer's one-line usage detail: `267.3 tok/s · 缓存 91.1%`.
fn usage_detail_text(speed: Option<(f64, bool)>, cache: Option<f64>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some((value, estimated)) = speed.filter(|(value, _)| value.is_finite() && *value > 0.0) {
        parts.push(speed_text(value, estimated));
    }
    if let Some(pct) = cache.filter(|pct| pct.is_finite()) {
        parts.push(format!("缓存 {pct:.1}%"));
    }
    parts.join(" · ")
}

/// `267 tok/s`, or `≈267 tok/s` when it was extrapolated from characters: an
/// estimate that looked as exact as the measured number would be a claim the
/// user could check against the last reply and find wrong.
fn speed_text(value: f64, estimated: bool) -> String {
    let number = if value >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    if estimated {
        format!("≈{number} tok/s")
    } else {
        format!("{number} tok/s")
    }
}

/// Thousands separators. `parse_token_count` strips commas before parsing, so
/// this stays readable without breaking the ratio the composer recomputes.
fn commafy(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Apply the persisted UI font scale to the window rem size and theme font size.
fn apply_font_scale(scale: UiFontScale, window: &mut Window, cx: &mut Context<RiftAgentApp>) {
    let rem_px = scale.rem_px();
    window.set_rem_size(px(rem_px));
    Theme::global_mut(cx).font_size = px(rem_px);
}

fn clamp_sidebar_width(width: f32) -> f32 {
    width.clamp(180.0, 440.0)
}

fn clamp_inspector_width(width: f32) -> f32 {
    width.clamp(260.0, 640.0)
}

/// Flatten an RPC `get_messages` payload into renderable chat items.
/// Project pi's `get_messages` into chat items.
///
/// Only `text` parts used to be kept, so every reload deleted the tool cards
/// and thinking blocks — and `/compact` reloads the transcript, i.e. the
/// history disappeared at the moment it is most wanted. Tool results arrive as
/// separate `toolResult` messages, so they are collected first and folded back
/// into the card of the call they answered.
/// Thumbnails for the image parts of a stored user message.
fn stored_image_thumbs(parts: &[&serde_json::Value]) -> Vec<Arc<Image>> {
    parts
        .iter()
        .filter(|part| part.get("type").and_then(|t| t.as_str()) == Some("image"))
        .filter_map(|part| {
            let data = part.get("data").and_then(|v| v.as_str())?;
            let mime = part
                .get("mimeType")
                .and_then(|v| v.as_str())
                .unwrap_or("image/png");
            let format = ImageFormat::from_mime_type(mime)?;
            let bytes = BASE64.decode(data).ok()?;
            Some(Arc::new(Image::from_bytes(format, bytes)))
        })
        .collect()
}

fn chat_items_from_rpc_messages(messages: &[serde_json::Value]) -> Vec<ChatItem> {
    let mut results: HashMap<String, (String, bool)> = HashMap::new();
    // How long each tool took, recorded on the result itself. A resumed session
    // would otherwise show every step with no time on it, because the live
    // event carried a duration and the stored message was read as if it hadn't.
    let mut durations: HashMap<String, u64> = HashMap::new();
    for msg in messages {
        if msg.get("role").and_then(|v| v.as_str()) != Some("toolResult") {
            continue;
        }
        let Some(tool_call_id) = msg.get("toolCallId").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(ms) = msg.get("durationMs").and_then(|v| v.as_u64()) {
            durations.insert(tool_call_id.to_string(), ms);
        }
        let content = msg
            .get("content")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let is_error = msg
            .get("isError")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        results.insert(
            tool_call_id.to_string(),
            (format_tool_result(&content), is_error),
        );
    }

    let mut items = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("msg-{idx}"));

        let parts: Vec<&serde_json::Value> = match msg.get("content") {
            Some(serde_json::Value::Array(parts)) => parts.iter().collect(),
            _ => Vec::new(),
        };
        let text = match msg.get("content") {
            Some(serde_json::Value::String(s)) => s.clone(),
            _ => parts
                .iter()
                .filter(|part| part.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n"),
        };

        match role {
            "user" => {
                // The image bytes are already in the transcript: dropping them
                // left an empty bubble for an image-only prompt, which reads as
                // a message that was lost.
                let images = stored_image_thumbs(&parts);
                if !text.trim().is_empty() || !images.is_empty() {
                    items.push(ChatItem::User {
                        id,
                        text,
                        images,
                        timestamp: None,
                    });
                }
            }
            "assistant" => {
                // Steps in the order the model produced them: a thought and
                // the calls that followed it are one sequence, not two columns.
                let mut steps: Vec<TurnStep> = Vec::new();
                for part in parts.iter() {
                    match part.get("type").and_then(|t| t.as_str()) {
                        Some("thinking") | Some("reasoning") => {
                            let thought = part
                                .get("thinking")
                                .or_else(|| part.get("text"))
                                .and_then(|t| t.as_str())
                                .unwrap_or_default()
                                .to_string();
                            if thought.trim().is_empty() {
                                continue;
                            }
                            steps.push(TurnStep::Thinking(ThinkingBlock {
                                text: thought,
                                duration_secs: None,
                                is_streaming: false,
                                expanded: false,
                            }));
                        }
                        Some("toolCall") => {
                            let tool_id = part
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            let args = part.get("arguments").cloned().unwrap_or_default();
                            let result = results.get(&tool_id);
                            steps.push(TurnStep::Tool(ToolCallItem {
                                id: tool_id.clone(),
                                name: part
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("tool")
                                    .to_string(),
                                args_summary: summarize_args(&args),
                                args_pretty: serde_json::to_string_pretty(&args)
                                    .unwrap_or_default(),
                                output: result.map(|(out, _)| out.clone()).unwrap_or_default(),
                                duration_ms: durations.get(&tool_id).copied(),
                                // No recorded result: the call happened, nothing
                                // came back to show. `Running` would be a lie
                                // forever.
                                status: match result.map(|(_, is_error)| *is_error) {
                                    Some(true) => ToolStatus::Error,
                                    _ => ToolStatus::Done,
                                },
                                expanded: false,
                            }));
                        }
                        _ => {}
                    }
                }

                if text.trim().is_empty() && steps.is_empty() {
                    continue;
                }
                // The stored messages carry the run's clock: a resumed session
                // would otherwise restart every header at zero.
                let started = msg
                    .get("timestamp")
                    .and_then(|v| v.as_i64())
                    .unwrap_or_else(now_ms);
                let ended =
                    started + msg.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(0) as i64;
                // A message after a tool-only step is that run's next step, or
                // the answer that closes it -- either way it belongs to the same
                // row. A run that already has text is over, so the row after it
                // starts fresh.
                let continues = match items.last_mut() {
                    Some(ChatItem::Assistant {
                        steps: open,
                        text: open_text,
                        ended_ms,
                        expanded,
                        ..
                    }) if open_text.is_empty() && !open.is_empty() => {
                        open.append(&mut steps);
                        if !text.trim().is_empty() {
                            *open_text = text.clone();
                        }
                        *ended_ms = Some(ended);
                        *expanded = open.len() <= 1;
                        true
                    }
                    _ => false,
                };
                if continues {
                    continue;
                }
                let expanded = steps.len() <= 1;
                items.push(ChatItem::Assistant {
                    id,
                    steps,
                    text,
                    is_streaming: false,
                    started_ms: started,
                    ended_ms: Some(ended),
                    expanded,
                });
            }
            _ => {}
        }
    }

    items
}

/// First line of `text`, truncated to `max_chars` characters.
fn preview_text(text: &str, max_chars: usize) -> String {
    let first_line = text
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if first_line.chars().count() <= max_chars {
        return first_line.to_string();
    }
    let mut out: String = first_line.chars().take(max_chars).collect();
    out.push('…');
    out
}

/// Flatten the `get_tree` payload into depth-ordered inspector rows.
fn flatten_session_tree(tree: &[serde_json::Value], leaf_id: Option<&str>) -> Vec<TreeRow> {
    const MAX_ROWS: usize = 400;

    fn walk(
        nodes: &[serde_json::Value],
        depth: usize,
        leaf_id: Option<&str>,
        out: &mut Vec<TreeRow>,
        hidden: &mut usize,
    ) {
        for node in nodes {
            // Keep walking past the cap so the count of what is not on screen is
            // real; a tree that just stops looks like a complete tree.
            let visible = out.len() < MAX_ROWS;
            if !visible {
                *hidden += 1;
            }
            let entry_id = node
                .get("id")
                .or_else(|| node.get("entryId"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let kind = node
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("entry")
                .to_string();
            let detail = node
                .get("message")
                .and_then(|m| m.get("content"))
                .map(|content| match content {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Array(arr) => arr
                        .iter()
                        .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join(" "),
                    _ => String::new(),
                })
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| entry_id.chars().take(8).collect());
            let children = node
                .get("children")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            let forkable = node
                .get("message")
                .and_then(|m| m.get("role"))
                .and_then(|r| r.as_str())
                == Some("user");
            if visible {
                out.push(TreeRow {
                    is_current: leaf_id == Some(entry_id.as_str()),
                    entry_id,
                    forkable,
                    depth,
                    label: kind,
                    detail: preview_text(&detail, 70),
                    is_leaf: children.is_empty(),
                });
            }

            if !children.is_empty() {
                walk(&children, depth + 1, leaf_id, out, hidden);
            }
        }
    }

    let mut out = Vec::new();
    let mut hidden = 0usize;
    walk(tree, 0, leaf_id, &mut out, &mut hidden);
    if hidden > 0 {
        out.push(TreeRow {
            entry_id: String::new(),
            forkable: false,
            depth: 0,
            label: "截断".to_string(),
            detail: format!("… 还有 {} 个条目未显示（只列出前 {MAX_ROWS} 个）", hidden),
            is_leaf: true,
            is_current: false,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        blank_draft_for, chat_items_from_rpc_messages, config_lists_model, flatten_session_tree,
        is_nothing_to_compact, is_stale_model_list, live_tokens_per_sec,
        load_session_preview_messages, mark_running_tools_interrupted, model_switch_failure,
        parse_rift_status, pi_refusal, record_reply_usage, same_folder, shell_headline,
        speed_from_window, usage_detail_text, with_open_workspaces, RiftState, TabSession,
    };
    use crate::rpc::RpcClientError;
    use crate::sessions::store::ProjectGroup;
    use crate::ui::chat_view::{ChatItem, ToolCallItem, ToolStatus, TurnStep};
    use crate::ui::settings_modal::{CustomProviderItem, ProviderProtocol};
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;
    use gpui_kit::ImageFormat;

    /// A resumed session used to paint its answer, then grow the steps above it
    /// a few seconds later: the preview had a parser of its own that kept only
    /// `text` parts. Both stages must agree on the rows they produce.
    #[test]
    fn a_refused_switch_quotes_pi_instead_of_claiming_silence() {
        let not_found = RpcClientError::CommandFailed {
            command: "set_model".to_string(),
            message: "Model not found: probeB/model-two".to_string(),
        };
        // Old text was "pi 没有回应" for every failure, which sent the user to
        // check the process while pi had answered.
        let text = model_switch_failure("probeB/model-two", &not_found, true);
        assert!(text.contains("Model not found: probeB/model-two"), "{text}");
        assert!(text.contains("重连 RPC"), "{text}");

        // Same refusal, model no longer in the file: the session's list is not
        // the problem, so there is nothing to blame it on.
        let stale = model_switch_failure("probeB/model-two", &not_found, false);
        assert!(!stale.contains("重连 RPC"), "{stale}");

        let no_key = RpcClientError::CommandFailed {
            command: "set_model".to_string(),
            message: "No API key for gemini/gpt-6.2-astra".to_string(),
        };
        let text = model_switch_failure("gemini/gpt-6.2-astra", &no_key, true);
        assert!(text.contains("No API key"), "{text}");
        assert!(!text.contains("重连 RPC"), "{text}");

        let silent = model_switch_failure(
            "a/b",
            &RpcClientError::Timeout(Duration::from_secs(30)),
            false,
        );
        assert_eq!(silent, "切换到 a/b 失败：pi 30 秒没有回应");
        let gone = model_switch_failure("a/b", &RpcClientError::Disconnected, false);
        assert_eq!(gone, "切换到 a/b 失败：pi 的连接断了");
    }

    #[test]
    fn only_a_missing_model_means_the_child_has_an_older_list() {
        let missing = RpcClientError::CommandFailed {
            command: "set_model".to_string(),
            message: "Model not found: 可达鸭/grok-4.5".to_string(),
        };
        assert!(is_stale_model_list(&missing));
        // A reply that is about something else must not send the tab into a
        // restart: replacing the child cannot add an API key.
        let no_key = RpcClientError::CommandFailed {
            command: "set_model".to_string(),
            message: "No API key for 可达鸭/grok-4.5".to_string(),
        };
        assert!(!is_stale_model_list(&no_key));
        assert!(!is_stale_model_list(&RpcClientError::Disconnected));
    }

    #[test]
    fn a_refusal_says_what_pi_said() {
        let refused = RpcClientError::CommandFailed {
            command: "set_thinking_level".to_string(),
            message: "thinking level unsupported".to_string(),
        };
        assert_eq!(
            pi_refusal("思考深度切到 high ", &refused),
            "思考深度切到 high 失败：thinking level unsupported"
        );
        assert_eq!(
            pi_refusal("切换到 a/b ", &RpcClientError::Disconnected),
            "切换到 a/b 失败：pi 的连接断了"
        );
    }

    #[test]
    fn the_config_listing_matches_on_provider_and_exact_id() {
        let providers = vec![CustomProviderItem {
            id: "probeB".to_string(),
            name: "probeB".to_string(),
            base_url: String::new(),
            has_api_key: true,
            model_ids: "model-one, model-two".to_string(),
            context_window: String::new(),
            protocol: ProviderProtocol::OpenAiCompletions,
            api_raw: None,
            reasoning: false,
        }];
        assert!(config_lists_model(&providers, "probeB", "model-two"));
        assert!(config_lists_model(&providers, "probeB", "model-one"));
        // A prefix is not the model: "model" used to be a substring of both.
        assert!(!config_lists_model(&providers, "probeB", "model"));
        assert!(!config_lists_model(&providers, "probeA", "model-one"));
    }

    #[test]
    fn the_preview_paints_the_same_rows_as_the_replay() {
        let dir = std::env::temp_dir().join("rift-preview-rows");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("session.jsonl");
        let lines = [
            r#"{"type":"message","id":"m1","message":{"role":"assistant","content":[{"type":"thinking","thinking":"plan it"},{"type":"toolCall","id":"t1","name":"bash","arguments":{"command":"ls"}}]}}"#,
            r#"{"type":"message","id":"m2","message":{"role":"toolResult","toolCallId":"t1","toolName":"bash","content":[{"type":"text","text":"a.txt"}],"durationMs":1200}}"#,
            r#"{"type":"message","id":"m3","message":{"role":"assistant","content":[{"type":"text","text":"done"}],"durationMs":900}}"#,
        ];
        std::fs::write(&path, lines.join("\n") + "\n").expect("write fixture");

        let rows = load_session_preview_messages(&path);
        let _ = std::fs::remove_file(&path);

        assert_eq!(rows.len(), 1, "one row for the whole turn");
        let ChatItem::Assistant { steps, text, .. } = &rows[0] else {
            panic!("the row should be the assistant turn");
        };
        assert_eq!(text, "done");
        assert_eq!(steps.len(), 2, "the thought and the call are one sequence");
        assert!(matches!(steps[0], TurnStep::Thinking(_)));
        match &steps[1] {
            TurnStep::Tool(tc) => {
                assert_eq!(tc.output, "a.txt");
                assert_eq!(tc.duration_ms, Some(1200));
            }
            other => panic!("expected the tool call, got {other:?}"),
        }
    }
    use std::time::{Duration, Instant};

    #[test]
    fn a_requested_persona_is_not_the_applied_one_until_the_child_confirms() {
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        tab.rift_state = RiftState::Persona;
        tab.rift_persona = Some("embedded".into());

        // Asked for `n1`, nothing confirmed yet: the child still runs `embedded`.
        tab.rift_pending_spec = Some("builtin:n1".into());
        assert_eq!(tab.rift_persona.as_deref(), Some("embedded"));

        // A refusal drops the request and leaves the applied state alone — the
        // child rolled back and keeps rewriting prompts with `embedded`.
        tab.rift_pending_spec = None;
        assert_eq!(tab.rift_persona.as_deref(), Some("embedded"));
        assert_eq!(tab.rift_state, RiftState::Persona);

        // A report is what promotes it.
        tab.rift_pending_spec = Some("builtin:n1".into());
        tab.apply_rift_state(RiftState::Persona);
        assert_eq!(tab.rift_persona.as_deref(), Some("builtin:n1"));

        // Off clears both, so the next sync does not think a persona is loaded.
        tab.apply_rift_state(RiftState::Off);
        assert_eq!(tab.rift_persona, None);
        assert!(tab.rift_pending_spec.is_none());
    }

    #[test]
    fn a_tree_longer_than_the_cap_says_how_much_is_missing() {
        let nodes: Vec<serde_json::Value> = (0..412)
            .map(|i| {
                serde_json::json!({
                    "id": format!("entry-{i}"),
                    "type": "message",
                    "message": { "role": "assistant", "content": "x" },
                })
            })
            .collect();
        let rows = flatten_session_tree(&nodes, None);
        // 400 real rows plus the note about the rest.
        assert_eq!(rows.len(), 401);
        let last = rows.last().unwrap();
        assert!(last.entry_id.is_empty(), "the note is not a forkable entry");
        assert!(!last.forkable);
        assert!(last.detail.contains("12"), "{}", last.detail);
    }

    #[test]
    fn reloading_the_transcript_keeps_tool_cards_and_thinking() {
        // The shape pi's `get_messages` returns: content parts for the call, a
        // separate toolResult message for the answer.
        let raw = serde_json::json!([
            { "role": "user", "content": [{ "type": "text", "text": "看看这个文件" }] },
            {
                "role": "assistant",
                "content": [
                    { "type": "thinking", "thinking": "先读文件" },
                    { "type": "text", "text": "我读一下。" },
                    { "type": "toolCall", "id": "call-1", "name": "read", "arguments": { "path": "a.txt" } }
                ]
            },
            {
                "role": "toolResult",
                "toolCallId": "call-1",
                "isError": false,
                "content": [{ "type": "text", "text": "文件内容" }]
            }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().expect("array of messages"));

        // One user item and one assistant item — the toolResult is folded into
        // the card, not rendered as a message of its own.
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], ChatItem::User { text, .. } if text == "看看这个文件"));

        let ChatItem::Assistant {
            steps,
            text,
            is_streaming,
            ..
        } = &items[1]
        else {
            panic!("second item must be the assistant turn");
        };
        assert_eq!(text, "我读一下。");
        assert!(!is_streaming);
        let thoughts: Vec<&str> = steps
            .iter()
            .filter_map(|step| match step {
                TurnStep::Thinking(tb) => Some(tb.text.as_str()),
                TurnStep::Tool(_) => None,
            })
            .collect();
        assert_eq!(thoughts, vec!["先读文件"], "思考块在重载后必须还在");
        let calls: Vec<&ToolCallItem> = steps.iter().filter_map(|s| s.as_tool()).collect();
        assert_eq!(calls.len(), 1, "工具调用在重载后必须还在");
        assert!(
            matches!(steps[0], TurnStep::Thinking(_)),
            "步骤要按模型产生的顺序排，思考在调用之前"
        );
        let card = calls[0];
        assert_eq!(card.id, "call-1");
        assert_eq!(card.name, "read");
        assert_eq!(card.args_summary, "a.txt");
        assert_eq!(card.output, "文件内容");
        assert_eq!(card.status, ToolStatus::Done);
    }

    #[test]
    fn a_tool_call_without_a_recorded_result_is_not_left_running() {
        // Truncated history: the call is there, its result was dropped.
        let raw = serde_json::json!([
            {
                "role": "assistant",
                "content": [
                    { "type": "toolCall", "id": "call-9", "name": "bash", "arguments": { "command": "make" } }
                ]
            }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().unwrap());
        let ChatItem::Assistant { steps, .. } = &items[0] else {
            panic!("tool-only assistant turns must survive the projection");
        };
        let card = steps[0].as_tool().expect("one call");
        assert_eq!(card.status, ToolStatus::Done);
        assert_eq!(card.args_summary, "make");
        assert!(card.output.is_empty());
    }

    #[test]
    fn a_reloaded_tool_call_keeps_the_time_its_result_recorded() {
        // The live event carries `duration_ms`; the stored result carries the
        // same number under `durationMs`. Reading only the first is why every
        // step of a resumed session showed no time at all.
        let raw = serde_json::json!([
            {
                "role": "assistant",
                "content": [
                    { "type": "toolCall", "id": "call-1", "name": "bash", "arguments": { "command": "make" } },
                    { "type": "toolCall", "id": "call-2", "name": "bash", "arguments": { "command": "make test" } }
                ]
            },
            {
                "role": "toolResult",
                "toolCallId": "call-1",
                "toolName": "bash",
                "content": [{ "type": "text", "text": "ok" }],
                "isError": false,
                "timestamp": 1796939282972u64,
                "durationMs": 143u64
            }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().unwrap());
        let ChatItem::Assistant { steps, .. } = &items[0] else {
            panic!("tool-only assistant turns must survive the projection");
        };
        let calls: Vec<&ToolCallItem> = steps.iter().filter_map(|s| s.as_tool()).collect();
        assert_eq!(calls[0].duration_ms, Some(143));
        // No result, no recorded time: unknown, not zero.
        assert_eq!(calls[1].duration_ms, None);
    }

    #[test]
    fn an_image_only_prompt_survives_a_reload() {
        // pi stores the image as a part and the text as an empty part. Skipping
        // a message whose text is empty erased the prompt and left a turn that
        // started with no visible request.
        let data = BASE64.encode(b"not-really-a-png");
        let raw = serde_json::json!([
            {
                "role": "user",
                "content": [
                    { "type": "text", "text": "" },
                    { "type": "image", "data": data, "mimeType": "image/png" }
                ]
            }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().expect("array of messages"));
        let ChatItem::User { text, images, .. } = &items[0] else {
            panic!("the user prompt must still be there");
        };
        assert_eq!(text, "");
        assert_eq!(images.len(), 1, "重载后图片必须还在");
        assert_eq!(images[0].format, ImageFormat::Png);
    }

    #[test]
    fn a_run_of_tool_turns_reloads_as_one_row() {
        // pi stores one assistant message per step. Reading each of them as its
        // own row is what made a reloaded seven-step turn look like a log.
        let raw = serde_json::json!([
            {
                "role": "assistant",
                "timestamp": 1_000i64,
                "durationMs": 2_000i64,
                "content": [
                    { "type": "thinking", "thinking": "先看看目录" },
                    { "type": "toolCall", "id": "c1", "name": "bash", "arguments": { "command": "ls" } }
                ]
            },
            {
                "role": "toolResult",
                "toolCallId": "c1",
                "isError": false,
                "durationMs": 30i64,
                "content": [{ "type": "text", "text": "src" }]
            },
            {
                "role": "assistant",
                "timestamp": 4_000i64,
                "durationMs": 1_000i64,
                "content": [
                    { "type": "toolCall", "id": "c2", "name": "bash", "arguments": { "command": "git status" } }
                ]
            },
            {
                "role": "toolResult",
                "toolCallId": "c2",
                "isError": false,
                "durationMs": 20i64,
                "content": [{ "type": "text", "text": "clean" }]
            },
            {
                "role": "assistant",
                "timestamp": 6_000i64,
                "durationMs": 500i64,
                "content": [{ "type": "text", "text": "工作区是干净的。" }]
            }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().unwrap());
        assert_eq!(items.len(), 1, "一整轮应当只有一行");
        let ChatItem::Assistant {
            steps,
            text,
            started_ms,
            ended_ms,
            expanded,
            ..
        } = &items[0]
        else {
            panic!("the run is one assistant row");
        };
        assert_eq!(text, "工作区是干净的。");
        let calls: Vec<&ToolCallItem> = steps.iter().filter_map(|s| s.as_tool()).collect();
        assert_eq!(calls.len(), 2, "两个命令都留着");
        assert_eq!(calls[0].output, "src");
        assert_eq!(calls[1].output, "clean");
        // The run's clock spans the steps, not the last message alone.
        assert_eq!(*started_ms, 1_000);
        assert_eq!(*ended_ms, Some(6_500));
        // A finished run of several steps folds to its header line.
        assert!(!*expanded);
    }

    #[test]
    fn a_bash_headline_drops_the_scaffolding_every_call_repeats() {
        // The shape the app was showing: seven rows starting the same way.
        assert_eq!(
            shell_headline("cd /c/Users/blank/re/work && timeout 900 java -jar /c/Users/blank/re/tools/apktool.jar d -o app-mod-unsigned app.apk"),
            "java -jar \u{2026}/tools/apktool.jar d -o app-mod-unsigned app.apk"
        );
        // Nothing to strip: the line is already the headline.
        assert_eq!(shell_headline("make test"), "make test");
        // `cd` without `&&` is the whole command, not scaffolding.
        assert_eq!(shell_headline("cd /tmp"), "cd /tmp");
        // A short absolute path still says more than its tail would.
        assert_eq!(shell_headline("ls /c/work"), "ls /c/work");
    }

    #[test]
    fn rift_status_parses_the_machine_line_and_keeps_human_lines() {
        let report = "rift status: state=persona source=file chars=812 cut=identity,docs boot=off
状态: 人设接管（…）（仅本会话）
人设: C:/prompts/me.md  812 字符";
        let status = parse_rift_status(report).expect("machine line");
        assert_eq!(status.state, "persona");
        assert!(status.enabled);
        assert_eq!(status.source.as_deref(), Some("file"));
        assert_eq!(status.chars, Some(812));
        assert_eq!(status.cut.as_deref(), Some("identity,docs"));
        assert_eq!(status.boot, Some(false));
        assert!(status.human.starts_with("状态: 人设接管"));
        assert!(!status.human.contains("rift status"));
    }

    #[test]
    fn a_finished_turn_leaves_no_card_claiming_to_run() {
        let tool = |id: &str, status: ToolStatus| ToolCallItem {
            id: id.to_string(),
            name: "bash".to_string(),
            args_summary: String::new(),
            args_pretty: String::new(),
            output: String::new(),
            duration_ms: None,
            status,
            expanded: false,
        };
        // A steered turn: the first bubble's tool is still running when the
        // second bubble's tool finishes, and only the turn end closes it.
        let mut messages = vec![
            ChatItem::Assistant {
                id: "a1".to_string(),
                steps: vec![TurnStep::Tool(tool("t1", ToolStatus::Running))],
                text: String::new(),
                is_streaming: false,
                started_ms: 0,
                ended_ms: None,
                expanded: true,
            },
            ChatItem::Assistant {
                id: "a2".to_string(),
                steps: vec![
                    TurnStep::Tool(tool("t2", ToolStatus::Done)),
                    TurnStep::Tool(tool("t3", ToolStatus::Error)),
                ],
                text: String::new(),
                is_streaming: true,
                started_ms: 0,
                ended_ms: None,
                expanded: true,
            },
        ];
        mark_running_tools_interrupted(&mut messages);
        let statuses: Vec<ToolStatus> = messages
            .iter()
            .flat_map(|item| match item {
                ChatItem::Assistant { steps, .. } => steps
                    .iter()
                    .filter_map(|step| step.as_tool())
                    .map(|tc| tc.status.clone())
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(
            statuses,
            vec![ToolStatus::Interrupted, ToolStatus::Done, ToolStatus::Error],
            "the stale card is closed, the finished ones keep their verdict"
        );
    }

    #[test]
    fn bare_is_active_but_not_a_persona() {
        let bare = parse_rift_status("rift status: state=bare source=embedded chars=0")
            .expect("bare report");
        assert_eq!(bare.state, "bare");
        // The extension is working (pi's identity is gone), so the switch is on.
        assert!(bare.enabled);
        assert!(bare.human.contains("无身份"));

        let off = parse_rift_status("rift status: state=off").expect("off report");
        assert!(!off.enabled);
        assert!(off.human.contains("关闭"));
    }

    #[test]
    fn non_rift_messages_are_not_status_reports() {
        // Error notices (bad persona path, empty file) must reach a toast.
        assert!(parse_rift_status("切换失败：文件不存在: C:/nope.md").is_none());
        assert!(parse_rift_status("pi-purge status: state=persona").is_none());
        // The upstream's own report is not ours.
        assert!(parse_rift_status("purge status: state=persona").is_none());
        // A machine line without a state is not an answer.
        assert!(parse_rift_status("rift status: mode=strict").is_none());
        // Fields may arrive in any order and unknown keys are ignored.
        let status = parse_rift_status("rift status: source=file state=persona who=knows")
            .expect("reordered report");
        assert_eq!(status.state, "persona");
        // The pre-0.4 spelling still parses.
        let legacy =
            parse_rift_status("rift status: enabled=on mode=strict").expect("legacy report");
        assert!(legacy.enabled);
    }
    fn draft_tab(cwd: &str) -> TabSession {
        TabSession::new_draft(
            std::path::PathBuf::from(cwd),
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        )
    }

    #[test]
    fn a_second_new_session_click_lands_in_the_draft_already_on_screen() {
        let tabs = vec![draft_tab("C:/w")];
        assert_eq!(
            blank_draft_for(&tabs, std::path::Path::new("C:/w")),
            Some(tabs[0].id.clone())
        );
    }

    #[test]
    fn a_draft_in_another_folder_is_not_the_one_being_asked_for() {
        let tabs = vec![draft_tab("C:/w")];
        assert_eq!(
            blank_draft_for(&tabs, std::path::Path::new("C:/other")),
            None
        );
    }

    #[test]
    fn a_draft_stops_being_a_draft_once_somebody_talks_in_it() {
        let tab = draft_tab("C:/w");

        let raw = serde_json::json!([
            { "role": "user", "content": [{ "type": "text", "text": "hi" }] }
        ]);
        let items = chat_items_from_rpc_messages(raw.as_array().expect("array of messages"));
        assert!(!items.is_empty(), "the transcript really has content");
        tab.messages.replace(items);
        assert_eq!(
            blank_draft_for(std::slice::from_ref(&tab), std::path::Path::new("C:/w")),
            None
        );

        // A turn in flight is not a draft either: the session file exists even
        // if the first token has not been drawn yet.
        let mut opening = draft_tab("C:/w");
        opening.is_streaming = true;
        assert!(!opening.is_blank_draft());

        // pi reports a session file a second after the child starts, before a
        // word is typed. That must not end the draft -- that was the bug that
        // made this fix miss: the first version keyed off `session_path`.
        let mut handshaken = draft_tab("C:/w");
        handshaken.session_path = Some(std::path::PathBuf::from("C:/w/.pi/sessions/a.jsonl"));
        assert!(handshaken.is_blank_draft());
        assert_eq!(
            blank_draft_for(
                std::slice::from_ref(&handshaken),
                std::path::Path::new("C:/w")
            ),
            Some(handshaken.id.clone())
        );

        // A history session nobody ever wrote in is not a draft: clicking
        // 新建会话 there has to open a new one, not adopt the old file.
        let opened = TabSession::new(
            std::path::PathBuf::from("C:/w"),
            "历史会话",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        assert!(!opened.is_blank_draft());
    }

    #[test]
    fn a_blank_draft_is_reused_when_the_same_folder_is_spelled_differently() {
        let dir = std::env::temp_dir();
        let spelled = format!("{}/.", dir.to_string_lossy().replace('\\', "/"));
        let tab = draft_tab(&dir.to_string_lossy());
        assert_eq!(
            blank_draft_for(std::slice::from_ref(&tab), std::path::Path::new(&spelled)),
            Some(tab.id.clone())
        );
        assert_eq!(
            blank_draft_for(std::slice::from_ref(&tab), dir.as_path()),
            Some(tab.id.clone())
        );
    }

    #[test]
    fn a_session_too_short_to_compact_is_not_a_failure() {
        let too_small = RpcClientError::CommandFailed {
            command: "compact".to_string(),
            message: "Nothing to compact (session too small)".to_string(),
        };
        assert!(is_nothing_to_compact(&too_small));
        // Not the same thing as a compaction that really did fail.
        let failed = RpcClientError::CommandFailed {
            command: "compact".to_string(),
            message: "summarisation provider rejected the request".to_string(),
        };
        assert!(!is_nothing_to_compact(&failed));
        assert!(!is_nothing_to_compact(&RpcClientError::Disconnected));
    }

    #[test]
    fn a_workspace_with_no_sessions_still_gets_a_group() {
        let open = vec![
            ("C:/work/alpha".to_string(), "alpha".to_string()),
            ("C:/work/beta".to_string(), "beta".to_string()),
        ];
        let groups = with_open_workspaces(Vec::new(), &open);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].project_name, "alpha");
        assert!(groups[0].sessions.is_empty());
        assert!(!groups[0].encoded_dir.is_empty());

        // Already on disk, in another spelling: one group, not two.
        let on_disk = vec![ProjectGroup {
            cwd: r"C:\work\alpha".to_string(),
            project_name: "alpha".to_string(),
            encoded_dir: "--C--work-alpha--".to_string(),
            sessions: Vec::new(),
            last_modified_ms: 7,
        }];
        let groups = with_open_workspaces(on_disk, &open);
        assert_eq!(groups.len(), 2, "alpha must not be listed twice");
        assert_eq!(
            groups.iter().filter(|g| g.project_name == "alpha").count(),
            1
        );
        assert_eq!(groups[1].project_name, "alpha");
    }

    #[test]
    fn a_folder_the_shell_spells_differently_is_the_same_project() {
        // The picker hands back the path the shell resolved, which is not
        // necessarily the one a launch argument carried: forward slashes, a
        // trailing separator and a `..` are all spellings of the same folder.
        let dir = std::env::temp_dir();
        let spelled = format!("{}/.", dir.to_string_lossy().replace('\\', "/"));
        assert!(same_folder(&dir, std::path::Path::new(&spelled)));

        // And a folder that is not there is not silently "the same".
        assert!(!same_folder(
            &dir,
            std::path::Path::new("C:/definitely-not-this-folder")
        ));
    }
    #[test]
    fn the_footer_reports_speed_and_cache_side_by_side() {
        // Both numbers are always read together: the speed says how the model
        // performed, the cache share says whether the prompt was resent.
        assert_eq!(
            usage_detail_text(Some((267.34, false)), Some(91.06)),
            "267 tok/s · 缓存 91.1%"
        );
        // Below a hundred a whole number would round away most of the
        // difference between one reply and the next.
        assert_eq!(usage_detail_text(Some((41.26, false)), None), "41.3 tok/s");
        assert_eq!(usage_detail_text(None, Some(8.4)), "缓存 8.4%");
    }

    #[test]
    fn an_extrapolated_speed_is_marked_as_such() {
        // A measured number and a guess must not look identical, or the user
        // compares it against the reply that just ended and finds it wrong.
        assert_eq!(usage_detail_text(Some((73.2, true)), None), "≈73.2 tok/s");
    }

    #[test]
    fn nothing_known_leaves_the_footer_empty() {
        // No reply yet, or a provider that reports no usage: an empty string
        // makes the composer drop the whole cluster instead of showing "0/s".
        assert_eq!(usage_detail_text(None, None), "");
        // A provider that reports zeros must not be drawn as a 0 tok/s claim.
        assert_eq!(usage_detail_text(Some((0.0, false)), None), "");
        assert_eq!(usage_detail_text(Some((f64::NAN, false)), None), "");
    }
    #[test]
    fn only_a_long_enough_stream_yields_a_speed() {
        // Real numbers from a probe run: 459 output tokens over the 3.2s the
        // deltas took to arrive.
        assert_eq!(speed_from_window(459, 3.2).map(|v| v.round()), Some(143.0));
        // A short answer arrives in one or two deltas; dividing by 40ms turns
        // the sampling rate into the headline number.
        assert_eq!(speed_from_window(3, 0.04), None);
        assert_eq!(speed_from_window(0, 5.0), None);
    }

    #[test]
    fn a_finished_reply_records_its_speed_cache_and_tokenizer() {
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        // The window the app measured, and the characters it counted: 400
        // characters seen over one second.
        let now = Instant::now();
        tab.stream_first_at = Some(now - Duration::from_secs(1));
        tab.stream_last_at = Some(now);
        tab.stream_chars = 400.0;

        let message: serde_json::Value = serde_json::from_str(
            r#"{"role":"assistant","durationMs":5599,
                "usage":{"input":1733,"output":459,"cacheRead":768,"cacheWrite":0,
                "reasoning":391,"totalTokens":2960}}"#,
        )
        .expect("message parses");
        record_reply_usage(&mut tab, &message);

        // 459 tokens over the 1s the app watched, not over pi's 5.6s -- the
        // model did not generate while it was waiting for its first token.
        let speed = tab.tokens_per_sec.expect("speed recorded");
        assert!((speed - 459.0).abs() < 1.0, "unexpected speed {speed}");
        // `input` already excludes the cached tokens; the prompt was 2501.
        let cache = tab.cache_hit_pct.expect("cache share recorded");
        assert!(
            (cache - 30.7).abs() < 0.05,
            "unexpected cache share {cache}"
        );
        // 459 output minus 391 thinking = 68 visible tokens for 400 characters.
        let per_char = tab.tokens_per_char;
        assert!(
            (per_char - 0.17).abs() < 0.01,
            "unexpected ratio {per_char}"
        );
        // The next reply starts from zero, or its estimate inherits this one.
        assert_eq!(tab.stream_chars, 0.0);
        assert_eq!(tab.stream_first_at, None);
        assert_eq!(tab.stream_last_at, None);
    }

    #[test]
    fn a_message_without_usage_changes_nothing() {
        // Every user and tool-result message arrives this way.
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        tab.stream_chars = 120.0;
        let message: serde_json::Value =
            serde_json::from_str(r#"{"role":"user","content":"hi"}"#).expect("message parses");
        record_reply_usage(&mut tab, &message);
        assert_eq!(tab.tokens_per_sec, None);
        assert_eq!(tab.cache_hit_pct, None);
        // No usage, no reason to believe this message ended a generation: the
        // characters of a reply that is still streaming must survive.
        assert_eq!(tab.stream_chars, 120.0);
    }

    #[test]
    fn a_tool_result_never_replaces_the_reply_numbers() {
        // A tool can run a model of its own and report that call's usage. The
        // footer describes the reply the user is reading, not a subtask.
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        tab.tokens_per_sec = Some(120.0);
        tab.cache_hit_pct = Some(80.0);
        let message: serde_json::Value = serde_json::from_str(
            r#"{"role":"toolResult","toolCallId":"c1",
                "usage":{"input":10,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":15}}"#,
        )
        .expect("message parses");
        record_reply_usage(&mut tab, &message);
        assert_eq!(tab.tokens_per_sec, Some(120.0));
        assert_eq!(tab.cache_hit_pct, Some(80.0));
    }

    #[test]
    fn the_live_estimate_withholds_a_number_until_it_means_something() {
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        // Nothing streamed yet: no estimate, not "0 tok/s".
        assert_eq!(live_tokens_per_sec(&tab), None);
        // 400 characters in, 0.2s in: too early to divide.
        tab.stream_first_at = Some(Instant::now() - Duration::from_millis(200));
        tab.stream_chars = 400.0;
        assert_eq!(live_tokens_per_sec(&tab), None);
        // Two seconds in it is worth showing, and it uses the learned ratio:
        // 400 chars * 0.5 tokens/char / 2s.
        tab.stream_first_at = Some(Instant::now() - Duration::from_secs(2));
        let estimate = live_tokens_per_sec(&tab).expect("estimate");
        assert!(
            (estimate - 100.0).abs() < 1.0,
            "unexpected estimate {estimate}"
        );
    }

    #[test]
    fn a_reply_in_flight_keeps_its_tab() {
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        // Idle: browsing the sidebar takes this tab over, which is the whole
        // point of the single-tab behaviour.
        assert!(!tab.carries_unsaved_work());
        // A reply that is still arriving must not be replaced: the child
        // process *is* the answer.
        tab.is_streaming = true;
        assert!(tab.carries_unsaved_work());
    }

    #[test]
    fn the_live_estimate_follows_the_recent_pace_not_the_average() {
        let mut tab = TabSession::new(
            std::path::PathBuf::from("."),
            "t",
            None,
            "p/m",
            crate::rpc::ThinkingLevel::Medium,
        );
        // Six seconds of slow streaming, then a sprint: 600 characters inside
        // the last 0.6s. Divided over the whole reply that is 50 tok/s and it
        // would read as a number that has stopped moving; over the window it is
        // 300 tokens / 0.6s.
        let now = Instant::now();
        tab.stream_first_at = Some(now - Duration::from_secs(6));
        tab.stream_marks = vec![
            (now - Duration::from_millis(600), 0.0),
            (now - Duration::from_millis(300), 300.0),
            (now, 600.0),
        ];
        tab.stream_chars = 600.0;
        let fast = live_tokens_per_sec(&tab).expect("estimate");
        assert!(
            (fast - 500.0).abs() < 20.0,
            "window did not track the sprint: {fast}"
        );

        // Same reply, now stalled: twenty more seconds of the stream clock with
        // a single character in the window. The number has to fall with it.
        tab.stream_marks = vec![
            (now - Duration::from_secs(2), 600.0),
            (now - Duration::from_secs(1), 601.0),
            (now, 601.0),
        ];
        tab.stream_chars = 601.0;
        tab.stream_first_at = Some(now - Duration::from_secs(8));
        let slow = live_tokens_per_sec(&tab).expect("estimate");
        assert!(slow < 1.0, "a stalled reply still reads fast: {slow}");
    }
}
