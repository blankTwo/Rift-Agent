use std::collections::HashSet;

use gpui_kit::component::{
    input::{Input, InputState},
    scroll::ScrollableElement,
    spinner::Spinner,
    Icon, IconName, Sizable, Size,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{glass_button, glass_emphasis, glass_search_field, GLASS_GAP};
use super::theme::{radius_sm, PiPalette};

/// Room for the per-session marker. Wide enough for the spinner the streaming
/// row shows, so a turn starting does not shift the title beside it.
const SESSION_INDICATOR_PX: f32 = 12.0;

/// A single session entry displayed under a project group.
#[derive(Clone, Debug)]
pub struct SidebarSessionItem {
    pub path: String,
    #[allow(dead_code)]
    pub id: String,
    pub title: String,
    pub updated_label: String,
    pub is_active: bool,
    pub is_streaming: bool,
}

/// Project-grouped collapsible session list.
#[derive(Clone, Debug)]
pub struct SidebarProjectGroup {
    /// Stable, unique collapse key (e.g. `encoded_dir` or non-empty `cwd`).
    pub key: String,
    pub cwd: String,
    pub name: String,
    pub sessions: Vec<SidebarSessionItem>,
}

/// Actions emitted by the left sidebar.
#[derive(Clone, Debug)]
pub enum SidebarAction {
    NewSession,
    /// Open a draft whose cwd is this project folder, not the active tab.
    NewSessionIn {
        cwd: String,
    },
    ToggleProject(String),
    ToggleAllProjects,
    OpenSession {
        path: String,
        cwd: String,
    },
    OpenSettings,
    /// Pick a folder and work in it. The client otherwise only ever knew the
    /// directory it was launched from.
    OpenProject,
    RefreshSessions,
    ClearSearch,
    /// Restart the RPC child process for the active tab (manual recovery).
    ReconnectRpc,
}

pub struct SidebarViewProps<'a> {
    pub search_input: &'a Entity<InputState>,
    pub groups: &'a [SidebarProjectGroup],
    pub collapsed_projects: &'a HashSet<String>,
    pub search_query: &'a str,
    pub agent_dir_label: &'a str,
    pub rpc_connected: bool,
    pub width: f32,
}

pub fn render_sidebar<V: 'static>(
    props: SidebarViewProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, SidebarAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let query_trimmed = props.search_query.trim();
    let query_lower = query_trimmed.to_lowercase();
    let is_searching = !query_lower.is_empty();

    let mut matching_count: usize = 0;
    for group in props.groups {
        matching_count += group
            .sessions
            .iter()
            .filter(|s| {
                !is_searching
                    || s.title.to_lowercase().contains(&query_lower)
                    || group.name.to_lowercase().contains(&query_lower)
            })
            .count();
    }

    let on_new = on_action.clone();
    let on_open_project = on_action.clone();
    let on_toggle_all = on_action.clone();
    let on_refresh = on_action.clone();
    let on_settings = on_action.clone();
    let on_clear = on_action.clone();
    let on_reconnect = on_action.clone();

    div()
        .relative()
        .flex()
        .flex_col()
        .w(px(props.width))
        .h_full()
        .flex_shrink_0()
        .bg(palette.sidebar_bg)
        .border_r_1()
        .border_color(palette.border)
        // Top: Primary New Session CTA + Collapse/Expand All + Refresh + Search field
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .border_b_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(GLASS_GAP))
                        .child(
                            glass_emphasis("sidebar-new-session-btn", &palette, cx)
                                .small()
                                .w_full()
                                .icon(IconName::Plus)
                                .label("新建会话")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_new(this, SidebarAction::NewSession, window, cx);
                                })),
                        )
                        .child(
                            glass_button("sidebar-open-project", &palette, cx)
                                .small()
                                .icon(IconName::FolderOpen)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_open_project(this, SidebarAction::OpenProject, window, cx);
                                })),
                        )
                        .child(
                            glass_button("sidebar-toggle-all", &palette, cx)
                                .small()
                                .icon(IconName::ChevronsUpDown)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_toggle_all(
                                        this,
                                        SidebarAction::ToggleAllProjects,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            glass_button("sidebar-refresh", &palette, cx)
                                .small()
                                .icon(IconName::RefreshCw)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_refresh(this, SidebarAction::RefreshSessions, window, cx);
                                })),
                        ),
                )
                .child(
                    glass_search_field(
                        "sidebar-search",
                        &palette,
                        is_searching,
                        Input::new(props.search_input).appearance(false),
                        cx.listener(move |this, _, window, cx| {
                            on_clear(this, SidebarAction::ClearSearch, window, cx);
                        }),
                    )
                    .w_full(),
                )
                .when(is_searching, |this| {
                    this.child(
                        div()
                            .px_1()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(format!("找到 {} 个匹配会话", matching_count)),
                    )
                }),
        )
        // Middle: Project-grouped collapsible session list
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .when(props.groups.is_empty(), |this| {
                    this.child(
                        div()
                            .px_3()
                            .py_6()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("~/.pi/agent/sessions 中暂无历史会话"),
                    )
                })
                .when(
                    !props.groups.is_empty() && is_searching && matching_count == 0,
                    |this| {
                        this.child(
                            div()
                                .px_3()
                                .py_6()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child(format!("没有匹配的会话 \"{}\"", query_trimmed)),
                        )
                    },
                )
                .children(
                    props
                        .groups
                        .iter()
                        .enumerate()
                        .filter_map(|(g_idx, group)| {
                            let filtered: Vec<&SidebarSessionItem> = group
                                .sessions
                                .iter()
                                .filter(|s| {
                                    !is_searching
                                        || s.title.to_lowercase().contains(&query_lower)
                                        || group.name.to_lowercase().contains(&query_lower)
                                })
                                .collect();

                            if filtered.is_empty() && is_searching {
                                return None;
                            }

                            let is_collapsed =
                                props.collapsed_projects.contains(&group.key) && !is_searching;
                            let key_toggle = group.key.clone();
                            let folder_cwd = group.cwd.clone();
                            let on_toggle = on_action.clone();
                            let on_new_in = on_action.clone();
                            let row_group: SharedString =
                                format!("proj-row-{}", g_idx).into();

                            Some(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .id(("proj-group", g_idx))
                                            .group(row_group.clone())
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px_2()
                                            .py_1()
                                            .rounded(radius_sm())
                                            .cursor_pointer()
                                            .hover(|s| s.bg(palette.hover_bg))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_toggle(
                                                    this,
                                                    SidebarAction::ToggleProject(
                                                        key_toggle.clone(),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .min_w_0()
                                                    .child(
                                                        div().text_color(palette.text_muted).child(
                                                            Icon::new(if is_collapsed {
                                                                IconName::ChevronRight
                                                            } else {
                                                                IconName::ChevronDown
                                                            })
                                                            .size(px(12.0)),
                                                        ),
                                                    )
                                                    .child(
                                                        div().text_color(palette.text_muted).child(
                                                            Icon::new(if is_collapsed {
                                                                IconName::FolderClosed
                                                            } else {
                                                                IconName::FolderOpen
                                                            })
                                                            .size(px(13.0)),
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(palette.text_secondary)
                                                            .truncate()
                                                            .child(group.name.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .id(("proj-new-session", g_idx))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .flex_shrink_0()
                                                            .w(px(16.0))
                                                            .h(px(16.0))
                                                            .rounded(radius_sm())
                                                            .text_color(palette.text_muted)
                                                            .cursor_pointer()
                                                            .opacity(0.0)
                                                            .group_hover(
                                                                row_group,
                                                                |s| s.opacity(1.0),
                                                            )
                                                            .hover(|s| {
                                                                s.bg(palette.hover_bg)
                                                                    .text_color(
                                                                        palette.text_primary,
                                                                    )
                                                                    .opacity(1.0)
                                                            })
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                |_, _, cx| {
                                                                    cx.stop_propagation();
                                                                },
                                                            )
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    cx.stop_propagation();
                                                                    on_new_in(
                                                                        this,
                                                                        SidebarAction::NewSessionIn {
                                                                            cwd: folder_cwd
                                                                                .clone(),
                                                                        },
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(
                                                                Icon::new(IconName::Plus)
                                                                    .size(px(12.0)),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded(radius_sm())
                                                            .bg(palette.pill_bg)
                                                            .text_xs()
                                                            .text_color(palette.text_muted)
                                                            .child(format!("{}", filtered.len())),
                                                    ),
                                            ),
                                    )
                                    .when(!is_collapsed && filtered.is_empty(), |this| {
                                        // A workspace with no sessions is still a
                                        // workspace: saying so is better than an
                                        // expanded group that shows nothing.
                                        this.child(
                                            div()
                                                .ml_2()
                                                .px_2p5()
                                                .py_1()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child("尚无会话"),
                                        )
                                    })
                                    .when(!is_collapsed, |this| {
                                        this.children(filtered.into_iter().enumerate().map(
                                            |(s_idx, session)| {
                                                let path = session.path.clone();
                                                let cwd = group.cwd.clone();
                                                let on_open = on_action.clone();

                                                let bg = if session.is_active {
                                                    palette.selected_bg
                                                } else {
                                                    gpui_kit::transparent_black()
                                                };
                                                let title_color = if session.is_active {
                                                    palette.text_primary
                                                } else {
                                                    palette.text_secondary
                                                };

                                                div()
                                                    .id(("session-item", g_idx * 1000 + s_idx))
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .ml_2()
                                                    .px_2p5()
                                                    .py_1p5()
                                                    .rounded(radius_sm())
                                                    .bg(bg)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        if session.is_active {
                                                            s.bg(palette.selected_bg)
                                                        } else {
                                                            s.bg(palette.hover_bg)
                                                        }
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            on_open(
                                                                this,
                                                                SidebarAction::OpenSession {
                                                                    path: path.clone(),
                                                                    cwd: cwd.clone(),
                                                                },
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(
                                                        // A slot rather than the dot itself: the
                                                        // spinner needs room a 6px dot does not
                                                        // take, and the row must not jump when a
                                                        // turn starts.
                                                        div()
                                                            .w(px(SESSION_INDICATOR_PX))
                                                            .h(px(SESSION_INDICATOR_PX))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .flex_shrink_0()
                                                            .child(if session.is_streaming {
                                                                // A still green dot read as
                                                                // "this row has a status"; a turn
                                                                // in flight needs motion, or the
                                                                // sidebar looks idle while the
                                                                // model is working.
                                                                Spinner::new()
                                                                    .with_size(Size::Size(px(
                                                                        SESSION_INDICATOR_PX
                                                                            - 1.0,
                                                                    )))
                                                                    .color(palette.streaming_green)
                                                                    .into_any_element()
                                                            } else {
                                                                div()
                                                                    .w(px(6.0))
                                                                    .h(px(6.0))
                                                                    .rounded_full()
                                                                    .bg(if session.is_active {
                                                                        palette.accent
                                                                    } else {
                                                                        palette.border_strong
                                                                    })
                                                                    .into_any_element()
                                                            }),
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
                                                                    .font_weight(
                                                                        if session.is_active {
                                                                            FontWeight::MEDIUM
                                                                        } else {
                                                                            FontWeight::NORMAL
                                                                        },
                                                                    )
                                                                    .text_color(title_color)
                                                                    .truncate()
                                                                    .child(session.title.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(palette.text_muted)
                                                                    .child(
                                                                        session
                                                                            .updated_label
                                                                            .clone(),
                                                                    ),
                                                            ),
                                                    )
                                            },
                                        ))
                                    }),
                            )
                        }),
                ),
        )
        // Bottom docked footer: ~/.pi/agent RPC status + Settings trigger
        .child(
            div()
                .px_2p5()
                .py_2()
                .border_t_1()
                .border_color(palette.border_subtle)
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .id("sidebar-rpc-status")
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .px_2()
                        .py_1()
                        .rounded(radius_sm())
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.hover_bg))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_reconnect(this, SidebarAction::ReconnectRpc, window, cx);
                        }))
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(if props.rpc_connected {
                                    palette.streaming_green
                                } else {
                                    palette.warning
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .truncate()
                                .child(props.agent_dir_label.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if props.rpc_connected {
                                    palette.text_muted
                                } else {
                                    palette.warning
                                })
                                .flex_shrink_0()
                                .child(if props.rpc_connected {
                                    "重连"
                                } else {
                                    "重连 RPC"
                                }),
                        ),
                )
                .child(
                    div()
                        .id("sidebar-settings-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(radius_sm())
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_settings(this, SidebarAction::OpenSettings, window, cx);
                        }))
                        .child(Icon::new(IconName::Settings).xsmall()),
                ),
        )
}
