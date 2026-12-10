use gpui_kit::component::{
    input::{Input, InputState},
    scroll::ScrollableElement,
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::rpc::ThinkingLevel;

use super::glass::{glass_button, glass_search_field, GLASS_H_MD};
use super::theme::{lg_specular_border_bg, radius_md, radius_sm, radius_xl, PiPalette};

// ============================================================================
// Command Palette
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandSettingsTab {
    Appearance,
    ModelsProviders,
    DesktopPurge,
    Plugins,
    Skills,
    Mcp,
    RuntimeProxy,
}

#[derive(Clone, Debug)]
pub struct CommandPaletteSession {
    pub id: String,
    pub title: String,
    pub subtitle: String,
}

/// A project workspace (one session directory) that a new tab can be opened in.
#[derive(Clone, Debug)]
pub struct CommandPaletteWorkspace {
    pub cwd: String,
    pub name: String,
    pub subtitle: String,
}

/// A session entry that can be used as a conversation fork point.
#[derive(Clone, Debug)]
pub struct CommandPaletteForkPoint {
    pub entry_id: String,
    pub title: String,
    pub subtitle: String,
}

#[derive(Clone, Debug)]
pub enum CommandPaletteAction {
    Close,
    NewSession,
    OpenSession(String),
    ToggleTheme,
    ToggleInspector,
    ToggleSidebar,
    OpenSettings,
    OpenSettingsTab(CommandSettingsTab),
    /// Open a new tab rooted at the given project `cwd`.
    OpenWorkspace(String),
    /// Compact the active session's context window.
    CompactContext,
    /// Drop queued (not yet dispatched) steer/follow-up messages.
    ClearQueue,
    /// Export the active session as a standalone HTML file.
    ExportHtml,
    /// Copy the last assistant reply to the system clipboard.
    CopyLastAssistantText,
    /// Create a new session that continues from the active one (fork).
    NewBranchSession,
    /// Re-read Git status and the workspace file list.
    RefreshWorkspace,
    /// Restart the `pi --mode rpc` child process for the active tab.
    ReconnectRpc,
    /// Show the session branch tree in the inspector.
    OpenTreeTab,
    /// Fork the active session from a specific session entry.
    ForkFromEntry(String),
}

/// A fully rendered palette row. Static commands carry `&'static str` labels,
/// while workspaces and fork points are discovered at runtime, so rows always
/// own their strings.
#[derive(Clone, Debug)]
struct PaletteRow {
    title: String,
    desc: String,
    category: String,
    action: CommandPaletteAction,
}

impl From<PaletteCommandEntry> for PaletteRow {
    fn from(entry: PaletteCommandEntry) -> Self {
        Self {
            title: entry.title.to_string(),
            desc: entry.desc.to_string(),
            category: entry.category.to_string(),
            action: entry.action,
        }
    }
}

pub struct CommandPaletteProps<'a> {
    pub search_input: &'a Entity<InputState>,
    pub query: &'a str,
    pub is_dark: bool,
    pub inspector_open: bool,
    pub sidebar_open: bool,
    pub selected_index: usize,
    pub sessions: &'a [CommandPaletteSession],
    pub workspaces: &'a [CommandPaletteWorkspace],
    pub fork_points: &'a [CommandPaletteForkPoint],
}

struct PaletteCommandEntry {
    title: &'static str,
    desc: &'static str,
    category: &'static str,
    action: CommandPaletteAction,
}

fn static_commands(
    is_dark: bool,
    inspector_open: bool,
    sidebar_open: bool,
) -> Vec<PaletteCommandEntry> {
    let theme_label = if is_dark {
        "切换为浅色主题"
    } else {
        "切换为深色主题"
    };
    let inspector_label = if inspector_open {
        "隐藏右侧检查器"
    } else {
        "显示右侧检查器"
    };
    let sidebar_label = if sidebar_open {
        "隐藏左侧边栏"
    } else {
        "显示左侧边栏"
    };

    let mut commands = vec![
        PaletteCommandEntry {
            title: "新建会话",
            desc: "创建一个新的 Agent 会话",
            category: "会话",
            action: CommandPaletteAction::NewSession,
        },
        PaletteCommandEntry {
            title: theme_label,
            desc: "在深色与浅色外观之间切换",
            category: "主题",
            action: CommandPaletteAction::ToggleTheme,
        },
        PaletteCommandEntry {
            title: sidebar_label,
            desc: "展开或收起左侧项目与会话栏",
            category: "视图",
            action: CommandPaletteAction::ToggleSidebar,
        },
        PaletteCommandEntry {
            title: inspector_label,
            desc: "展开或收起右侧变更与文件面板",
            category: "视图",
            action: CommandPaletteAction::ToggleInspector,
        },
        PaletteCommandEntry {
            title: "打开设置",
            desc: "配置外观、模型服务商、扩展与代理",
            category: "偏好",
            action: CommandPaletteAction::OpenSettings,
        },
    ];
    commands.extend(session_ops_commands());
    commands
}

/// Session-level RPC capabilities that were previously unreachable from the UI.
fn session_ops_commands() -> Vec<PaletteCommandEntry> {
    vec![
        PaletteCommandEntry {
            title: "新建分支会话",
            desc: "以当前会话为父级继续一个分支",
            category: "会话",
            action: CommandPaletteAction::NewBranchSession,
        },
        PaletteCommandEntry {
            title: "压缩上下文",
            desc: "对当前会话执行上下文压缩 (compact)",
            category: "会话",
            action: CommandPaletteAction::CompactContext,
        },
        PaletteCommandEntry {
            title: "清空排队输入",
            desc: "丢弃尚未派发的转向 / 追问消息",
            category: "会话",
            action: CommandPaletteAction::ClearQueue,
        },
        PaletteCommandEntry {
            title: "复制最近回复",
            desc: "将最后一条助手消息复制到剪贴板",
            category: "会话",
            action: CommandPaletteAction::CopyLastAssistantText,
        },
        PaletteCommandEntry {
            title: "导出会话为 HTML",
            desc: "导出当前会话并显示生成的文件路径",
            category: "导出",
            action: CommandPaletteAction::ExportHtml,
        },
        PaletteCommandEntry {
            title: "会话分支树",
            desc: "在右侧检查器中查看并可跳转历史分支",
            category: "分支",
            action: CommandPaletteAction::OpenTreeTab,
        },
        PaletteCommandEntry {
            title: "刷新工作区与会话",
            desc: "重新读取 Git 变更、工作区文件与会话列表",
            category: "刷新",
            action: CommandPaletteAction::RefreshWorkspace,
        },
        PaletteCommandEntry {
            title: "重连 RPC",
            desc: "重启当前标签页的 pi --mode rpc 子进程",
            category: "运行时",
            action: CommandPaletteAction::ReconnectRpc,
        },
    ]
}

fn settings_tab_commands() -> Vec<PaletteCommandEntry> {
    vec![
        PaletteCommandEntry {
            title: "设置：外观",
            desc: "深浅色主题与界面字号密度",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::Appearance),
        },
        PaletteCommandEntry {
            title: "设置：模型与服务商",
            desc: "自定义模型服务商 (models.json) 与默认模型",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::ModelsProviders),
        },
        PaletteCommandEntry {
            title: "设置：人设",
            desc: "按模型选人设：新会话用哪个模型就套用哪份提示词",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::DesktopPurge),
        },
        PaletteCommandEntry {
            title: "设置：插件",
            desc: "Extensions、Agents 与 NPM 包",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::Plugins),
        },
        PaletteCommandEntry {
            title: "设置：技能 (Skills)",
            desc: "已安装的 Skills 技能包",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::Skills),
        },
        PaletteCommandEntry {
            title: "设置：MCP",
            desc: "MCP 工具服务（mcp.json）与添加服务",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::Mcp),
        },
        PaletteCommandEntry {
            title: "设置：运行时与代理",
            desc: "HTTP 代理、~/.pi/agent 目录与 CLI 状态",
            category: "设置",
            action: CommandPaletteAction::OpenSettingsTab(CommandSettingsTab::RuntimeProxy),
        },
    ]
}

fn matches_entry(entry: &PaletteCommandEntry, q: &str) -> bool {
    q.is_empty()
        || entry.title.to_ascii_lowercase().contains(q)
        || entry.desc.to_ascii_lowercase().contains(q)
        || entry.category.to_ascii_lowercase().contains(q)
}

fn workspace_matches(workspace: &CommandPaletteWorkspace, q: &str) -> bool {
    q.is_empty()
        || workspace.name.to_ascii_lowercase().contains(q)
        || workspace.subtitle.to_ascii_lowercase().contains(q)
        || workspace.cwd.to_ascii_lowercase().contains(q)
}

fn fork_point_matches(point: &CommandPaletteForkPoint, q: &str) -> bool {
    q.is_empty()
        || point.title.to_ascii_lowercase().contains(q)
        || point.subtitle.to_ascii_lowercase().contains(q)
}

/// Ordered palette sections: commands, settings tabs, workspaces, fork points,
/// and the matching sessions (which keep their richer render shape).
type PaletteSections<'a> = (
    Vec<PaletteRow>,
    Vec<PaletteRow>,
    Vec<PaletteRow>,
    Vec<PaletteRow>,
    Vec<&'a CommandPaletteSession>,
);

/// Builds the palette rows in render order so `Up`/`Down`/`Enter` navigation and
/// the visible list can never drift apart.
fn palette_rows<'a>(
    q: &str,
    is_dark: bool,
    inspector_open: bool,
    sidebar_open: bool,
    sessions: &'a [CommandPaletteSession],
    workspaces: &'a [CommandPaletteWorkspace],
    fork_points: &'a [CommandPaletteForkPoint],
) -> PaletteSections<'a> {
    let commands: Vec<PaletteRow> = static_commands(is_dark, inspector_open, sidebar_open)
        .into_iter()
        .filter(|c| matches_entry(c, q))
        .map(PaletteRow::from)
        .collect();

    let settings: Vec<PaletteRow> = settings_tab_commands()
        .into_iter()
        .filter(|c| matches_entry(c, q))
        .map(PaletteRow::from)
        .collect();

    let workspaces: Vec<PaletteRow> = workspaces
        .iter()
        .filter(|w| workspace_matches(w, q))
        .take(8)
        .map(|w| PaletteRow {
            title: format!("切换到工作区：{}", w.name),
            desc: w.subtitle.clone(),
            category: "工作区".to_string(),
            action: CommandPaletteAction::OpenWorkspace(w.cwd.clone()),
        })
        .collect();

    let forks: Vec<PaletteRow> = fork_points
        .iter()
        .filter(|f| fork_point_matches(f, q))
        .take(8)
        .map(|f| PaletteRow {
            title: format!("从这里分叉：{}", f.title),
            desc: f.subtitle.clone(),
            category: "分支".to_string(),
            action: CommandPaletteAction::ForkFromEntry(f.entry_id.clone()),
        })
        .collect();

    let sessions: Vec<&CommandPaletteSession> = sessions
        .iter()
        .filter(|s| {
            q.is_empty()
                || s.title.to_ascii_lowercase().contains(q)
                || s.subtitle.to_ascii_lowercase().contains(q)
        })
        .take(8)
        .collect();

    (commands, settings, workspaces, forks, sessions)
}

/// Returns the ordered list of actions currently visible in the Command Palette,
/// matching the exact render order so keyboard navigation stays in sync.
pub fn command_palette_filtered_items(
    query: &str,
    is_dark: bool,
    inspector_open: bool,
    sidebar_open: bool,
    sessions: &[CommandPaletteSession],
    workspaces: &[CommandPaletteWorkspace],
    fork_points: &[CommandPaletteForkPoint],
) -> Vec<CommandPaletteAction> {
    let q = query.trim().to_ascii_lowercase();
    let (commands, settings, workspaces, forks, sessions) = palette_rows(
        &q,
        is_dark,
        inspector_open,
        sidebar_open,
        sessions,
        workspaces,
        fork_points,
    );

    let mut actions = Vec::new();
    actions.extend(commands.into_iter().map(|row| row.action));
    actions.extend(settings.into_iter().map(|row| row.action));
    actions.extend(workspaces.into_iter().map(|row| row.action));
    actions.extend(forks.into_iter().map(|row| row.action));
    actions.extend(
        sessions
            .into_iter()
            .map(|s| CommandPaletteAction::OpenSession(s.id.clone())),
    );
    actions
}

pub fn render_command_palette<V: 'static>(
    props: CommandPaletteProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, CommandPaletteAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let q = props.query.trim().to_ascii_lowercase();

    let (filtered_commands, filtered_settings, filtered_workspaces, filtered_forks, filtered_sessions) =
        palette_rows(
            &q,
            props.is_dark,
            props.inspector_open,
            props.sidebar_open,
            props.sessions,
            props.workspaces,
            props.fork_points,
        );

    let total_items = filtered_commands.len()
        + filtered_settings.len()
        + filtered_workspaces.len()
        + filtered_forks.len()
        + filtered_sessions.len();
    let active_idx = if total_items == 0 {
        0
    } else {
        props.selected_index.min(total_items - 1)
    };

    let cmd_offset = 0;
    let settings_offset = filtered_commands.len();
    let workspace_offset = settings_offset + filtered_settings.len();
    let fork_offset = workspace_offset + filtered_workspaces.len();
    let session_offset = fork_offset + filtered_forks.len();

    let on_close_backdrop = on_action.clone();
    let on_close_esc = on_action.clone();

    div()
        .id("command-palette-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_start()
        .justify_center()
        .pt_20()
        .bg(hsla(0.0, 0.0, 0.0, 0.55))
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            on_close_backdrop(this, CommandPaletteAction::Close, window, cx);
        }))
        .child(
            div()
                .id("command-palette-card")
                .occlude()
                .w(px(580.0))
                .max_w(px(640.0))
                .p(px(1.5))
                .rounded(radius_xl())
                .bg(lg_specular_border_bg(&palette))
                .shadow_xl()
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
                        .w_full()
                        .rounded(px(16.5))
                        .bg(palette.lg_surface_elevated)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        // Search bar
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px_4()
                                .py_2p5()
                                .border_b_1()
                                .border_color(palette.border_subtle)
                                .child({
                                    let input = props.search_input.clone();
                                    glass_search_field(
                                        "command-palette-search",
                                        &palette,
                                        !props.query.is_empty(),
                                        div().flex_1().min_w_0().child(
                                            Input::new(props.search_input).appearance(false),
                                        ),
                                        move |_, window, cx| {
                                            input.update(cx, |state, cx| {
                                                state.set_value("", window, cx);
                                            });
                                        },
                                    )
                                    .height(GLASS_H_MD)
                                    .w_full()
                                })
                                .child(
                                    div()
                                        .id("cmd-palette-esc")
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(radius_sm())
                                        .bg(palette.lg_pill)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(palette.text_primary))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_close_esc(this, CommandPaletteAction::Close, window, cx);
                                        }))
                                        .child("关闭"),
                                ),
                        )
                        // Results list
                        .child(
                            div()
                                .max_h(px(380.0))
                                .overflow_y_scrollbar()
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .when(!filtered_commands.is_empty(), |this| {
                                    this.child(section_header("命令", &palette))
                                        .children(filtered_commands.into_iter().enumerate().map(
                                            |(idx, entry)| {
                                                let is_selected =
                                                    total_items > 0 && (cmd_offset + idx) == active_idx;
                                                render_palette_row(
                                                    ("palette-cmd", idx),
                                                    entry,
                                                    is_selected,
                                                    &palette,
                                                    cx,
                                                    on_action.clone(),
                                                )
                                            },
                                        ))
                                })
                                .when(!filtered_settings.is_empty(), |this| {
                                    this.child(section_header("设置页签", &palette))
                                        .children(filtered_settings.into_iter().enumerate().map(
                                            |(idx, entry)| {
                                                let is_selected =
                                                    total_items > 0 && (settings_offset + idx) == active_idx;
                                                render_palette_row(
                                                    ("palette-settings", idx),
                                                    entry,
                                                    is_selected,
                                                    &palette,
                                                    cx,
                                                    on_action.clone(),
                                                )
                                            },
                                        ))
                                })
                                .when(!filtered_workspaces.is_empty(), |this| {
                                    this.child(section_header("工作区", &palette))
                                        .children(filtered_workspaces.into_iter().enumerate().map(
                                            |(idx, entry)| {
                                                let is_selected =
                                                    total_items > 0 && (workspace_offset + idx) == active_idx;
                                                render_palette_row(
                                                    ("palette-workspace", idx),
                                                    entry,
                                                    is_selected,
                                                    &palette,
                                                    cx,
                                                    on_action.clone(),
                                                )
                                            },
                                        ))
                                })
                                .when(!filtered_forks.is_empty(), |this| {
                                    this.child(section_header("分支点", &palette))
                                        .children(filtered_forks.into_iter().enumerate().map(
                                            |(idx, entry)| {
                                                let is_selected =
                                                    total_items > 0 && (fork_offset + idx) == active_idx;
                                                render_palette_row(
                                                    ("palette-fork", idx),
                                                    entry,
                                                    is_selected,
                                                    &palette,
                                                    cx,
                                                    on_action.clone(),
                                                )
                                            },
                                        ))
                                })
                                .when(!filtered_sessions.is_empty(), |this| {
                                    this.child(section_header("历史会话", &palette))
                                        .children(filtered_sessions.into_iter().enumerate().map(
                                            |(idx, sess)| {
                                                let is_selected =
                                                    total_items > 0 && (session_offset + idx) == active_idx;
                                                let sess_id = sess.id.clone();
                                                let on_pick = on_action.clone();
                                                div()
                                                    .id(("palette-sess", idx))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_3()
                                                    .px_2p5()
                                                    .py_2()
                                                    .rounded(radius_md())
                                                    .cursor_pointer()
                                                    .when(is_selected, |s| {
                                                        s.bg(palette.accent_soft)
                                                            .border_1()
                                                            .border_color(palette.accent)
                                                    })
                                                    .when(!is_selected, |s| {
                                                        s.border_1()
                                                            .border_color(hsla(0.0, 0.0, 0.0, 0.0))
                                                            .hover(|h| h.bg(palette.hover_bg))
                                                    })
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        on_pick(
                                                            this,
                                                            CommandPaletteAction::OpenSession(
                                                                sess_id.clone(),
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(if is_selected {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .text_color(palette.text_primary)
                                                            .truncate()
                                                            .child(sess.title.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.text_muted)
                                                            .flex_shrink_0()
                                                            .child(sess.subtitle.clone()),
                                                    )
                                            },
                                        ))
                                })
                                .when(total_items == 0, |this| {
                                    this.child(
                                        div()
                                            .py_8()
                                            .text_center()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child("没有匹配的命令、设置、工作区、分支或会话"),
                                    )
                                }),
                        )
                        // Footer
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .py_2()
                                .rounded_b(px(16.5))
                                .bg(palette.lg_surface)
                                .border_t_1()
                                .border_color(palette.border_subtle)
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("点击任意项执行")
                                .child("命令与会话启动器"),
                        ),
                ),
        )
}

fn section_header(label: &str, palette: &PiPalette) -> impl IntoElement {
    div()
        .px_2()
        .pt_1p5()
        .pb_0p5()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette.text_muted)
        .child(label.to_string())
}

fn render_palette_row<V: 'static>(
    id: (&'static str, usize),
    entry: PaletteRow,
    is_selected: bool,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, CommandPaletteAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let action = entry.action;
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .px_2p5()
        .py_2()
        .rounded(radius_md())
        .cursor_pointer()
        .when(is_selected, |s| {
            s.bg(palette.accent_soft)
                .border_1()
                .border_color(palette.accent)
        })
        .when(!is_selected, |s| {
            s.border_1()
                .border_color(hsla(0.0, 0.0, 0.0, 0.0))
                .hover(|h| h.bg(palette.hover_bg))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            on_action(this, action.clone(), window, cx);
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_weight(if is_selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(palette.text_primary)
                        .child(entry.title.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .truncate()
                        .child(entry.desc.to_string()),
                ),
        )
        .child(
            div()
                .px_2()
                .py_0p5()
                .rounded(radius_sm())
                .bg(palette.panel_bg)
                .border_1()
                .border_color(palette.border_subtle)
                .text_xs()
                .text_color(if is_selected {
                    palette.accent
                } else {
                    palette.text_secondary
                })
                .child(entry.category.to_string()),
        )
}

// ============================================================================
// Model Picker Popover
// ============================================================================

#[derive(Clone, Debug)]
pub struct ModelPickerItem {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub context_window: Option<u64>,
    pub supports_thinking: bool,
}

#[derive(Clone, Debug)]
pub enum ModelPickerAction {
    Close,
    SelectModel { provider: String, model_id: String },
    OpenThirdPartySetup,
}

pub struct ModelPickerProps<'a> {
    pub search_input: &'a Entity<InputState>,
    pub query: &'a str,
    pub models: &'a [ModelPickerItem],
    pub active_provider: &'a str,
    pub active_model_id: &'a str,
}

pub fn render_model_picker_popover<V: 'static>(
    props: ModelPickerProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ModelPickerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let q = props.query.trim().to_ascii_lowercase();

    let matches_query = |m: &&ModelPickerItem| {
        q.is_empty()
            || m.id.to_ascii_lowercase().contains(&q)
            || m.name.to_ascii_lowercase().contains(&q)
            || m.provider.to_ascii_lowercase().contains(&q)
    };

    let configured_models: Vec<&ModelPickerItem> = props
        .models
        .iter()
        .filter(matches_query)
        .collect();

    let no_results = configured_models.is_empty();

    let on_close_backdrop = on_action.clone();
    let on_close_esc = on_action.clone();
    let on_add_third_party = on_action.clone();

    div()
        .id("model-picker-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_end()
        .justify_center()
        .pb_24()
        .bg(hsla(0.0, 0.0, 0.0, 0.30))
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            on_close_backdrop(this, ModelPickerAction::Close, window, cx);
        }))
        .child(
            div()
                .id("model-picker-popover")
                .occlude()
                .w(px(460.0))
                .max_w(px(520.0))
                .p(px(1.5))
                .rounded(radius_xl())
                .bg(lg_specular_border_bg(&palette))
                .shadow_xl()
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
                        .w_full()
                        .rounded(px(16.5))
                        .bg(palette.lg_surface_elevated)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        // Search header
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_3p5()
                                .py_2p5()
                                .border_b_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    Icon::new(IconName::Search)
                                        .xsmall()
                                        .text_color(palette.accent),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(props.search_input).appearance(false)),
                                )
                                .child(
                                    div()
                                        .id("model-picker-esc")
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(radius_sm())
                                        .bg(palette.lg_pill)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(palette.text_primary))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_close_esc(this, ModelPickerAction::Close, window, cx);
                                        }))
                                        .child("×"),
                                ),
                        )
                        // Grouped model list
                        .child(
                            div()
                                .max_h(px(340.0))
                                .overflow_y_scrollbar()
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .when(!configured_models.is_empty(), |this| {
                                    this.child(section_header("已配置模型 (models.json)", &palette))
                                        .children(configured_models.into_iter().enumerate().map(
                                            |(idx, m)| {
                                                let is_active = m.provider == props.active_provider
                                                    && m.id == props.active_model_id;
                                                render_model_row(
                                                    ("model-configured", idx),
                                                    m,
                                                    is_active,
                                                    &palette,
                                                    cx,
                                                    on_action.clone(),
                                                )
                                            },
                                        ))
                                })
                                .when(no_results, |this| {
                                    this.child(
                                        div()
                                            .py_6()
                                            .text_center()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child("未找到匹配的模型"),
                                    )
                                }),
                        )
                        // Footer action
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3p5()
                                .py_2p5()
                                .rounded_b(px(16.5))
                                .bg(palette.lg_surface)
                                .border_t_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    glass_button("model-picker-add-3p", &palette, cx)
                                        .small()
                                        .icon(IconName::Plus)
                                        .label("配置 / 添加第三方模型")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_add_third_party(
                                                this,
                                                ModelPickerAction::OpenThirdPartySetup,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child(format!("{} 个可用", props.models.len())),
                                ),
                        ),
                ),
        )
}

fn render_model_row<V: 'static>(
    id: (&'static str, usize),
    model: &ModelPickerItem,
    is_active: bool,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ModelPickerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let provider = model.provider.clone();
    let model_id = model.id.clone();
    let ctx_label = model.context_window.map(format_context_window);

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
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
            on_action(
                this,
                ModelPickerAction::SelectModel {
                    provider: provider.clone(),
                    model_id: model_id.clone(),
                },
                window,
                cx,
            );
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(radius_sm())
                        .bg(palette.panel_bg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .flex_shrink_0()
                        .child(model.provider.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(palette.text_primary)
                                .truncate()
                                .child(model.id.clone()),
                        )
                        .when(!model.name.is_empty() && model.name != model.id, |s| {
                            s.child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .truncate()
                                    .child(model.name.clone()),
                            )
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .when_some(ctx_label, |this, label| {
                    this.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(radius_sm())
                            .bg(palette.panel_bg)
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(label),
                    )
                })
                .when(model.supports_thinking, |this| {
                    this.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(radius_sm())
                            .bg(palette.accent_soft)
                            .text_xs()
                            .text_color(palette.accent)
                            .child("Thinking"),
                    )
                })
                .when(is_active, |this| {
                    this.child(
                        Icon::new(IconName::Check)
                            .xsmall()
                            .text_color(palette.accent),
                    )
                }),
        )
}

fn format_context_window(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        let m = tokens as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 {
            format!("{}M", m.round() as u64)
        } else {
            format!("{:.1}M", m)
        }
    } else if tokens >= 1_000 {
        format!("{}k", tokens / 1_000)
    } else {
        format!("{}", tokens)
    }
}

// ============================================================================
// Thinking Picker Popover
// ============================================================================

#[derive(Clone, Debug)]
pub enum ThinkingPickerAction {
    Close,
    SelectLevel(ThinkingLevel),
}

pub struct ThinkingPickerProps {
    pub active_level: ThinkingLevel,
}

pub fn render_thinking_picker_popover<V: 'static>(
    props: ThinkingPickerProps,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ThinkingPickerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let on_close_backdrop = on_action.clone();
    let on_close_esc = on_action.clone();

    let levels: &[(ThinkingLevel, &str, &str)] = &[
        (
            ThinkingLevel::Off,
            "关闭 (Off)",
            "直接回复，不进行额外思考",
        ),
        (
            ThinkingLevel::Minimal,
            "极简 (Minimal)",
            "极短的快速校验后回复",
        ),
        (
            ThinkingLevel::Low,
            "低 (Low)",
            "轻量推理，适合简单任务",
        ),
        (
            ThinkingLevel::Medium,
            "中 (Medium)",
            "平衡推理深度与响应速度",
        ),
        (
            ThinkingLevel::High,
            "高 (High)",
            "深度多步分析，适合复杂任务",
        ),
        (
            ThinkingLevel::Xhigh,
            "极高 (Xhigh)",
            "深度架构设计与疑难排查推理",
        ),
        (
            ThinkingLevel::Max,
            "最大 (Max)",
            "最大推理预算，用于极复杂任务",
        ),
    ];

    div()
        .id("thinking-picker-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_end()
        .justify_center()
        .pb_24()
        .bg(hsla(0.0, 0.0, 0.0, 0.30))
        .on_scroll(|_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            on_close_backdrop(this, ThinkingPickerAction::Close, window, cx);
        }))
        .child(
            div()
                .id("thinking-picker-popover")
                .occlude()
                .w(px(360.0))
                .p(px(1.5))
                .rounded(radius_xl())
                .bg(lg_specular_border_bg(&palette))
                .shadow_xl()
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
                        .w_full()
                        .rounded(px(16.5))
                        .bg(palette.lg_surface_elevated)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        // Header
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3p5()
                                .py_2p5()
                                .border_b_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child("思考深度"),
                                )
                                .child(
                                    div()
                                        .id("thinking-picker-esc")
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(radius_sm())
                                        .bg(palette.lg_pill)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(palette.text_primary))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            on_close_esc(this, ThinkingPickerAction::Close, window, cx);
                                        }))
                                        .child("×"),
                                ),
                        )
                        // Levels list
                        .child(
                            div()
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(levels.iter().enumerate().map(|(idx, (level, title, desc))| {
                                    let level = *level;
                                    let is_active = level == props.active_level;
                                    let on_pick = on_action.clone();
                                    div()
                                        .id(("thinking-level", idx))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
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
                                            on_pick(
                                                this,
                                                ThinkingPickerAction::SelectLevel(level),
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(if is_active {
                                                            palette.accent
                                                        } else {
                                                            palette.text_primary
                                                        })
                                                        .child((*title).to_string()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(palette.text_muted)
                                                        .child((*desc).to_string()),
                                                ),
                                        )
                                        .when(is_active, |this| {
                                            this.child(
                                                Icon::new(IconName::Check)
                                                    .xsmall()
                                                    .text_color(palette.accent),
                                            )
                                        })
                                })),
                        ),
                ),
        )
}
