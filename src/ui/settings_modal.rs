use gpui_kit::component::{
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    scroll::ScrollableElement,
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::theme::{lg_specular_border_bg, radius_md, radius_sm, radius_xl, PiPalette};
use crate::config::model_discovery::DiscoveredModel;

// ============================================================================
// Public Types & Props
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    ModelsProviders,
    ExtensionsMcp,
    RuntimeProxy,
}

impl SettingsTab {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::ModelsProviders => "模型与服务商",
            Self::ExtensionsMcp => "扩展与 MCP",
            Self::RuntimeProxy => "运行时与代理",
        }
    }

    pub fn subtitle(&self) -> &'static str {
        match self {
            Self::Appearance => "主题配色与界面字号密度",
            Self::ModelsProviders => "自定义模型服务商 (models.json) 与默认模型配置",
            Self::ExtensionsMcp => "管理已发现的 Extensions、Skills 与 MCP 工具服务",
            Self::RuntimeProxy => "HTTP 代理与 Pi CLI 运行时配置",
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
}

impl ProviderProtocol {
    pub fn label(&self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "OpenAI Completions",
            Self::AnthropicMessages => "Anthropic Messages",
            Self::OpenAiResponses => "OpenAI Responses",
        }
    }

    pub fn api_str(&self) -> &'static str {
        match self {
            Self::OpenAiCompletions => "openai-completions",
            Self::AnthropicMessages => "anthropic-messages",
            Self::OpenAiResponses => "openai-responses",
        }
    }

    pub fn from_api_str(api: Option<&str>) -> Self {
        match api.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("anthropic-messages") | Some("anthropic") => Self::AnthropicMessages,
            Some("openai-responses") => Self::OpenAiResponses,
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

pub struct McpServerFormProps<'a> {
    pub name_input: &'a Entity<InputState>,
    pub endpoint_input: &'a Entity<InputState>,
}

#[derive(Clone, Debug)]
pub enum SettingsModalAction {
    Close,
    SelectTab(SettingsTab),
    // Tab 1: Appearance
    SetDarkMode(bool),
    SetFontScale(UiFontScale),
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
    // Tab 2: Models & Providers
    pub default_model: &'a str,
    pub default_thinking: &'a str,
    pub custom_providers: &'a [CustomProviderItem],
    pub custom_form: CustomProviderFormProps<'a>,
    // Tab 3: Extensions & MCP
    pub extensions_mcp: &'a [ExtensionMcpItem],
    pub mcp_form: McpServerFormProps<'a>,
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
        SettingsTab::ExtensionsMcp,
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
        .bg(hsla(0.0, 0.0, 0.0, 0.58))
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
                .p(px(1.5))
                .rounded(radius_xl())
                .bg(lg_specular_border_bg(&palette))
                .shadow_xl()
                .flex()
                .flex_col()
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .rounded(px(16.5))
                        .bg(palette.lg_surface_elevated)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .flex_row()
                // Left Navigation Rail
                .child(
                    div()
                        .w(px(208.0))
                        .h_full()
                        .flex_shrink_0()
                        .rounded_tl(px(16.5))
                        .rounded_bl(px(16.5))
                        .bg(palette.lg_surface)
                        .border_r_1()
                        .border_color(palette.border_subtle)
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
                                        .px_2()
                                        .pt_1()
                                        .pb_2()
                                        .border_b_1()
                                        .border_color(palette.border_subtle)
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
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .children(tabs.into_iter().enumerate().map(|(idx, tab)| {
                                            let is_active = tab == props.active_tab;
                                            let on_tab = on_action.clone();
                                            div()
                                                .id(("settings-nav-tab", idx))
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .px_2p5()
                                                .py_2()
                                                .rounded(radius_md())
                                                .cursor_pointer()
                                                .when(is_active, |s| {
                                                    s.bg(palette.accent_soft)
                                                        .border_1()
                                                        .border_color(palette.accent)
                                                })
                                                .when(!is_active, |s| {
                                                    s.border_1()
                                                        .border_color(hsla(0.0, 0.0, 0.0, 0.0))
                                                        .hover(|h| h.bg(palette.hover_bg))
                                                })
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    on_tab(
                                                        this,
                                                        SettingsModalAction::SelectTab(tab),
                                                        window,
                                                        cx,
                                                    );
                                                }))
                                                .child(
                                                    div()
                                                        .w(px(6.0))
                                                        .h(px(6.0))
                                                        .rounded_full()
                                                        .bg(if is_active {
                                                            palette.accent
                                                        } else {
                                                            palette.text_muted
                                                        }),
                                                )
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
                                        })),
                                ),
                        ),
                )
                // Right Content Column
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        // Header
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_5()
                                .py_3p5()
                                .border_b_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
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
                                            s.bg(palette.hover_bg)
                                                .text_color(palette.text_primary)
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
                        // Scrollable Tab Body
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scrollbar()
                                .p_5()
                                .child(match props.active_tab {
                                    SettingsTab::Appearance => render_appearance_tab(
                                        &props,
                                        &palette,
                                        cx,
                                        on_action.clone(),
                                    )
                                    .into_any_element(),
                                    SettingsTab::ModelsProviders => render_models_providers_tab(
                                        &props,
                                        &palette,
                                        cx,
                                        on_action.clone(),
                                    )
                                    .into_any_element(),
                                    SettingsTab::ExtensionsMcp => render_extensions_mcp_tab(
                                        &props,
                                        &palette,
                                        cx,
                                        on_action.clone(),
                                    )
                                    .into_any_element(),
                                    SettingsTab::RuntimeProxy => render_runtime_proxy_tab(
                                        &props,
                                        &palette,
                                        cx,
                                        on_action.clone(),
                                    )
                                    .into_any_element(),
                                }),
                        )
                        // Footer
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_5()
                                .py_3()
                                .rounded_br(px(16.5))
                                .bg(palette.lg_surface)
                                .border_t_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child("修改即时生效"),
                                )
                                .child(
                                    div()
                                        .id("settings-done-btn")
                                        .px_3p5()
                                        .py_1()
                                        .rounded(radius_sm())
                                        .bg(palette.accent)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(gpui_kit::white())
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.9))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_close_done(
                                                this,
                                                SettingsModalAction::Close,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child("完成"),
                                ),
                        ),
                ),
                        ),
                ),
        )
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
            div()
                .flex()
                .items_center()
                .p_0p5()
                .rounded(radius_md())
                .bg(palette.code_bg)
                .border_1()
                .border_color(palette.border_subtle)
                .gap_0p5()
                .child(segmented_pill(
                    "settings-theme-dark",
                    "深色",
                    props.is_dark,
                    palette,
                    cx.listener(move |this, _, window, cx| {
                        on_dark(this, SettingsModalAction::SetDarkMode(true), window, cx);
                    }),
                ))
                .child(segmented_pill(
                    "settings-theme-light",
                    "浅色",
                    !props.is_dark,
                    palette,
                    cx.listener(move |this, _, window, cx| {
                        on_light(this, SettingsModalAction::SetDarkMode(false), window, cx);
                    }),
                )),
        ))
        // Font scale card
        .child(setting_row_card(
            "界面字号密度",
            "调整对话区、侧边栏与检查器的文字密度",
            palette,
            div()
                .flex()
                .items_center()
                .p_0p5()
                .rounded(radius_md())
                .bg(palette.code_bg)
                .border_1()
                .border_color(palette.border_subtle)
                .gap_0p5()
                .children(scales.into_iter().enumerate().map(|(idx, scale)| {
                    let on_scale = on_action.clone();
                    segmented_pill(
                        ("settings-font-scale", idx),
                        scale.label(),
                        props.font_scale == scale,
                        palette,
                        cx.listener(move |this, _, window, cx| {
                            on_scale(
                                this,
                                SettingsModalAction::SetFontScale(scale),
                                window,
                                cx,
                            );
                        }),
                    )
                })),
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
        .gap_5()
        // Default Model & Thinking selectors
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title("新会话默认配置", palette))
                .child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap_3()
                        .child(
                            div()
                                .p_3()
                                .rounded(radius_md())
                                .bg(palette.panel_bg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child("默认模型 (settings.json)"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(props.default_model.to_string()),
                                        ),
                                )
                                .child(
                                    Button::new("settings-default-model-btn")
                                        .ghost()
                                        .small()
                                        .label("切换")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_model(
                                                this,
                                                SettingsModalAction::CycleDefaultModel,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .p_3()
                                .rounded(radius_md())
                                .bg(palette.panel_bg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child("默认思考深度 (settings.json)"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(props.default_thinking.to_string()),
                                        ),
                                )
                                .child(
                                    Button::new("settings-default-thinking-btn")
                                        .ghost()
                                        .small()
                                        .label("切换")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_thinking(
                                                this,
                                                SettingsModalAction::CycleDefaultThinking,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        )
        // Custom Providers (models.json)
        .child(render_custom_providers_section(
            props,
            palette,
            cx,
            on_action,
        ))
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
    ];

    let on_toggle_reasoning = on_action.clone();
    let on_test = on_action.clone();
    let on_save = on_action.clone();
    let on_reset = on_action.clone();

    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(section_title(
            "第三方与自定义模型服务商 (models.json)",
            palette,
        ))
        // Existing custom providers list
        .when(!props.custom_providers.is_empty(), |this| {
            this.children(props.custom_providers.iter().enumerate().map(|(idx, cp)| {
                let edit_id = cp.id.clone();
                let del_id = cp.id.clone();
                let on_edit = on_action.clone();
                let on_del = on_action.clone();
                div()
                    .id(("custom-provider-item", idx))
                    .p_3()
                    .rounded(radius_md())
                    .bg(palette.panel_bg)
                    .border_1()
                    .border_color(palette.border_subtle)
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
                                            .child(cp.name.clone()),
                                    )
                                    .child(badge_pill(cp.protocol.label(), palette))
                                    .when(cp.reasoning, |row| {
                                        row.child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(radius_sm())
                                                .bg(palette.accent_soft)
                                                .text_xs()
                                                .text_color(palette.accent)
                                                .child("推理"),
                                        )
                                    })
                                    .when(cp.has_api_key, |row| {
                                        row.child(status_pill("已配置 Key", true, palette))
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .truncate()
                                    .child(format!(
                                        "{} · 模型: {} · 上下文: {}",
                                        cp.base_url, cp.model_ids, cp.context_window
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                Button::new(("custom-prov-edit", idx))
                                    .ghost()
                                    .small()
                                    .label("编辑")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_edit(
                                            this,
                                            SettingsModalAction::EditCustomProvider(
                                                edit_id.clone(),
                                            ),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new(("custom-prov-del", idx))
                                    .ghost()
                                    .small()
                                    .label("删除")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_del(
                                            this,
                                            SettingsModalAction::DeleteCustomProvider(
                                                del_id.clone(),
                                            ),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
            }))
        })
        // Add / Edit Custom Provider Form
        .child(
            div()
                .p_3p5()
                .rounded(radius_md())
                .bg(palette.panel_bg)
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
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(if is_editing {
                                    "编辑自定义服务商"
                                } else {
                                    "添加自定义服务商"
                                }),
                        )
                        .when_some(form.test_status, |row, (msg, ok)| {
                            row.child(status_pill(msg, ok, palette))
                        }),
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
                                    Button::new("custom-prov-fetch-models-btn")
                                        .ghost()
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
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .p_0p5()
                                .rounded(radius_md())
                                .bg(palette.code_bg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .gap_0p5()
                                .children(protocols.into_iter().enumerate().map(|(idx, proto)| {
                                    let on_proto = on_action.clone();
                                    segmented_pill(
                                        ("custom-proto", idx),
                                        proto.label(),
                                        form.protocol == proto,
                                        palette,
                                        cx.listener(move |this, _, window, cx| {
                                            on_proto(
                                                this,
                                                SettingsModalAction::SetCustomProtocol(proto),
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                })),
                        )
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
                            Button::new("custom-prov-test-btn")
                                .ghost()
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
                                .gap_2()
                                .when(is_editing, |row| {
                                    let on_cancel = on_reset.clone();
                                    row.child(
                                        Button::new("custom-prov-cancel-btn")
                                            .ghost()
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
                                    Button::new("custom-prov-save-btn")
                                        .primary()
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
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child(format!(
                            "发现 {} 个模型 · 点击加入或移除（已选 {}）",
                            models.len(),
                            selected.len()
                        )),
                )
                .child(
                    Button::new("custom-prov-fill-all-btn")
                        .ghost()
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
                    div()
                        .id(("discovered-model", idx))
                        .px_2p5()
                        .py_1()
                        .rounded(radius_sm())
                        .bg(if active {
                            palette.accent_soft
                        } else {
                            palette.code_bg
                        })
                        .border_1()
                        .border_color(if active {
                            palette.accent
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
                        .hover(|hover| hover.border_color(palette.accent))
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
// Tab 3: Extensions & MCP
// ============================================================================

fn render_extensions_mcp_tab<V: 'static>(
    props: &SettingsModalProps<'_>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SettingsModalAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_add_mcp = on_action.clone();

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(section_title("已发现的扩展、Skills 与 MCP 服务", palette))
        .when(props.extensions_mcp.is_empty(), |this| {
            this.child(
                div()
                    .p_4()
                    .rounded(radius_md())
                    .bg(palette.panel_bg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("尚未发现已安装的扩展、Skills 或 MCP 服务。"),
            )
        })
        .children(props.extensions_mcp.iter().enumerate().map(|(idx, item)| {
            let item_id = item.id.clone();
            let item_name = item.name.clone();
            let on_toggle = on_action.clone();
            let on_delete = on_action.clone();
            div()
                .id(("ext-mcp-item", idx))
                .p_3()
                .rounded(radius_md())
                .bg(palette.panel_bg)
                .border_1()
                .border_color(palette.border_subtle)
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
                        ),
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
                                Button::new(("mcp-server-del", idx))
                                    .ghost()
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
                                ("ext-mcp-toggle", idx),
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
                                if item.enabled { "已发现" } else { "已禁用" },
                                item.enabled,
                                palette,
                            ))
                        }),
                )
        }))
        // Quick Add MCP Server form
        .child(
            div()
                .mt_1()
                .p_3p5()
                .rounded(radius_md())
                .bg(palette.panel_bg)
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
                        .child(Icon::new(IconName::Plus).xsmall().text_color(palette.accent))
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
                                .child(Input::new(props.mcp_form.name_input).small()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(props.mcp_form.endpoint_input).small()),
                        )
                        .child(
                            Button::new("add-mcp-server-btn")
                                .primary()
                                .small()
                                .label("添加")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_add_mcp(
                                        this,
                                        SettingsModalAction::AddMcpServer,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                ),
        )
}

// ============================================================================
// Tab 4: Runtime & Proxy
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
                .when(props.proxy_enabled, |this| {
                    this.child(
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
                            .child(
                                Button::new("settings-proxy-save-btn")
                                    .primary()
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
                            ),
                    )
                }),
        )
        // Agent Runtime & ~/.pi/agent path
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
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child("pi CLI 与运行时状态"),
                        )
                        .child(status_pill(props.runtime_status, props.runtime_ok, palette)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(field_label("Agent 配置目录 (~/.pi/agent)", palette))
                        .child(
                            div()
                                .px_2p5()
                                .py_1p5()
                                .rounded(radius_sm())
                                .bg(palette.code_bg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .text_xs()
                                .text_color(palette.text_primary)
                                .truncate()
                                .child(props.agent_dir.to_string()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(
                            Button::new("settings-reload-config-btn")
                                .ghost()
                                .small()
                                .label("重新加载磁盘配置")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_reload(
                                        this,
                                        SettingsModalAction::ReloadConfig,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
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
        .px_1p5()
        .py_0p5()
        .rounded(radius_sm())
        .bg(palette.code_bg)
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
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(palette.code_bg)
        .border_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .bg(if ok { palette.success } else { palette.warning }),
        )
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
        .p_3p5()
        .rounded(radius_md())
        .bg(palette.panel_bg)
        .border_1()
        .border_color(palette.border_subtle)
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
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

fn segmented_pill(
    id: impl Into<ElementId>,
    label: &str,
    active: bool,
    palette: &PiPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py_1()
        .rounded(radius_sm())
        .bg(if active {
            palette.accent
        } else {
            hsla(0.0, 0.0, 0.0, 0.0)
        })
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active {
            hsla(0.0, 0.0, 1.0, 1.0)
        } else {
            palette.text_secondary
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label.to_string())
}

fn toggle_switch(
    id: impl Into<ElementId>,
    enabled: bool,
    palette: &PiPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(36.0))
        .h(px(20.0))
        .p(px(2.0))
        .rounded_full()
        .bg(if enabled {
            palette.accent
        } else {
            palette.border
        })
        .flex()
        .items_center()
        .justify_end()
        .when(!enabled, |s| s.justify_start())
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .w(px(16.0))
                .h(px(16.0))
                .rounded_full()
                .bg(hsla(0.0, 0.0, 1.0, 1.0)),
        )
}
