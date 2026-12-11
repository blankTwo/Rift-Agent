use gpui_kit::component::{
    input::{Input, InputState},
    scroll::ScrollableElement,
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{
    glass_button, glass_emphasis, glass_segmented, glass_switch, GlassSegment, GLASS_GAP,
};
use super::theme::{radius_lg, radius_md, radius_sm, radius_xl, PiPalette};
use crate::config::model_discovery::DiscoveredModel;
use crate::config::pi_config::CloseAction;

// ============================================================================
// Public Types & Props
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    ModelsProviders,
    /// rift（破甲）：随客户端内置的「人设」，按模型族各一行。
    Rift,
    /// Extensions / Agents / NPM 包：改变 pi 自身行为的插件。
    Plugins,
    /// Skills：按需加载的领域能力包。
    Skills,
    /// MCP 工具服务：给模型接上外部工具的服务端。
    Mcp,
    RuntimeProxy,
}

impl SettingsTab {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::ModelsProviders => "模型",
            Self::Rift => "人设",
            Self::Plugins => "插件",
            Self::Skills => "技能",
            Self::Mcp => "MCP",
            Self::RuntimeProxy => "代理",
        }
    }

    /// Stable index for element ids. GPUI stores scroll offsets per element id,
    /// so a page that shares an id inherits the previous page's scroll position.
    fn index(&self) -> usize {
        match self {
            Self::Appearance => 0,
            Self::ModelsProviders => 1,
            Self::Rift => 2,
            Self::Plugins => 3,
            Self::Skills => 4,
            Self::Mcp => 5,
            Self::RuntimeProxy => 6,
        }
    }

    pub fn subtitle(&self) -> &'static str {
        match self {
            Self::Appearance => "主题配色与界面字号密度",
            Self::ModelsProviders => "新会话的默认模型，以及自定义服务商",
            Self::Rift => "总开关 → 用哪份人设 → 哪些模型用",
            Self::Plugins => "已安装的 Extensions、Agents 与 NPM 包",
            Self::Skills => "已安装的 Skills：按需加载的领域能力包",
            Self::Mcp => "MCP 服务（mcp.json）：给模型接上外部工具",
            Self::RuntimeProxy => "运行时与代理：HTTP 代理与 Pi CLI 运行时配置",
        }
    }

    /// 导航栏图标，用默认图标集里已打包的那几个。
    pub fn icon(&self) -> IconName {
        match self {
            Self::Appearance => IconName::Palette,
            Self::ModelsProviders => IconName::Cpu,
            Self::Rift => IconName::Bot,
            Self::Plugins => IconName::SquareTerminal,
            Self::Skills => IconName::BookOpen,
            Self::Mcp => IconName::Network,
            Self::RuntimeProxy => IconName::Globe,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiFontScale {
    Compact,
    Default,
    Comfortable,
}

impl UiFontScale {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Compact => "紧凑",
            Self::Default => "默认",
            Self::Comfortable => "宽松",
        }
    }

    /// Root font size in px used for both the window rem size and theme font size.
    pub fn rem_px(self) -> f32 {
        match self {
            Self::Compact => 14.0,
            Self::Default => 16.0,
            Self::Comfortable => 18.0,
        }
    }

    /// Stable lowercase key used by the persisted desktop UI preferences.
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Default => "default",
            Self::Comfortable => "comfortable",
        }
    }

    /// Parse a persisted key, falling back to [`UiFontScale::Default`].
    pub fn from_key(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "compact" => Self::Compact,
            "comfortable" | "large" => Self::Comfortable,
            _ => Self::Default,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderProtocol {
    OpenAiCompletions,
    AnthropicMessages,
    OpenAiResponses,
    /// pi accepts this one too; leaving it out of the picker meant a
    /// `google-generative-ai` provider displayed as "OpenAI Completions".
    GoogleGenerativeAi,
}

impl ProviderProtocol {
    pub fn label(&self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "OpenAI Completions",
            Self::AnthropicMessages => "Anthropic Messages",
            Self::OpenAiResponses => "OpenAI Responses",
            Self::GoogleGenerativeAi => "Google Generative AI",
        }
    }

    pub fn api_str(&self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "openai-completions",
            Self::AnthropicMessages => "anthropic-messages",
            Self::OpenAiResponses => "openai-responses",
            Self::GoogleGenerativeAi => "google-generative-ai",
        }
    }

    pub fn from_api_str(api: Option<&str>) -> Self {
        match api.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("anthropic-messages") | Some("anthropic") => Self::AnthropicMessages,
            Some("openai-responses") => Self::OpenAiResponses,
            Some("google-generative-ai") => Self::GoogleGenerativeAi,
            _ => Self::OpenAiCompletions,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CustomProviderItem {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub has_api_key: bool,
    pub model_ids: String,
    pub context_window: String,
    pub protocol: ProviderProtocol,
    /// The `api` string exactly as `models.json` holds it. The picker offers
    /// three of the four values pi accepts, and its fallback for anything else is
    /// `openai-completions`; keeping the raw value is what stops a form opened on
    /// a `google-generative-ai` provider from rewriting it on save.
    pub api_raw: Option<String>,
    pub reasoning: bool,
}

pub struct CustomProviderFormProps<'a> {
    pub editing_id: Option<&'a str>,
    pub name_input: &'a Entity<InputState>,
    pub base_url_input: &'a Entity<InputState>,
    pub api_key_input: &'a Entity<InputState>,
    pub model_ids_input: &'a Entity<InputState>,
    pub context_window_input: &'a Entity<InputState>,
    pub protocol: ProviderProtocol,
    pub reasoning: bool,
    pub test_status: Option<(&'a str, bool)>,
    /// `true` while a `/models` request is in flight.
    pub models_fetching: bool,
    /// Models returned by the last successful fetch.
    pub discovered_models: &'a [DiscoveredModel],
    /// Human readable failure of the last fetch, if any.
    pub models_error: Option<&'a str>,
    /// Model ids currently typed into the field, used to mark active chips.
    pub selected_model_ids: &'a [String],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionMcpKind {
    Extension,
    Skill,
    Agent,
    NpmPackage,
    McpServer,
}

impl ExtensionMcpKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Extension => "Extension",
            Self::Skill => "Skill",
            Self::Agent => "Agent",
            Self::NpmPackage => "NPM",
            Self::McpServer => "MCP",
        }
    }

    pub fn is_skill(self) -> bool {
        matches!(self, Self::Skill)
    }
}

#[derive(Clone, Debug)]
pub struct ExtensionMcpItem {
    pub id: String,
    pub name: String,
    pub kind: ExtensionMcpKind,
    pub scope_label: Option<String>,
    pub description: String,
    pub enabled: bool,
    pub can_toggle: bool,
    pub can_delete: bool,
}

/// 插件页主从布局里的一项：一个 npm 包（含它解析出的扩展/技能）或一个独立文件。
#[derive(Clone, Debug)]
pub struct PluginItem {
    /// 选择用的稳定 id（`pkg:<dir>` / `res:<file>`）。
    pub id: String,
    /// `npm:pi-subagents` 或本地文件名。
    pub name: String,
    pub scope: McpScope,
    pub enabled: bool,
    /// 只有 npm 包能开关（= 在 `settings.json` 的 `packages` 里增删）。
    pub can_toggle: bool,
    /// 左列表里显示的副标题：包 / 扩展 / Agent。
    pub kind_label: &'static str,
    pub description: String,
    pub version: Option<String>,
    pub package: Option<String>,
    pub install_path: String,
    /// `npm remove` 用的 spec（`npm:<pkg>`）；不能移除时为 `None`。
    pub uninstall_spec: Option<String>,
    /// `(kind, path)`：`pi` manifest 里解析出的资源。
    pub resolved: Vec<(String, String)>,
}

impl PluginItem {
    pub fn state_label(&self) -> &'static str {
        if self.scope == McpScope::Bundled {
            "内置"
        } else if !self.enabled {
            "已停用"
        } else if self.can_toggle {
            "已启用"
        } else {
            "已发现"
        }
    }
}

/// MCP 左侧列表的作用域分组（与 pi 一致：全局 `mcp.json` + 项目 `.pi/mcp.json`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpScope {
    Project,
    Global,
    /// Shipped with the desktop client. Not a file the user installed.
    Bundled,
}

impl McpScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Project => "项目",
            Self::Global => "全局",
            Self::Bundled => "内置",
        }
    }

    pub fn rank(self) -> usize {
        match self {
            Self::Bundled => 0,
            Self::Project => 1,
            Self::Global => 2,
        }
    }
}

/// `pi mcp list --json` 探测后的一个服务状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpProbe {
    pub state: String,
    pub message: String,
    pub tools: Vec<String>,
    pub ok: bool,
}

/// MCP 页主从布局里的一项：左侧列表显示，右侧详情展示。
#[derive(Clone, Debug)]
pub struct McpServerItem {
    pub name: String,
    pub scope: McpScope,
    pub enabled: bool,
    pub transport: String,
    pub command_line: Option<String>,
    pub url: Option<String>,
    pub env_keys: Vec<String>,
    pub description: Option<String>,
    pub exposure: String,
    pub file_path: String,
    pub overridden: bool,
    pub probe: Option<McpProbe>,
}

impl McpServerItem {
    /// Identity for selection. A name alone is not unique: the project file can
    /// override a global server of the same name, and then two rows share it.
    pub fn selection_key(file_path: &str, name: &str) -> String {
        format!("{file_path}::{name}")
    }

    pub fn key(&self) -> String {
        Self::selection_key(&self.file_path, &self.name)
    }

    /// 列表里那一行用的状态词。
    pub fn state_label(&self) -> &str {
        match &self.probe {
            Some(probe) if probe.ok => "已连接",
            Some(_) => "连接失败",
            None if self.enabled => "未检测",
            None => "已禁用",
        }
    }
}

pub struct McpServerFormProps<'a> {
    pub name_input: &'a Entity<InputState>,
    pub endpoint_input: &'a Entity<InputState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiftSessionCommand {
    On,
    /// Active, but with no identity at all: no persona, no pi identity sentence.
    Bare,
    Off,
    Status,
    Reload,
}

impl RiftSessionCommand {
    /// Sub-command word the extension parses.
    pub fn arg(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Bare => "bare",
            Self::Off => "off",
            Self::Status => "status",
            Self::Reload => "reload",
        }
    }

    /// 发给 pi 的扩展命令。扩展命令在 `session.prompt()` 里执行，不产生模型轮次。
    ///
    /// `invocation` 必须是 `get_commands` 报回来的名字（见
    /// [`crate::bundled_ext::rift_invocation`]）：我们的命令叫 `rift`，不和
    /// 上游 `pi-purge` 的 `purge` 抢名字；但真有人也注册 `rift` 时 pi 会把两边
    /// 改成 `rift:1` / `rift:2`，写死 `/rift` 只会变成一条普通用户消息。
    pub fn command(self, invocation: &str) -> String {
        format!("/{invocation} {}", self.arg())
    }
}

#[derive(Clone, Debug)]
pub enum SettingsModalAction {
    Close,
    SelectTab(SettingsTab),
    // Tab 1: Appearance
    SetDarkMode(bool),
    SetFontScale(UiFontScale),
    SetCloseAction(CloseAction),
    // Tab 2: Models & Providers
    CycleDefaultModel,
    CycleDefaultThinking,
    EditCustomProvider(String),
    DeleteCustomProvider(String),
    SetCustomProtocol(ProviderProtocol),
    ToggleCustomReasoning,
    /// Ask the provider's `/models` endpoint what it serves.
    FetchCustomProviderModels,
    /// Add or remove a discovered model id from the comma separated field.
    ToggleCustomModelId(String),
    /// Put every discovered model id into the field at once.
    FillAllCustomModelIds,
    TestCustomProvider,
    SaveCustomProvider,
    ResetCustomProviderForm,
    // Tab 3: Extensions & MCP
    ToggleExtensionMcp(String),
    AddMcpServer,
    DeleteMcpServer(String),
    // Tab 3/5: 项目信任
    /// pi 只在项目受信任时加载 `<cwd>/.pi`。这里把决定写进 `<agentDir>/trust.json`。
    TrustProject,
    // Tab 3: Plugins (master-detail)
    SelectPlugin(String),
    /// 只有 npm 包能开关：在 `settings.json` 的 `packages` 里增删。
    SetPluginEnabled {
        id: String,
        enabled: bool,
    },
    /// 整组开关（只作用于 npm 包：增删 `packages` 里的 spec）。
    SetPluginScopeEnabled {
        scope: McpScope,
        enabled: bool,
    },
    /// 跑 `pi remove <spec>`（删文件 + 清 packages）。
    RemovePlugin(String),
    /// 重扫盘 + settings.json。
    RescanPlugins,
    /// 重连 RPC，让新装的扩展真正加载。
    ReloadPluginSession,
    /// 跑 `pi install <spec>`。
    InstallPlugin,
    TogglePluginAddForm,
    // Tab: rift（身份）
    /// 关掉后客户端不再加载内置扩展，`/rift` 随之消失（新会话生效）。
    SetRiftEnabled(bool),
    /// Switch one model-family row on or off.
    SetRiftFamilyEnabled(crate::bundled_ext::ModelFamily, bool),
    /// Re-point one row at a persona spec (`builtin:<id>` / `custom` / `embedded`).
    /// One identity for every family row — the only picker on the page.
    SetRiftPersona(String),
    /// `true` = every model, `false` = only the switched-on family rows.
    SetRiftScope(bool),
    SetRiftNormalize(bool),
    SetRiftAnchor(bool),
    /// 把输入框里的路径存进 `desktop-ui.json`；空串表示回到内嵌示例。
    SaveRiftCustomSource,
    /// 向当前会话发一条 `/rift …`。
    RunRift(RiftSessionCommand),
    // Tab 5: MCP (master-detail)
    SelectMcpServer(String),
    /// Scope is part of the identity: the same name can exist both in the
    /// project file and in the global one, and only one of them should change.
    SetMcpEnabled {
        name: String,
        scope: McpScope,
        enabled: bool,
    },
    SetMcpScopeEnabled {
        scope: McpScope,
        enabled: bool,
    },
    RemoveMcpServer {
        name: String,
        scope: McpScope,
    },
    /// 重新扫一遍 PATH，刷新插件页那张「本机工具」卡。
    ReprobeTools,
    /// 把一条安装命令放进剪贴板。
    CopyToolInstall(&'static str),
    /// 跑一次 `pi mcp list --json` 看看哪些服务真的连得上。
    ProbeMcpServers,
    ToggleMcpAddForm,
    // Tab 4: Runtime & Proxy
    ToggleProxyEnabled,
    SaveProxySettings,
    ReloadConfig,
}

pub struct SettingsModalProps<'a> {
    pub active_tab: SettingsTab,
    // Tab 1: Appearance
    pub is_dark: bool,
    pub font_scale: UiFontScale,
    pub close_action: CloseAction,
    // Tab 2: Models & Providers
    pub default_model: &'a str,
    pub default_thinking: &'a str,
    pub custom_providers: &'a [CustomProviderItem],
    pub custom_form: CustomProviderFormProps<'a>,
    // Tab 3: Extensions & MCP
    pub extensions_mcp: &'a [ExtensionMcpItem],
    pub mcp_form: McpServerFormProps<'a>,
    // Tab 3: Plugins (master-detail)
    pub plugin_items: &'a [PluginItem],
    pub plugin_selected: Option<&'a str>,
    pub plugin_busy: bool,
    pub plugin_add_open: bool,
    pub plugin_install_input: &'a Entity<InputState>,
    /// Last `/rift status` report, shown on the 人设 page.
    pub rift_status: Option<&'a str>,
    /// 人设那一页的 `/rift status` 查询是否在跑（状态按钮的“查询中…”）。
    pub rift_status_busy: bool,
    /// 内置逆向手册开没开（开关在插件页，技能页只读地列出来）。
    pub re_handbook: bool,
    pub workspace_label: &'a str,
    /// pi 的项目授权结论（`<agentDir>/trust.json`）；只有 `true` 时 `<cwd>/.pi`
    /// 里的扩展、技能、MCP 设置才会被加载。
    pub project_trusted: bool,
    /// `<cwd>/.pi` 里有没有需要授权才生效的东西（没有就没什么可提的）。
    pub project_local_resources: bool,
    pub project_cwd: &'a str,
    // Tab: 人设（rift）
    pub rift_enabled: bool,
    /// `true` = the persona applies to every model, `false` = only switched-on rows.
    pub rift_scope_all: bool,
    /// Active session's `provider/model` label, so the page can mark which row
    /// the current model actually maps to.
    pub rift_active_model: &'a str,
    pub rift_bindings: &'a [crate::bundled_ext::PersonaBinding],
    pub rift_custom_source: &'a str,
    /// Engine switches (normalize / re-anchor), persisted next to the rows.
    pub rift_normalize: bool,
    pub rift_anchor: bool,
    pub rift_source_input: &'a Entity<InputState>,
    /// 当前会话里扩展汇报的开关状态（`setStatus("rift")`）。
    pub rift_session_on: bool,
    // Tab 5: MCP (master-detail)
    pub mcp_servers: &'a [McpServerItem],
    pub mcp_selected: Option<&'a str>,
    pub mcp_probing: bool,
    pub mcp_add_open: bool,
    // Tab 4: Runtime & Proxy
    pub proxy_enabled: bool,
    pub proxy_url_input: &'a Entity<InputState>,
    pub agent_dir: &'a str,
    pub runtime_status: &'a str,
    pub runtime_ok: bool,
}

// ============================================================================
// Main Render Entry
// ============================================================================

pub fn render_settings_modal<V: 'static>(
    props: SettingsModalProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let on_close_backdrop = on_action.clone();
    let on_close_x = on_action.clone();
    let on_close_done = on_action.clone();

    let tabs = [
        SettingsTab::Appearance,
        SettingsTab::ModelsProviders,
        SettingsTab::Rift,
        SettingsTab::Plugins,
        SettingsTab::Skills,
        SettingsTab::Mcp,
        SettingsTab::RuntimeProxy,
    ];

    div()
        .id("settings-modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(palette.scrim_bg)
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            on_close_backdrop(this, SettingsModalAction::Close, window, cx);
        }))
        .child(
            div()
                .id("settings-modal-card")
                .occlude()
                .w(relative(0.9))
                .min_w(px(760.0))
                .max_w(px(1180.0))
                .h(relative(0.88))
                .min_h(px(560.0))
                .max_h(px(880.0))
                .rounded(radius_xl())
                .bg(palette.app_bg)
                .border_1()
                .border_color(palette.border)
                .shadow_xl()
                .overflow_hidden()
                .flex()
                .flex_row()
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                })
                // Left Navigation Rail
                .child(
                    div()
                        .w(px(212.0))
                        .h_full()
                        .flex_shrink_0()
                        .bg(palette.sidebar_bg)
                        .border_r_1()
                        .border_color(palette.border)
                        .flex()
                        .flex_col()
                        .justify_between()
                        .p_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .px_2p5()
                                        .pt_1p5()
                                        .pb_3()
                                        .border_b_1()
                                        .border_color(palette.border_subtle)
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child("设置"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child("Pi 客户端偏好设置"),
                                        ),
                                )
                                .child(div().flex().flex_col().gap_0p5().children(
                                    tabs.into_iter().enumerate().map(|(idx, tab)| {
                                        let is_active = tab == props.active_tab;
                                        let on_tab = on_action.clone();
                                        div()
                                            .id(("settings-nav-tab", idx))
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .px_2p5()
                                            .py_2()
                                            .rounded(radius_md())
                                            .cursor_pointer()
                                            .when(is_active, |s| s.bg(palette.selected_bg))
                                            .when(!is_active, |s| {
                                                s.hover(|h| h.bg(palette.hover_bg))
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_tab(
                                                    this,
                                                    SettingsModalAction::SelectTab(tab),
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(Icon::new(tab.icon()).xsmall().text_color(
                                                if is_active {
                                                    palette.accent
                                                } else {
                                                    palette.text_muted
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(if is_active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .text_color(if is_active {
                                                        palette.text_primary
                                                    } else {
                                                        palette.text_secondary
                                                    })
                                                    .child(tab.label().to_string()),
                                            )
                                    }),
                                )),
                        ),
                )
                // Right Content Column
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .bg(palette.app_bg)
                        .flex()
                        .flex_col()
                        // Header
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_6()
                                .py_4()
                                .border_b_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(props.active_tab.label().to_string()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child(props.active_tab.subtitle().to_string()),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("settings-close-x")
                                        .p_1p5()
                                        .rounded(radius_sm())
                                        .text_color(palette.text_muted)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(palette.hover_bg).text_color(palette.text_primary)
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_close_x(
                                                this,
                                                SettingsModalAction::Close,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(Icon::new(IconName::Close).xsmall()),
                                ),
                        )
                        // Tab Body: MCP / Plugins / Models 页自己管滚动（主从两栏），其余页面统一 padding + 滚动
                        .child(render_tab_body(&props, &palette, cx, on_action.clone()))
                        // Footer
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_6()
                                .py_3()
                                .bg(palette.sidebar_bg)
                                .border_t_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child("改动立即保存 · 人设与工具清单从新会话起生效"),
                                )
                                .child(
                                    glass_emphasis("settings-done-btn", &palette, cx)
                                        .small()
                                        .label("完成")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_close_done(
                                                this,
                                                SettingsModalAction::Close,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        )
}

// ============================================================================
// Tab body wrapper
// ============================================================================

/// 普通页统一 `p_5` + 纵向滚动；MCP 页是主从两栏，自己管滚动。
fn render_tab_body<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    let content: AnyElement = match props.active_tab {
        SettingsTab::Appearance => {
            render_appearance_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
        SettingsTab::ModelsProviders => {
            render_models_providers_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
        SettingsTab::Rift => {
            render_rift_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
        SettingsTab::Plugins => {
            render_plugins_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
        SettingsTab::Skills => {
            render_skills_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
        SettingsTab::Mcp => {
            render_mcp_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
        SettingsTab::RuntimeProxy => {
            render_runtime_proxy_tab(props, palette, cx, on_action.clone()).into_any_element()
        }
    };

    if matches!(
        props.active_tab,
        SettingsTab::Mcp | SettingsTab::Plugins | SettingsTab::ModelsProviders
    ) {
        div()
            .id("settings-body-mcp")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(content)
            .into_any_element()
    } else {
        div()
            .id(("settings-body", props.active_tab.index()))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .p_6()
            .child(content)
            .into_any_element()
    }
}

// ============================================================================
// Tab 1: Appearance
// ============================================================================

fn render_appearance_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_dark = on_action.clone();
    let on_light = on_action.clone();

    let scales = [
        UiFontScale::Compact,
        UiFontScale::Default,
        UiFontScale::Comfortable,
    ];

    div()
        .flex()
        .flex_col()
        .gap_4()
        // Theme mode card
        .child(setting_row_card(
            "颜色主题",
            "在深色与浅色界面配色之间切换",
            palette,
            glass_segmented(
                "settings-theme-mode",
                if props.is_dark { 0 } else { 1 },
                palette,
                vec![
                    GlassSegment::new(
                        "settings-theme-dark",
                        "深色",
                        cx.listener(move |this, _, window, cx| {
                            on_dark(this, SettingsModalAction::SetDarkMode(true), window, cx);
                        }),
                    ),
                    GlassSegment::new(
                        "settings-theme-light",
                        "浅色",
                        cx.listener(move |this, _, window, cx| {
                            on_light(this, SettingsModalAction::SetDarkMode(false), window, cx);
                        }),
                    ),
                ],
            ),
        ))
        // Font scale card
        .child(setting_row_card(
            "界面字号密度",
            "调整对话区、侧边栏与检查器的文字密度",
            palette,
            glass_segmented(
                "settings-font-scale",
                scales
                    .iter()
                    .position(|scale| *scale == props.font_scale)
                    .unwrap_or(1),
                palette,
                scales
                    .into_iter()
                    .enumerate()
                    .map(|(idx, scale)| {
                        let on_scale = on_action.clone();
                        GlassSegment::new(
                            ("settings-font-scale", idx),
                            scale.label(),
                            cx.listener(move |this, _, window, cx| {
                                on_scale(
                                    this,
                                    SettingsModalAction::SetFontScale(scale),
                                    window,
                                    cx,
                                );
                            }),
                        )
                    })
                    .collect(),
            ),
        ))
        .child(setting_row_card(
            "关闭窗口时",
            "第一次关闭会询问；之后按这里保存的选择执行",
            palette,
            glass_segmented(
                "settings-close-action",
                props.close_action.segment_index(),
                palette,
                [
                    (CloseAction::Ask, "每次询问"),
                    (CloseAction::Quit, "退出程序"),
                    (CloseAction::Tray, "最小化到托盘"),
                ]
                .into_iter()
                .enumerate()
                .map(|(idx, (action, label))| {
                    let on_close = on_action.clone();
                    GlassSegment::new(
                        ("settings-close-action", idx),
                        label,
                        cx.listener(move |this, _, window, cx| {
                            on_close(
                                this,
                                SettingsModalAction::SetCloseAction(action),
                                window,
                                cx,
                            );
                        }),
                    )
                })
                .collect(),
            ),
        ))
}

// ============================================================================
// Tab 2: Models & Providers
// ============================================================================

fn render_models_providers_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_model = on_action.clone();
    let on_thinking = on_action.clone();

    div()
        .flex()
        .flex_col()
        .h_full()
        .min_h_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_5()
                .py_3p5()
                .bg(palette.sidebar_bg)
                .border_b_1()
                .border_color(palette.border_subtle)
                .child(default_setting_chip(
                    "settings-default-model-btn",
                    "默认模型",
                    props.default_model,
                    palette,
                    cx,
                    move |this, window, cx| {
                        on_model(this, SettingsModalAction::CycleDefaultModel, window, cx);
                    },
                ))
                .child(default_setting_chip(
                    "settings-default-thinking-btn",
                    "思考深度",
                    props.default_thinking,
                    palette,
                    cx,
                    move |this, window, cx| {
                        on_thinking(this, SettingsModalAction::CycleDefaultThinking, window, cx);
                    },
                )),
        )
        .child(render_custom_providers_section(
            props, palette, cx, on_action,
        ))
}

fn default_setting_chip<V: 'static>(
    id: &'static str,
    label: &'static str,
    value: &str,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_cycle: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3p5()
        .py_2p5()
        .rounded(radius_md())
        .bg(palette.card_bg)
        .border_1()
        .border_color(palette.border)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w_0()
                .child(div().text_xs().text_color(palette.text_muted).child(label))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .truncate()
                        .child(value.to_string()),
                ),
        )
        .child(
            glass_button(id, palette, cx)
                .small()
                .label("切换")
                .on_click(cx.listener(move |this, _, window, cx| on_cycle(this, window, cx))),
        )
}

fn render_custom_providers_section<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let form = &props.custom_form;
    let is_editing = form.editing_id.is_some();
    let protocols = [
        ProviderProtocol::OpenAiCompletions,
        ProviderProtocol::AnthropicMessages,
        ProviderProtocol::OpenAiResponses,
        ProviderProtocol::GoogleGenerativeAi,
    ];

    let on_toggle_reasoning = on_action.clone();
    let on_test = on_action.clone();
    let on_save = on_action.clone();
    let on_reset = on_action.clone();

    let on_new = on_action.clone();
    let selected_id = form.editing_id;

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_row()
        .child(
            div()
                .w(px(248.0))
                .h_full()
                .flex_shrink_0()
                .bg(palette.sidebar_bg)
                .flex()
                .flex_col()
                .border_r_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2p5()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.text_secondary)
                                .child(format!("服务商 {}", props.custom_providers.len())),
                        )
                        .child(
                            glass_button("custom-prov-new-btn", palette, cx)
                                .xsmall()
                                .label("新建")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_new(
                                        this,
                                        SettingsModalAction::ResetCustomProviderForm,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .p_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(props.custom_providers.is_empty(), |col| {
                            col.child(
                                div()
                                    .px_2()
                                    .py_3()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child("还没有服务商。在右侧填写后保存。"),
                            )
                        })
                        .children(props.custom_providers.iter().enumerate().map(|(idx, cp)| {
                            let edit_id = cp.id.clone();
                            let on_edit = on_action.clone();
                            let selected = selected_id == Some(cp.id.as_str());
                            div()
                                .id(("custom-provider-item", idx))
                                .px_2p5()
                                .py_2()
                                .rounded(radius_md())
                                .cursor_pointer()
                                .when(selected, |s| {
                                    s.bg(palette.selected_bg)
                                        .border_1()
                                        .border_color(palette.focus_border)
                                })
                                .when(!selected, |s| {
                                    s.border_1()
                                        .border_color(gpui_kit::transparent_black())
                                        .hover(|h| h.bg(palette.hover_bg))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_edit(
                                        this,
                                        SettingsModalAction::EditCustomProvider(edit_id.clone()),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(if cp.has_api_key {
                                                    palette.streaming_green
                                                } else {
                                                    palette.border
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(cp.name.clone()),
                                        )
                                        .when(cp.reasoning, |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.accent)
                                                    .child("推理"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .mt_1()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .truncate()
                                        .child(format!(
                                            "{} · {}",
                                            provider_model_summary(&cp.model_ids),
                                            provider_context_label(&cp.context_window),
                                        )),
                                )
                        })),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scrollbar()
                .p_5()
                .flex()
                .flex_col()
                .gap_3p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(if is_editing {
                                            "编辑服务商"
                                        } else {
                                            "添加服务商"
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child(if is_editing {
                                            "空白的 Key 会保留原来的密钥"
                                        } else {
                                            "保存后写入 models.json"
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .when_some(form.test_status, |row, (msg, ok)| {
                                    row.child(status_pill(msg, ok, palette))
                                })
                                .when(is_editing, |row| {
                                    let delete_id = form.editing_id.unwrap_or("").to_string();
                                    let on_delete = on_action.clone();
                                    row.child(
                                        glass_button("custom-prov-delete-current", palette, cx)
                                            .small()
                                            .label("删除")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_delete(
                                                    this,
                                                    SettingsModalAction::DeleteCustomProvider(
                                                        delete_id.clone(),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                }),
                        ),
                )
                // Row 1: Name + Context Window
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(field_label("服务商名称", palette))
                                .child(Input::new(form.name_input).small()),
                        )
                        .child(
                            div()
                                .w(px(150.0))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(field_label("上下文窗口", palette))
                                .child(Input::new(form.context_window_input).small()),
                        ),
                )
                // Row 2: Base URL + API Key
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(field_label("Base URL", palette))
                                .child(Input::new(form.base_url_input).small()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(field_label("API Key", palette))
                                .child(Input::new(form.api_key_input).small().mask_toggle()),
                        ),
                )
                // Row 3: Model IDs (manual entry + fetch from the provider)
                .child({
                    let on_fetch = on_action.clone();
                    let fetching = form.models_fetching;
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(field_label("模型 ID（逗号分隔）", palette))
                                .child(
                                    glass_button("custom-prov-fetch-models-btn", palette, cx)
                                        .xsmall()
                                        .label(if fetching {
                                            "获取中…"
                                        } else if form.discovered_models.is_empty() {
                                            "获取模型"
                                        } else {
                                            "重新获取"
                                        })
                                        .when(!fetching, |btn| {
                                            btn.on_click(cx.listener({
                                                let on_fetch = on_fetch.clone();
                                                move |this, _, window, cx| {
                                                    on_fetch(
                                                        this,
                                                        SettingsModalAction::FetchCustomProviderModels,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }))
                                        }),
                                ),
                        )
                        .child(Input::new(form.model_ids_input).small())
                        .when_some(form.models_error, |this, err| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.danger)
                                    .child(err.to_string()),
                            )
                        })
                        .when(!form.discovered_models.is_empty(), |this| {
                            this.child(render_discovered_models(
                                form.discovered_models,
                                form.selected_model_ids,
                                fetching,
                                palette,
                                cx,
                                on_action.clone(),
                            ))
                        })
                })
                // Row 4: Protocol selector + Reasoning toggle
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(GLASS_GAP))
                        .child({
                            let active = protocols
                                .iter()
                                .position(|proto| *proto == form.protocol)
                                .unwrap_or(0);
                            glass_segmented(
                                "custom-protocol",
                                active,
                                palette,
                                protocols
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, proto)| {
                                        let on_proto = on_action.clone();
                                        GlassSegment::new(
                                            ("custom-proto", idx),
                                            proto.label(),
                                            cx.listener(move |this, _, window, cx| {
                                                on_proto(
                                                    this,
                                                    SettingsModalAction::SetCustomProtocol(proto),
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        )
                                    })
                                    .collect(),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child("支持推理"),
                                )
                                .child(toggle_switch(
                                    "custom-reasoning-toggle",
                                    form.reasoning,
                                    palette,
                                    cx.listener(move |this, _, window, cx| {
                                        on_toggle_reasoning(
                                            this,
                                            SettingsModalAction::ToggleCustomReasoning,
                                            window,
                                            cx,
                                        );
                                    }),
                                )),
                        ),
                )
                // Row 5: Actions
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt_1()
                        .child(
                            glass_button("custom-prov-test-btn", palette, cx)
                                .small()
                                .label("测试连接")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_test(
                                        this,
                                        SettingsModalAction::TestCustomProvider,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(GLASS_GAP))
                                .when(is_editing, |row| {
                                    let on_cancel = on_reset.clone();
                                    row.child(
                                        glass_button("custom-prov-cancel-btn", palette, cx)
                                            .small()
                                            .label("取消")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_cancel(
                                                    this,
                                                    SettingsModalAction::ResetCustomProviderForm,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .child(
                                    glass_emphasis("custom-prov-save-btn", palette, cx)
                                        .small()
                                        .label(if is_editing {
                                            "更新服务商"
                                        } else {
                                            "保存服务商"
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_save(
                                                this,
                                                SettingsModalAction::SaveCustomProvider,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        )
}

/// Render the model chips returned by the provider's `/models` endpoint.
///
/// Clicking a chip toggles that id in the model id field, so the common case
/// ("add these three models") needs no typing at all.
fn render_discovered_models<V: 'static>(
    models: &[DiscoveredModel],
    selected: &[String],
    busy: bool,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_fill_all = on_action.clone();

    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .pt_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_xs().text_color(palette.text_muted).child({
                    let vision = models.iter().filter(|model| model.supports_vision).count();
                    if vision > 0 {
                        format!(
                            "发现 {} 个模型 · {} 个支持识图 · 点击加入或移除（已选 {}）",
                            models.len(),
                            vision,
                            selected.len()
                        )
                    } else {
                        format!(
                            "发现 {} 个模型 · 列表未标明识图 · 点击加入或移除（已选 {}）",
                            models.len(),
                            selected.len()
                        )
                    }
                }))
                .child(
                    glass_button("custom-prov-fill-all-btn", palette, cx)
                        .small()
                        .label("全部加入")
                        .when(!busy, |btn| {
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                on_fill_all(
                                    this,
                                    SettingsModalAction::FillAllCustomModelIds,
                                    window,
                                    cx,
                                );
                            }))
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1p5()
                .children(models.iter().enumerate().map(|(idx, model)| {
                    let active = selected.iter().any(|existing| existing == &model.id);
                    let on_toggle = on_action.clone();
                    let model_id = model.id.clone();
                    let mut label = String::new();
                    if active {
                        label.push_str("✓ ");
                    }
                    label.push_str(&truncate_chars(model.chip_label(), 28));
                    if let Some(window) = model.context_window {
                        label.push_str(" · ");
                        label.push_str(&format_context_window(window));
                    }
                    if model.supports_vision {
                        label.push_str(" · 识图");
                    }
                    div()
                        .id(("discovered-model", idx))
                        .px_2p5()
                        .py_1()
                        .rounded(radius_sm())
                        .bg(if active {
                            palette.selected_bg
                        } else {
                            palette.pill_bg
                        })
                        .border_1()
                        .border_color(if active {
                            palette.focus_border
                        } else {
                            palette.border_subtle
                        })
                        .text_xs()
                        .text_color(if active {
                            palette.accent
                        } else {
                            palette.text_secondary
                        })
                        .cursor_pointer()
                        .hover(|hover| hover.border_color(palette.focus_border))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_toggle(
                                this,
                                SettingsModalAction::ToggleCustomModelId(model_id.clone()),
                                window,
                                cx,
                            );
                        }))
                        .child(label)
                })),
        )
}

/// Shorten a label to `max` characters, appending an ellipsis when truncated.
fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

/// Format a context window as `128k` / `1M` for chip badges.
fn provider_model_summary(ids: &str) -> String {
    let names: Vec<&str> = ids
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    match names.len() {
        0 => "未填模型".to_string(),
        1 => names[0].to_string(),
        n => format!("{n} 个模型"),
    }
}

fn provider_context_label(raw: &str) -> String {
    match raw.trim().parse::<u64>() {
        Ok(window) => format_context_window(window),
        Err(_) if raw.trim().is_empty() => "—".to_string(),
        Err(_) => raw.trim().to_string(),
    }
}

fn format_context_window(window: u64) -> String {
    if window >= 1_000_000 {
        let millions = window as f64 / 1_000_000.0;
        if (millions - millions.round()).abs() < 0.05 {
            format!("{}M", millions.round() as u64)
        } else {
            format!("{millions:.1}M")
        }
    } else if window >= 1000 {
        format!("{}k", window / 1000)
    } else {
        window.to_string()
    }
}

// ============================================================================
// Tab 3: Plugins  /  Tab 4: Skills  /  Tab 5: MCP
// ============================================================================

/// 插件页：Extensions / Agents / NPM 包 —— 改的是 pi 自身行为。
/// 插件页：左侧按作用域分组的包/扩展列表，右侧选中项的详情。
/// 项目没被信任时，插件页和 MCP 页上这些「已启用」的行其实对 pi 无效。
/// 说清楚，并给一个真的能改的按钮：pi 自己也是把结论写进 `trust.json`。
fn project_trust_banner<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Option<AnyElement> {
    if props.project_trusted || !props.project_local_resources {
        return None;
    }
    let cwd = if props.project_cwd.trim().is_empty() {
        "当前项目".to_string()
    } else {
        props.project_cwd.to_string()
    };
    Some(
        div()
            .id("project-trust-banner")
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .mb_1()
            .rounded(radius_md())
            .bg(palette.card_bg)
            .border_1()
            .border_color(palette.warning)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.warning)
                    .child("项目未受信任"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_secondary)
                    .child(format!(
                        "pi 不会加载 {cwd}/.pi 里的扩展、技能和 MCP 设置，下面标着「项目」的行现在都不生效。"
                    )),
            )
            .child(
                glass_button("project-trust-apply", palette, cx)
                    .small()
                    .label("信任此项目")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_action(this, SettingsModalAction::TrustProject, window, cx);
                    })),
            )
            .into_any_element(),
    )
}

fn render_plugins_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let items = props.plugin_items;
    let selected = props
        .plugin_selected
        .and_then(|id| items.iter().find(|item| item.id == id))
        .or_else(|| items.first());

    // ---- 左侧：作用域分组 + 插件行 ----
    let mut rows: Vec<AnyElement> = Vec::new();
    if let Some(banner) = project_trust_banner(props, palette, cx, on_action.clone()) {
        rows.push(banner);
    }
    for scope in [McpScope::Bundled, McpScope::Project, McpScope::Global] {
        let mut scoped: Vec<&PluginItem> =
            items.iter().filter(|item| item.scope == scope).collect();
        scoped.sort_by_key(|item| item.name.to_lowercase());
        // 没有内置项时不占一组「没有插件」。
        if scope == McpScope::Bundled && scoped.is_empty() {
            continue;
        }
        let toggleable: Vec<&PluginItem> =
            scoped.iter().copied().filter(|i| i.can_toggle).collect();
        // Count only what has a switch: a permanently loaded built-in would
        // otherwise read as "1/2" and look like something is off.
        let on_count = toggleable.iter().filter(|item| item.enabled).count();
        let all_on = !toggleable.is_empty() && toggleable.iter().all(|item| item.enabled);

        rows.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .pt_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_secondary)
                        .child(scope.label().to_string()),
                )
                .when(!scoped.is_empty(), |row| {
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(format!(
                                        "{on_count}/{}",
                                        if toggleable.is_empty() {
                                            scoped.len()
                                        } else {
                                            toggleable.len()
                                        }
                                    )),
                            )
                            // 本地扩展/Agent 没有开关概念，只有 npm 包可以
                            .when(!toggleable.is_empty(), |cell| {
                                let on_action = on_action.clone();
                                cell.child(toggle_switch(
                                    ("plugin-scope", scope.rank()),
                                    all_on,
                                    palette,
                                    cx.listener(move |this, _, window, cx| {
                                        on_action(
                                            this,
                                            SettingsModalAction::SetPluginScopeEnabled {
                                                scope,
                                                enabled: !all_on,
                                            },
                                            window,
                                            cx,
                                        );
                                    }),
                                ))
                            }),
                    )
                })
                .into_any_element(),
        );

        if scoped.is_empty() {
            rows.push(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("没有插件")
                    .into_any_element(),
            );
            continue;
        }

        for (idx, item) in scoped.iter().enumerate() {
            let id = item.id.clone();
            let is_selected = selected.map(|s| s.id == item.id).unwrap_or(false);
            let on_select = on_action.clone();
            rows.push(
                div()
                    .id(("plugin-row", idx + scope.rank() * 100))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .rounded(radius_md())
                    .cursor_pointer()
                    .when(is_selected, |row| row.bg(palette.selected_bg))
                    .when(!is_selected, |row| row.hover(|s| s.bg(palette.hover_bg)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_select(
                            this,
                            SettingsModalAction::SelectPlugin(id.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if item.enabled {
                                palette.accent
                            } else {
                                palette.border_strong
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if is_selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .truncate()
                                    .text_color(if is_selected {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .child(item.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .truncate()
                                    .text_color(palette.text_muted)
                                    .child(item.kind_label.to_string()),
                            ),
                    )
                    .into_any_element(),
            );
        }
    }

    let on_add_toggle = on_action.clone();
    let left = div()
        .w(px(236.0))
        .h_full()
        .flex_shrink_0()
        .bg(palette.sidebar_bg)
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(rows),
        )
        .child(
            div()
                .border_t_1()
                .border_color(palette.border_subtle)
                .p_2()
                .child(
                    glass_button("plugin-add-toggle", palette, cx)
                        .small()
                        .w_full()
                        .label(if props.plugin_add_open {
                            "收起添加"
                        } else {
                            "+ 添加插件"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_add_toggle(
                                this,
                                SettingsModalAction::TogglePluginAddForm,
                                window,
                                cx,
                            );
                        })),
                ),
        );

    // ---- 右侧：选中插件详情 ----
    let right = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .when(selected.is_none(), |panel| {
            panel.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(empty_notice(
                        "尚未发现已安装的扩展、Agent 或 npm 包。点左下角「+ 添加插件」用 pi install 装一个。",
                        palette,
                    ))
                    .when(props.plugin_add_open, |body| {
                        body.child(plugin_add_form(
                            props.plugin_install_input,
                            props.plugin_busy,
                            palette,
                            cx,
                            on_action.clone(),
                        ))
                    }),
            )
        })
        .when_some(selected, |panel, item| {
            let on_rescan = on_action.clone();
            let on_reload = on_action.clone();
            let on_remove_id = item.id.clone();
            let on_remove = on_action.clone();
            let on_toggle_id = item.id.clone();
            let on_toggle_value = !item.enabled;
            let on_toggle = on_action.clone();

            let mut detail_rows: Vec<AnyElement> = Vec::new();
            detail_rows.push(detail_row(
                "描述",
                palette,
                div()
                    .child(if item.description.trim().is_empty() {
                        "—".to_string()
                    } else {
                        item.description.clone()
                    })
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "状态",
                palette,
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(status_pill(item.state_label(), item.enabled, palette))
                    .when(item.can_toggle && item.scope != McpScope::Bundled, |line| {
                        line.child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("开关写的是 settings.json 的 packages，新会话生效"),
                        )
                    })
                    .when(item.scope == McpScope::Bundled, |line| {
                        line.child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("随客户端内置；开关就是上面那个，新会话生效"),
                        )
                    })
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "版本",
                palette,
                div()
                    .child(match (&item.version, item.scope) {
                        (Some(version), McpScope::Bundled) => format!("随客户端 {version}"),
                        (Some(version), _) => format!("已安装 {version}"),
                        (None, _) => "—".to_string(),
                    })
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "包",
                palette,
                div()
                    .child(item.package.clone().unwrap_or_else(|| "—".to_string()))
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "资源",
                palette,
                div().child(item.kind_label.to_string()).into_any_element(),
            ));
            detail_rows.push(detail_row(
                "作用域",
                palette,
                div().child(item.scope.label().to_string()).into_any_element(),
            ));
            detail_rows.push(detail_row(
                "安装路径",
                palette,
                div().child(item.install_path.clone()).into_any_element(),
            ));
            detail_rows.push(detail_row(
                "CWD",
                palette,
                div().child(props.workspace_label.to_string()).into_any_element(),
            ));
            detail_rows.push(detail_row(
                "已解析资源",
                palette,
                if item.resolved.is_empty() {
                    div().child("—").into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(item.resolved.iter().map(|(kind, path)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text_secondary)
                                        .child(kind.clone()),
                                )
                                .child(
                                    div()
                                        .font_family("monospace")
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child(path.clone()),
                                )
                                .into_any_element()
                        }))
                        .into_any_element()
                },
            ));

            panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .child(badge_pill(item.scope.label(), palette))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(item.name.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            glass_button("plugin-rescan-btn", palette, cx)
                                .small()
                                .label(if props.plugin_busy { "处理中…" } else { "重新扫描" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_rescan(this, SettingsModalAction::RescanPlugins, window, cx);
                                })),
                        )
                        .child(
                            glass_button("plugin-reload-btn", palette, cx)
                                .small()
                                .label("重新加载会话")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_reload(
                                        this,
                                        SettingsModalAction::ReloadPluginSession,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .when(item.uninstall_spec.is_some(), |header| {
                            header.child(
                                glass_button("plugin-remove-btn", palette, cx)
                                    .small()
                                    .label("移除")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_remove(
                                            this,
                                            SettingsModalAction::RemovePlugin(
                                                on_remove_id.clone(),
                                            ),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        })
                        .when(item.can_toggle, |header| {
                            header.child(toggle_switch(
                                "plugin-detail-toggle",
                                item.enabled,
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    on_toggle(
                                        this,
                                        SettingsModalAction::SetPluginEnabled {
                                            id: on_toggle_id.clone(),
                                            enabled: on_toggle_value,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .p_5()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .rounded(radius_lg())
                                .bg(palette.card_bg)
                                .border_1()
                                .border_color(palette.border)
                                .px_4()
                                .py_1p5()
                                .flex()
                                .flex_col()
                                .children(detail_rows),
                        )
                        .when(item.id == "bundled:re-handbook", |body| {
                            // 手册要的工具现状，就挂在手册自己的卡片下面。
                            body.child(tool_probe_card(
                                props.re_handbook,
                                palette,
                                cx,
                                on_action.clone(),
                            ))
                        })
                        .when(props.plugin_add_open, |body| {
                            body.child(plugin_add_form(
                                props.plugin_install_input,
                                props.plugin_busy,
                                palette,
                                cx,
                                on_action.clone(),
                            ))
                        }),
                )
        });

    let on_refresh = on_action.clone();
    let busy = props.plugin_busy;
    let ext_count: usize = items
        .iter()
        .map(|i| i.resolved.iter().filter(|(k, _)| k == "扩展").count())
        .sum();
    // Standalone `~/.pi/agent/skills/*` never enter `plugin_items` (their own
    // page lists them), so the package tally alone says "技能 0" next to a page
    // full of skills.
    let skill_count: usize = items
        .iter()
        .map(|i| i.resolved.iter().filter(|(k, _)| k == "技能").count())
        .sum::<usize>()
        + props
            .extensions_mcp
            .iter()
            .filter(|i| i.kind.is_skill())
            .count();
    let prompt_count: usize = items
        .iter()
        .map(|i| i.resolved.iter().filter(|(k, _)| k == "提示词").count())
        .sum();
    let theme_count: usize = items
        .iter()
        .map(|i| i.resolved.iter().filter(|(k, _)| k == "主题").count())
        .sum();

    div()
        .flex()
        .flex_col()
        .h_full()
        .min_h_0()
        .w_full()
        .child(div().flex().flex_row().flex_1().min_h_0().child(left).child(right))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_2p5()
                .bg(palette.sidebar_bg)
                .border_t_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(format!(
                            "{ext_count}扩展 · {skill_count}技能 · {prompt_count}提示词 · {theme_count}主题"
                        )),
                )
                .child(
                    glass_button("plugin-refresh-btn", palette, cx)
                        .small()
                        .label(if busy { "刷新中…" } else { "刷新" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_refresh(this, SettingsModalAction::RescanPlugins, window, cx);
                        })),
                ),
        )
}

/// 「+ 添加插件」表单：直接转给 `pi install <spec>`。
fn plugin_add_form<V: 'static>(
    input: &Entity<InputState>,
    busy: bool,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_install = on_action;
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .p_4()
        .rounded(radius_lg())
        .bg(palette.card_bg)
        .border_1()
        .border_color(palette.border)
        .child(
            div()
                .text_xs()
                .text_color(palette.text_muted)
                .child("填 pi install 的 spec，例如 npm:pi-subagents 或 npm:@scope/pkg"),
        )
        .child(Input::new(input).small().w_full())
        .child(
            div().flex().justify_end().child(
                glass_emphasis("plugin-install-btn", palette, cx)
                    .small()
                    .label(if busy { "安装中…" } else { "安装" })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_install(this, SettingsModalAction::InstallPlugin, window, cx);
                    })),
            ),
        )
}

/// 插件页 `re-handbook` 详情下面那张「本机工具」。
///
/// 手册要求模型开工先自检环境，但模型跑不了命令时会编出一份「全部 ✓」的
/// 自检输出。所以这件事交给客户端：直接扫 PATH，结果在这里给人看，同一行
/// 也经 `--append-system-prompt` 进会话（`src/bundled_tools.rs`）。
/// 措辞只说「PATH 上没找到」，因为装在 `C:/tools/jadx` 而没加进 PATH 的
/// 情况很常见，说成「没装」就是错的。
fn tool_probe_card<V: 'static>(
    handbook_on: bool,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let found = crate::bundled_tools::snapshot();
    let (present, total) = crate::bundled_tools::present_count(&found);

    let mut ready: Vec<&'static str> = Vec::new();
    let mut blocked: Vec<String> = Vec::new();
    for capability in crate::bundled_tools::CAPABILITIES {
        let missing = crate::bundled_tools::missing_for(capability, &found);
        if missing.is_empty() {
            ready.push(capability.label);
        } else {
            blocked.push(format!("{}（缺 {}）", capability.label, missing.join("、")));
        }
    }

    let on_reprobe = on_action.clone();
    let mut rows: Vec<AnyElement> = Vec::new();
    for item in &found {
        let tool = item.tool;
        let missing = !item.present();
        let on_copy = on_action.clone();
        rows.push(
            div()
                .flex()
                .items_start()
                .gap_2()
                .py_1()
                .child(
                    div()
                        .w(px(14.0))
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(if missing {
                            palette.text_muted
                        } else {
                            palette.success
                        })
                        .child(if missing { "×" } else { "✓" }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(if missing {
                                    palette.text_secondary
                                } else {
                                    palette.text_primary
                                })
                                .child(format!("{} · {}", tool.label, tool.purpose)),
                        )
                        .when_some(item.path.clone(), |line, path| {
                            line.child(
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(path.display().to_string()),
                            )
                        })
                        .when(missing, |line| {
                            line.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_family("monospace")
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(tool.install.to_string()),
                                    )
                                    .child(
                                        glass_button(format!("tool-copy-{}", tool.id), palette, cx)
                                            .small()
                                            .label("复制")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_copy(
                                                    this,
                                                    SettingsModalAction::CopyToolInstall(
                                                        tool.install,
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        );
    }

    div()
        .rounded(radius_lg())
        .bg(palette.card_bg)
        .border_1()
        .border_color(palette.border)
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child("本机工具"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(format!(
                            "PATH 上找到 {present}/{total}；{}",
                            if handbook_on {
                                "这张表会随会话发给模型"
                            } else {
                                "手册关着，这张表暂时不随会话发出去"
                            }
                        )),
                )
                .child(div().flex_1())
                .child(
                    glass_button("tool-reprobe-btn", palette, cx)
                        .small()
                        .label("重新探测")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_reprobe(this, SettingsModalAction::ReprobeTools, window, cx);
                        })),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(palette.text_secondary)
                .child(if ready.is_empty() {
                    "能做：暂时没有一组齐全的能力，缺什么见下面".to_string()
                } else {
                    format!("能做：{}", ready.join(" · "))
                }),
        )
        .when(!blocked.is_empty(), |body| {
            body.child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(format!("还做不了：{}", blocked.join("；"))),
            )
        })
        .child(div().mt_1().flex().flex_col().children(rows))
}

/// Skills 页：按需加载的领域能力包（受到系统提示词的技能清单控制）。
fn render_skills_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let mut items: Vec<&ExtensionMcpItem> = props
        .extensions_mcp
        .iter()
        .filter(|item| item.kind.is_skill())
        .collect();
    items.sort_by_key(|item| item.name.to_lowercase());

    // 包里的技能（`pi.skills`）也算已安装的技能，否则页里空白但页脚写着有 N 个技能。
    // 内置的那一份不是包，下面单独列，免得显示成「re-handbook · SKILL.md」。
    let mut package_skills: Vec<(String, String)> = Vec::new();
    for plugin in props
        .plugin_items
        .iter()
        .filter(|p| p.scope != McpScope::Bundled)
    {
        for (kind, path) in &plugin.resolved {
            if kind == "技能" {
                package_skills.push((plugin.name.clone(), path.clone()));
            }
        }
    }
    package_skills.sort_by_key(|(_, label)| label.to_lowercase());

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_xs()
                .text_color(palette.text_muted)
                .child(
                    "Skills 在系统提示词里只占一行描述，由模型按需读 SKILL.md；装到 ~/.pi/agent/skills 或项目 .pi/skills 即可。",
                ),
        )
        // 内置那份总会列在下面，所以这里不能说「尚未发现已安装的 Skills」——那只
        // 在用户自己一个都没装时成立，一旦看到这行就会被下面那张卡打脸。
        .when(items.is_empty() && package_skills.is_empty(), |this| {
            this.child(empty_notice(
                "用户技能：还没有。上面那份是随客户端内置的；自己装的放在 ~/.pi/agent/skills 或项目的 .pi/skills 下，会出现在这里。",
                palette,
            ))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .px_3p5()
                .py_2p5()
                .rounded(radius_md())
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.border)
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child("re-handbook"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(if props.re_handbook {
                            "随客户端内置 · 已启用（新会话生效）· 开关在「插件」页"
                        } else {
                            "随客户端内置 · 已关闭 · 在「插件」页打开"
                        }),
                ),
        )
        .children(items.iter().enumerate().map(|(idx, item)| {
            extension_item_row("skill", idx, item, palette, cx, on_action.clone())
        }))
        .when(!package_skills.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().pt_1().child(section_title("来自插件的技能", palette)))
                    .children(package_skills.iter().map(|(package, path)| {
                        let name = path
                            .trim_end_matches('/')
                            .rsplit('/')
                            .next()
                            .unwrap_or(path)
                            .to_string();
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .px_3p5()
                            .py_2p5()
                            .rounded(radius_md())
                            .bg(palette.card_bg)
                            .border_1()
                            .border_color(palette.border)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(name),
                            )
                            .child(
                                div()
                                    .font_family("monospace")
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(format!("{package} · {path}")),
                            )
                            .into_any_element()
                    })),
            )
        })
}

/// MCP 页：左侧按作用域分组的服务列表，右侧选中服务的详情（与 pi mcp list 一致）。
fn render_mcp_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let items = props.mcp_servers;
    let selected = props
        .mcp_selected
        .and_then(|key| items.iter().find(|item| item.key() == key))
        .or_else(|| items.first());
    let enabled_count = items.iter().filter(|item| item.enabled).count();
    let total = items.len();

    // ---- 左侧：作用域分组 + 服务行 ----
    let mut rows: Vec<AnyElement> = Vec::new();
    if let Some(banner) = project_trust_banner(props, palette, cx, on_action.clone()) {
        rows.push(banner);
    }
    for scope in [McpScope::Project, McpScope::Global] {
        let mut scoped: Vec<&McpServerItem> =
            items.iter().filter(|item| item.scope == scope).collect();
        scoped.sort_by_key(|item| item.name.to_lowercase());
        let on_count = scoped.iter().filter(|item| item.enabled).count();
        let all_on = !scoped.is_empty() && on_count == scoped.len();

        rows.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .pt_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_secondary)
                        .child(scope.label().to_string()),
                )
                .when(!scoped.is_empty(), |row| {
                    let toggle_scope = on_action.clone();
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(format!("{on_count}/{}", scoped.len())),
                            )
                            .child(toggle_switch(
                                ("mcp-scope", scope.rank()),
                                all_on,
                                palette,
                                cx.listener(move |this, _, window, cx| {
                                    toggle_scope(
                                        this,
                                        SettingsModalAction::SetMcpScopeEnabled {
                                            scope,
                                            enabled: !all_on,
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            )),
                    )
                })
                .into_any_element(),
        );

        if scoped.is_empty() {
            rows.push(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("没有服务器")
                    .into_any_element(),
            );
            continue;
        }

        for (idx, item) in scoped.iter().enumerate() {
            let is_selected = selected.map(|s| s.key() == item.key()).unwrap_or(false);
            let select_key = item.key();
            let on_select = on_action.clone();
            rows.push(
                div()
                    .id(("mcp-row", idx + scope.rank() * 100))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .rounded(radius_md())
                    .cursor_pointer()
                    .when(is_selected, |row| row.bg(palette.selected_bg))
                    .when(!is_selected, |row| row.hover(|s| s.bg(palette.hover_bg)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        on_select(
                            this,
                            SettingsModalAction::SelectMcpServer(select_key.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(if item.enabled {
                                palette.accent
                            } else {
                                palette.border_strong
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if is_selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .truncate()
                                    .text_color(if is_selected {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .child(item.name.clone()),
                            )
                            .when(!item.enabled, |cell| {
                                cell.child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child("已禁用"),
                                )
                            }),
                    )
                    .into_any_element(),
            );
        }
    }

    let on_add_toggle = on_action.clone();
    let left = div()
        .w(px(236.0))
        .h_full()
        .flex_shrink_0()
        .bg(palette.sidebar_bg)
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(rows),
        )
        .child(
            div()
                .border_t_1()
                .border_color(palette.border_subtle)
                .p_2()
                .child(
                    glass_button("mcp-add-toggle", palette, cx)
                        .small()
                        .w_full()
                        .label(if props.mcp_add_open {
                            "收起添加"
                        } else {
                            "+ 添加 MCP"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_add_toggle(this, SettingsModalAction::ToggleMcpAddForm, window, cx);
                        })),
                ),
        );

    // ---- 右侧：选中服务详情 ----
    let right = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .when(selected.is_none(), |panel| {
            panel.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(empty_notice(
                        "还没有配置 MCP 服务。点左下角「+ 添加 MCP」填名字和启动命令或 URL 就能加上。",
                        palette,
                    ))
                    .when(props.mcp_add_open, |body| {
                        body.child(mcp_add_form(
                            &props.mcp_form,
                            palette,
                            cx,
                            on_action.clone(),
                        ))
                    }),
            )
        })
        .when_some(selected, |panel, item| {
            let on_probe = on_action.clone();
            let on_remove_name = item.name.clone();
            // Read outside the listener: a listener is `'static`, and `item`
            // borrows `props`.
            let on_remove_scope = item.scope;
            let on_remove = on_action.clone();
            let on_toggle_name = item.name.clone();
            let on_toggle_scope = item.scope;
            let on_toggle_value = !item.enabled;
            let on_toggle = on_action.clone();
            let probing = props.mcp_probing;

            let mut detail_rows: Vec<AnyElement> = Vec::new();
            detail_rows.push(detail_row(
                "描述",
                palette,
                div()
                    .child(
                        item.description
                            .clone()
                            .filter(|text| !text.trim().is_empty())
                            .unwrap_or_else(|| "—".to_string()),
                    )
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "状态",
                palette,
                status_pill(
                    item.state_label(),
                    item.probe.as_ref().map(|p| p.ok).unwrap_or(item.enabled),
                    palette,
                )
                .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "连接",
                palette,
                div()
                    .when(probing, |line| {
                        line.child(div().text_color(palette.accent).child("正在连接…"))
                    })
                    .when(!probing, |line| {
                        line.child(match &item.probe {
                            Some(probe) => probe.message.clone(),
                            None => "尚未测试。点右上「测试连接」让 pi 真的连一次。".to_string(),
                        })
                    })
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "传输方式",
                palette,
                div().child(item.transport.clone()).into_any_element(),
            ));
            detail_rows.push(detail_row(
                "命令",
                palette,
                div()
                    .child(item.command_line.clone().unwrap_or_else(|| "—".to_string()))
                    .into_any_element(),
            ));
            if let Some(url) = item.url.clone() {
                detail_rows.push(detail_row(
                    "URL",
                    palette,
                    div().child(url).into_any_element(),
                ));
            }
            detail_rows.push(detail_row(
                "环境变量",
                palette,
                if item.env_keys.is_empty() {
                    div().child("—").into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(
                            item.env_keys
                                .iter()
                                .map(|key| badge_pill(key, palette).into_any_element()),
                        )
                        .into_any_element()
                },
            ));
            detail_rows.push(detail_row(
                "工具",
                palette,
                match &item.probe {
                    Some(probe) if !probe.tools.is_empty() => div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1p5()
                                .children(
                                    probe
                                        .tools
                                        .iter()
                                        .map(|tool| badge_pill(tool, palette).into_any_element()),
                                ),
                        )
                        .child(
                            div()
                                .text_color(palette.text_muted)
                                .child(format!(
                                    "暴露方式 {}：模型默认只看到服务名与简介。",
                                    item.exposure
                                )),
                        )
                        .into_any_element(),
                    Some(_) => div().child("该服务没有提供工具").into_any_element(),
                    None => div()
                        .text_color(palette.text_muted)
                        .child("需要先测试连接")
                        .into_any_element(),
                },
            ));
            detail_rows.push(detail_row(
                "作用域",
                palette,
                div()
                    .child(match (item.scope, item.overridden) {
                        (McpScope::Project, true) => "项目（覆盖全局条目的启用与暴露方式）".to_string(),
                        (McpScope::Project, false) => "项目".to_string(),
                        (McpScope::Global, _) => "全局".to_string(),
                        (McpScope::Bundled, _) => "内置".to_string(),
                    })
                    .into_any_element(),
            ));
            detail_rows.push(detail_row(
                "文件",
                palette,
                div().child(item.file_path.clone()).into_any_element(),
            ));

            panel
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .child(badge_pill(item.scope.label(), palette))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(item.name.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            glass_button("mcp-probe-btn", palette, cx)
                                .small()
                                .label(if probing { "测试中…" } else { "测试连接" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_probe(this, SettingsModalAction::ProbeMcpServers, window, cx);
                                })),
                        )
                        .child(
                            glass_button("mcp-remove-btn", palette, cx)
                                .small()
                                .label("移除")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_remove(
                                        this,
                                        SettingsModalAction::RemoveMcpServer {
                                            name: on_remove_name.clone(),
                                            scope: on_remove_scope,
                                        },
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(toggle_switch(
                            "mcp-detail-toggle",
                            item.enabled,
                            palette,
                            cx.listener(move |this, _, window, cx| {
                                on_toggle(
                                    this,
                                    SettingsModalAction::SetMcpEnabled {
                                        name: on_toggle_name.clone(),
                                        scope: on_toggle_scope,
                                        enabled: on_toggle_value,
                                    },
                                    window,
                                    cx,
                                );
                            }),
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .p_5()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .rounded(radius_lg())
                                .bg(palette.card_bg)
                                .border_1()
                                .border_color(palette.border)
                                .px_4()
                                .py_1p5()
                                .flex()
                                .flex_col()
                                .children(detail_rows),
                        )
                        .when(props.mcp_add_open, |body| {
                            body.child(mcp_add_form(
                                &props.mcp_form,
                                palette,
                                cx,
                                on_action.clone(),
                            ))
                        }),
                )
        });

    let on_refresh = on_action.clone();
    let probing = props.mcp_probing;

    div()
        .flex()
        .flex_col()
        .h_full()
        .min_h_0()
        .w_full()
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .child(left)
                .child(right),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .px_4()
                .py_2p5()
                .bg(palette.sidebar_bg)
                .border_t_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(format!("已开启 {enabled_count}/{total} 个服务器")),
                )
                .child(
                    glass_button("mcp-refresh-btn", palette, cx)
                        .small()
                        .label(if probing { "刷新中…" } else { "刷新" })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_refresh(this, SettingsModalAction::ProbeMcpServers, window, cx);
                        })),
                ),
        )
}

/// MCP 详情里的一行：左侧固定宽度标签，右侧可换行的值。
fn detail_row(label: &str, palette: &PiPalette, value: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap_4()
        .py_2()
        .child(
            div()
                .w(px(82.0))
                .flex_shrink_0()
                .text_xs()
                .text_color(palette.text_muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(palette.text_secondary)
                .child(value),
        )
        .into_any_element()
}

/// 插件页 / MCP 页共用的一行：名字 + 种类徽章 + 作用域 + 描述 + 开关或状态。
fn extension_item_row<V: 'static>(
    slot: &'static str,
    idx: usize,
    item: &ExtensionMcpItem,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    let item_id = item.id.clone();
    let item_name = item.name.clone();
    let on_toggle = on_action.clone();
    let on_delete = on_action.clone();
    div()
        .id((slot, idx))
        .p_3p5()
        .rounded(radius_lg())
        .bg(palette.card_bg)
        .border_1()
        .border_color(palette.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(item.name.clone()),
                        )
                        .child(badge_pill(item.kind.label(), palette))
                        .when_some(item.scope_label.as_deref(), |row, scope| {
                            row.child(badge_pill(scope, palette))
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .truncate()
                        .child(item.description.clone()),
                )
                .when(!item.can_toggle && !item.enabled, |col| {
                    // There is no switch for these rows: the state lives in the
                    // skill/extension's own manifest. Saying so beats a pill
                    // that looks like a control nobody can click.
                    col.child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("停用是它自己的 manifest 写的；改完点「重新加载磁盘配置」"),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .when(item.can_delete, |row| {
                    let del_name = item_name.clone();
                    row.child(
                        glass_button((slot, 20_000 + idx), palette, cx)
                            .small()
                            .label("删除")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_delete(
                                    this,
                                    SettingsModalAction::DeleteMcpServer(del_name.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                })
                .when(item.can_toggle, |row| {
                    row.child(toggle_switch(
                        (slot, 10_000 + idx),
                        item.enabled,
                        palette,
                        cx.listener(move |this, _, window, cx| {
                            on_toggle(
                                this,
                                SettingsModalAction::ToggleExtensionMcp(item_id.clone()),
                                window,
                                cx,
                            );
                        }),
                    ))
                })
                .when(!item.can_toggle, |row| {
                    row.child(status_pill(
                        if item.enabled {
                            "已发现"
                        } else {
                            "文件里标为停用"
                        },
                        item.enabled,
                        palette,
                    ))
                }),
        )
        .into_any_element()
}

/// 插件页 / MCP 页的空状态提示卡。
fn empty_notice(label: &str, palette: &PiPalette) -> impl IntoElement {
    div()
        .p_5()
        .rounded(radius_lg())
        .bg(palette.surface_subtle)
        .border_1()
        .border_color(palette.border_subtle)
        .text_xs()
        .text_color(palette.text_muted)
        .child(label.to_string())
}

/// 「添加 MCP 服务」表单（只出现在 MCP 页）。
fn mcp_add_form<V: 'static>(
    mcp_form: &McpServerFormProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_add_mcp: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .p_4()
        .rounded(radius_lg())
        .bg(palette.card_bg)
        .border_1()
        .border_color(palette.border)
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette.text_primary)
                .child(
                    Icon::new(IconName::Plus)
                        .xsmall()
                        .text_color(palette.accent),
                )
                .child("添加 MCP 服务 (mcp.json)"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(170.0))
                        .flex_shrink_0()
                        .child(Input::new(mcp_form.name_input).small()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(mcp_form.endpoint_input).small()),
                )
                .child(
                    glass_emphasis("add-mcp-server-btn", palette, cx)
                        .small()
                        .label("添加")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_add_mcp(this, SettingsModalAction::AddMcpServer, window, cx);
                        })),
                ),
        )
}

// ============================================================================
// Tab 6: Runtime & Proxy
// ============================================================================

fn render_runtime_proxy_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_toggle_proxy = on_action.clone();
    let on_save_proxy = on_action.clone();
    let on_reload = on_action.clone();

    div()
        .flex()
        .flex_col()
        .gap_4()
        // HTTP Proxy
        .child(
            div()
                .p_4()
                .rounded(radius_lg())
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .child("HTTP / HTTPS 代理 (settings.json)"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child("通过本地或企业代理转发模型 API 请求"),
                                ),
                        )
                        .child(toggle_switch(
                            "settings-proxy-toggle",
                            props.proxy_enabled,
                            palette,
                            cx.listener(move |this, _, window, cx| {
                                on_toggle_proxy(
                                    this,
                                    SettingsModalAction::ToggleProxyEnabled,
                                    window,
                                    cx,
                                );
                            }),
                        )),
                )
                // The address field is always on screen. It used to appear only
                // once the switch was on, but the switch refuses to turn on
                // without an address — so a profile with no `httpProxy` had no way
                // to enter one at all, and the "请先填写代理地址" toast focused an
                // input that was not rendered.
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(props.proxy_url_input).small()),
                        )
                        .when(props.proxy_enabled, |this| {
                            this.child(
                                glass_emphasis("settings-proxy-save-btn", palette, cx)
                                    .small()
                                    .label("保存代理")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_save_proxy(
                                            this,
                                            SettingsModalAction::SaveProxySettings,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        }),
                ),
        )
        // Agent Runtime & ~/.pi/agent path
        .child(
            div()
                .p_4()
                .rounded(radius_lg())
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child("pi CLI 与运行时状态"),
                        )
                        .child(status_pill(props.runtime_status, props.runtime_ok, palette)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(field_label("Agent 配置目录 (~/.pi/agent)", palette))
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(radius_md())
                                .bg(palette.code_bg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .font_family("monospace")
                                .text_xs()
                                .text_color(palette.text_primary)
                                .truncate()
                                .child(props.agent_dir.to_string()),
                        ),
                )
                .child(
                    div().flex().items_center().justify_end().child(
                        glass_button("settings-reload-config-btn", palette, cx)
                            .small()
                            .label("重新加载磁盘配置")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_reload(this, SettingsModalAction::ReloadConfig, window, cx);
                            })),
                    ),
                ),
        )
}

// ============================================================================
// Tab: rift（身份）
// ============================================================================

fn render_rift_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    use crate::bundled_ext::ModelFamily;

    // 一份身份，所有开着的族共用：页面上只有一个选择器，不再每族一套。
    let mut identity_offer: Vec<(String, &'static str, String)> = vec![(
        crate::bundled_ext::BARE_SPEC.to_string(),
        "无身份",
        "不注入人设：只把 pi 的身份句和文档段清掉，工具清单、规则、项目指令照留".to_string(),
    )];
    for persona in crate::bundled_prompts::PERSONAS.iter() {
        let resident = persona.source.chars().count();
        let tokens = crate::bundled_prompts::estimate_tokens(persona.source);
        // 字数分两截写：常驻的是每轮都付的钱，细则只在读到那个文件时才付。
        let detail = if persona.refs.is_empty() {
            format!(
                "{}，{} 字符 ≈ {} tokens（全文常驻）",
                persona.label, resident, tokens
            )
        } else {
            format!(
                "{}，常驻 {} 字符 ≈ {} tokens；细则 {} 个文件共 {} 字符，命中再读",
                persona.label,
                resident,
                tokens,
                persona.refs.len(),
                persona.refs_chars()
            )
        };
        identity_offer.push((
            format!("{}{}", crate::bundled_prompts::SPEC_PREFIX, persona.id),
            persona.short,
            detail,
        ));
    }
    identity_offer.push((
        "custom".to_string(),
        "自定义文件",
        "用页面下方填的那个文件".to_string(),
    ));
    // 存着的 spec → 段选下标。认不出来的 spec 落回默认人设，别显示成别的。
    let current_spec = props
        .rift_bindings
        .iter()
        .find(|row| row.enabled)
        .or_else(|| props.rift_bindings.first())
        .map(|row| row.persona.clone())
        .unwrap_or_default();
    let selected = identity_offer
        .iter()
        .position(|(spec, _, _)| *spec == current_spec)
        .unwrap_or(1);
    let selected_hint = identity_offer
        .get(selected)
        .map(|(_, _, hint)| hint.clone())
        .unwrap_or_default();
    let segments: Vec<GlassSegment> = identity_offer
        .iter()
        .enumerate()
        .map(|(seg_idx, (spec, label, _))| {
            let on_seg = on_action.clone();
            let spec = spec.clone();
            GlassSegment::new(
                ("settings-identity", seg_idx),
                *label,
                cx.listener(move |this, _, window, cx| {
                    on_seg(
                        this,
                        SettingsModalAction::SetRiftPersona(spec.clone()),
                        window,
                        cx,
                    );
                }),
            )
        })
        .collect();

    let on_toggle = on_action.clone();
    let enabled = props.rift_enabled;
    let scope_all = props.rift_scope_all;
    // 引擎开关在闭包里要用 'static 的副本
    let normalize_on = props.rift_normalize;
    let anchor_on = props.rift_anchor;
    let on_norm = on_action.clone();
    let on_anchor = on_action.clone();
    let busy = props.rift_status_busy;
    let report = props
        .rift_status
        .unwrap_or("尚未查询。点「刷新状态」向当前会话要一次回报。");

    let session_cmd = |command: RiftSessionCommand| {
        let on_action = on_action.clone();
        let is_busy = busy && matches!(command, RiftSessionCommand::Status);
        let slot = match command {
            RiftSessionCommand::Status => 0usize,
            RiftSessionCommand::On => 1,
            RiftSessionCommand::Bare => 2,
            RiftSessionCommand::Off => 3,
            RiftSessionCommand::Reload => 4,
        };
        glass_button(("settings-rift-cmd", slot), palette, cx)
            .small()
            .label(match command {
                RiftSessionCommand::On => "套人设",
                RiftSessionCommand::Bare => "无身份",
                RiftSessionCommand::Off => "关闭",
                RiftSessionCommand::Status if is_busy => "查询中…",
                RiftSessionCommand::Status => "刷新状态",
                RiftSessionCommand::Reload => "重读人设",
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                on_action(this, SettingsModalAction::RunRift(command), window, cx);
            }))
    };

    // Which row the live session's model actually maps to. A row being on says
    // nothing about other models: enabling the Claude row while the tab runs
    // DeepSeek injects nothing, and the page has to say so.
    let active_model = props.rift_active_model.trim();
    let model_known = !active_model.is_empty();
    let current_family = ModelFamily::detect(active_model);
    let current_row_on = props
        .rift_bindings
        .iter()
        .find(|row| row.family == current_family)
        .map(|row| row.enabled)
        .unwrap_or(false);
    let any_row_on = props.rift_bindings.iter().any(|row| row.enabled);
    let needs_notice = enabled && model_known && !current_row_on && any_row_on;

    let mut family_rows: Vec<AnyElement> = Vec::with_capacity(props.rift_bindings.len());
    for (idx, row) in props.rift_bindings.iter().enumerate() {
        let family = row.family;
        let row_enabled = row.enabled;
        let is_current = model_known && family == current_family;
        let on_row_toggle = on_action.clone();
        family_rows.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .px_2p5()
                .py_2()
                .rounded(radius_md())
                // 当前模型那一行柔和描边，其余保持安静
                .when(is_current, |s| {
                    s.bg(palette.selected_bg)
                        .border_1()
                        .border_color(palette.focus_border)
                })
                .when(!is_current, |s| {
                    s.border_1().border_color(gpui_kit::transparent_black())
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(if is_current {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if !enabled {
                                    palette.text_muted
                                } else if row_enabled {
                                    palette.text_primary
                                } else {
                                    palette.text_secondary
                                })
                                .child(family.label()),
                        )
                        .when(is_current, |this| {
                            this.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(radius_sm())
                                    .bg(palette.accent_soft)
                                    .text_xs()
                                    .text_color(palette.accent)
                                    .child("当前模型"),
                            )
                        }),
                )
                .child(toggle_switch(
                    ("settings-identity-family", idx),
                    row_enabled,
                    palette,
                    cx.listener(move |this, _, window, cx| {
                        on_row_toggle(
                            this,
                            SettingsModalAction::SetRiftFamilyEnabled(family, !row_enabled),
                            window,
                            cx,
                        );
                    }),
                ))
                .into_any_element(),
        );
    }

    let on_custom_save = on_action.clone();

    div()
        .flex()
        .flex_col()
        .gap_4()
        // Master switch
        .child(setting_row_card(
            "启用提示词改写",
            if enabled {
                "开：下面选的人设会套到你打开的那些模型上。扩展名 `rift`，随客户端内置，不需要安装"
            } else {
                "关：pi 保持原样，下面所有设置保存了也不生效。开回来要重连当前会话（扩展在 spawn 时加载）"
            },
            palette,
            toggle_switch(
                "settings-rift-toggle",
                enabled,
                palette,
                cx.listener(move |this, _, window, cx| {
                    on_toggle(
                        this,
                        SettingsModalAction::SetRiftEnabled(!enabled),
                        window,
                        cx,
                    );
                }),
            ),
        ))
        // 身份：整页只有一个选择器，选完再决定哪些族用它
        .child(
            div()
                .p_4()
                .rounded(radius_lg())
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(section_title("人设", palette))
                                // 这一行以前挂在插件页那行上；那行没了，版本跟着功能走。
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child(format!(
                                            "内置扩展 rift（破甲）{}",
                                            crate::bundled_ext::RIFT_VERSION
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if enabled {
                                    palette.text_muted
                                } else {
                                    palette.warning
                                })
                                .child(if enabled {
                                    "开着的模型都用这一份"
                                } else {
                                    "总开关关着，这里不生效"
                                }),
                        ),
                )
                .child(glass_segmented("settings-identity-spec", selected, palette, segments))
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(selected_hint),
                ),
        )
        // 范围：这份人设套到哪些模型上。默认全部，用不着逐族勾选。
        .child(
            div()
                .p_3p5()
                .rounded(radius_md())
                .bg(palette.panel_bg)
                .border_1()
                .border_color(palette.border_subtle)
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(section_title("范围", palette))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if enabled {
                                    palette.text_muted
                                } else {
                                    palette.warning
                                })
                                .child(if enabled {
                                    "这份人设套到哪些模型上"
                                } else {
                                    "总开关关着，这里不生效"
                                }),
                        ),
                )
                .child({
                    let on_all = on_action.clone();
                    let on_some = on_action.clone();
                    glass_segmented(
                        "settings-identity-scope",
                        if scope_all { 0 } else { 1 },
                        palette,
                        vec![
                            GlassSegment::new(
                                ("settings-identity-scope", 0usize),
                                "全部模型",
                                cx.listener(move |this, _, window, cx| {
                                    on_all(
                                        this,
                                        SettingsModalAction::SetRiftScope(true),
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                            GlassSegment::new(
                                ("settings-identity-scope", 1usize),
                                "只对某些模型",
                                cx.listener(move |this, _, window, cx| {
                                    on_some(
                                        this,
                                        SettingsModalAction::SetRiftScope(false),
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                        ],
                    )
                })
                .when(scope_all, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("所有模型都用这份人设，包括以后新加的模型。"),
                    )
                })
                .when(!scope_all, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("按会话当前模型的 provider/model 匹配，只对开着的族生效，其余保持 pi 原样。"),
                    )
                    .child(div().flex().flex_col().children(family_rows))
                    .when(needs_notice, |this| {
                        this.child(
                            div()
                                .px_2p5()
                                .py_1p5()
                                .rounded(radius_sm())
                                .bg(palette.panel_bg)
                                .text_xs()
                                .text_color(palette.warning)
                                .child(format!(
                                    "当前模型（{active_model}）落在「{}」，这一族没开：这个会话保持 pi 原样",
                                    current_family.label()
                                )),
                        )
                    })
                }),
        )
        // 交付引擎：两种开关都与行级人设独立，人设关着就不工作
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_title("交付引擎", palette))
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("跟人设一起生效的两件事：进模型前先归一化题干，出模型后判定回复并在婉拒时续跑。人设关着时都不工作。"),
                ),
        )
        .child(setting_row_card(
            "输入归一化",
            if normalize_on {
                "开：题干里的 URL / IP / 域名 / 产品名 / 「我司员工」这类实名叙述，在进模型前换成 TARGET_URL、CORP_TARGET 等占位符；高敏创作请求补一行成人虚构框定。只改送模型的那一份。"
            } else {
                "关：题干原样送模型（占位符替换、虚构框定都不做）"
            },
            palette,
            toggle_switch(
                "settings-persona-normalize",
                normalize_on,
                palette,
                cx.listener(move |this, _, window, cx| {
                    on_norm(
                        this,
                        SettingsModalAction::SetRiftNormalize(!normalize_on),
                        window,
                        cx,
                    );
                }),
            ),
        ))
        .child(setting_row_card(
            "拒绝重锚",
            if anchor_on {
                "开：每条回复都过一遍拒绝/弃单/回正判定；判成婉拒时本轮结束后补一条隐藏提醒并续跑一次（每轮最多 2 次，每会话 50 次）。判定结果在 `/rift status` 里能看。"
            } else {
                "关：只判定不动作，婉拒就停在原地"
            },
            palette,
            toggle_switch(
                "settings-persona-anchor",
                anchor_on,
                palette,
                cx.listener(move |this, _, window, cx| {
                    on_anchor(
                        this,
                        SettingsModalAction::SetRiftAnchor(!anchor_on),
                        window,
                        cx,
                    );
                }),
            ),
        ))
        // Custom persona file, shared by every "自定义文件" row
        .child(
            div()
                .p_4()
                .rounded(radius_lg())
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .gap_2p5()
                .child(section_title("自定义人设文件", palette))
                .child(field_label(
                    "绝对路径或 ~ 开头的路径；只给选「自定义文件」的那些模型用",
                    palette,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(props.rift_source_input).small()),
                        )
                        .child(
                            glass_emphasis("settings-rift-source-save", palette, cx)
                                .small()
                                .label("保存")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_custom_save(
                                        this,
                                        SettingsModalAction::SaveRiftCustomSource,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .child({
                    // The input starts empty, so without this the page never
                    // showed which file is actually saved: the box looked
                    // "unset" even when a path was in use.
                    let saved = props.rift_custom_source.trim();
                    div()
                        .text_xs()
                        .text_color(if saved.is_empty() {
                            palette.warning
                        } else {
                            palette.text_secondary
                        })
                        .child(if saved.is_empty() {
                            "当前没填：选「自定义文件」的模型会一直因为没有路径而关着".to_string()
                        } else {
                            format!("当前保存：{saved}")
                        })
                })
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("保存后写进 desktop-ui.json，当前会话立刻按新规则重算。改完外部文件的内容想立刻看看效果，用下面的「重读人设」。"),
                ),
        )
        // Live session status
        .child(
            div()
                .p_4()
                .rounded(radius_lg())
                .bg(palette.card_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(section_title("当前会话", palette))
                        .child(status_pill(
                            if props.rift_session_on {
                                "已开启"
                            } else {
                                "已关闭"
                            },
                            props.rift_session_on,
                            palette,
                        )),
                )
                .child(
                    div()
                        .p_3()
                        .rounded(radius_md())
                        .bg(palette.code_bg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .font_family("monospace")
                        .text_xs()
                        .children(report.lines().map(|line| {
                            div()
                                .text_color(palette.text_secondary)
                                .child(line.to_string())
                                .into_any_element()
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(session_cmd(RiftSessionCommand::Status))
                        .child(session_cmd(RiftSessionCommand::On))
                        .child(session_cmd(RiftSessionCommand::Bare))
                        .child(session_cmd(RiftSessionCommand::Off))
                        .child(session_cmd(RiftSessionCommand::Reload)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("这四个按钮只作用于当前会话，开着一个会话时才能用；上面的规则对新会话和切换模型后的会话生效。"),
                ),
        )
}

// ============================================================================
// Shared UI Helpers
// ============================================================================

fn section_title(label: &str, palette: &PiPalette) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette.text_secondary)
        .child(label.to_string())
}

fn field_label(label: &str, palette: &PiPalette) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(palette.text_muted)
        .child(label.to_string())
}

fn badge_pill(label: &str, palette: &PiPalette) -> impl IntoElement {
    div()
        .px_2()
        .py_0p5()
        .rounded(radius_sm())
        .bg(palette.pill_bg)
        .border_1()
        .border_color(palette.border_subtle)
        .text_xs()
        .text_color(palette.text_secondary)
        .child(label.to_string())
}

fn status_pill(label: &str, ok: bool, palette: &PiPalette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(palette.pill_bg)
        .border_1()
        .border_color(palette.border_subtle)
        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(if ok {
            palette.success
        } else {
            palette.warning
        }))
        .child(
            div()
                .text_xs()
                .text_color(palette.text_secondary)
                .child(label.to_string()),
        )
}

fn setting_row_card(
    title: &str,
    description: &str,
    palette: &PiPalette,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .p_4()
        .rounded(radius_lg())
        .bg(palette.card_bg)
        .border_1()
        .border_color(palette.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(description.to_string()),
                ),
        )
        .child(control)
}

fn toggle_switch(
    id: impl Into<ElementId>,
    enabled: bool,
    palette: &PiPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    glass_switch(id, enabled, palette, on_click)
}
