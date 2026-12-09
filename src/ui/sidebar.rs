use std::collections::HashSet;

use gpui_kit::component::{
    input::{Input, InputState},
    scroll::ScrollableElement,
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::theme::{radius_lg, radius_md, PiPalette};

/// A single session entry displayed under a project group.
#[derive(Clone, Debug)]
pub struct SidebarSessionItem {
    pub path: String,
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
    ToggleProject(String),
    ToggleAllProjects,
    OpenSession { path: String, cwd: String },
    OpenSettings,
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
        .bg(palette.lg_surface)
        .border_r_1()
        .border_color(palette.border)
        // Subtle 1px top specular highlight
        .child(
            div()
                .w_full()
                .h(px(1.0))
                .flex_shrink_0()
                .bg(palette.lg_specular_top)
                .opacity(if palette.is_dark { 0.4 } else { 0.8 }),
        )
        // Top: Primary Liquid Glass New Session pill + Collapse/Expand All + Refresh + Search pill
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2p5()
                .p_3()
                .border_b_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .id("sidebar-new-session-btn")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap_1p5()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .bg(palette.accent)
                                .border_1()
                                .border_color(palette.lg_specular_top)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xffffff))
                                .cursor_pointer()
                                .hover(|s| s.bg(palette.accent_hover))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_new(this, SidebarAction::NewSession, window, cx);
                                }))
                                .child(Icon::new(IconName::Plus).xsmall())
                                .child("新建会话"),
                        )
                        .child(
                            div()
                                .id("sidebar-toggle-all")
                                .flex()
                                .items_center()
                                .justify_center()
                                .p_1p5()
                                .rounded_full()
                                .bg(palette.lg_pill)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .text_color(palette.text_secondary)
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(palette.hover_bg)
                                        .border_color(palette.border)
                                        .text_color(palette.text_primary)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_toggle_all(this, SidebarAction::ToggleAllProjects, window, cx);
                                }))
                                .child(Icon::new(IconName::ChevronsUpDown).xsmall()),
                        )
                        .child(
                            div()
                                .id("sidebar-refresh")
                                .flex()
                                .items_center()
                                .justify_center()
                                .p_1p5()
                                .rounded_full()
                                .bg(palette.lg_pill)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .text_color(palette.text_secondary)
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(palette.hover_bg)
                                        .border_color(palette.border)
                                        .text_color(palette.text_primary)
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_refresh(this, SidebarAction::RefreshSessions, window, cx);
                                }))
                                .child(Icon::new(IconName::RefreshCw).xsmall()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .px_2p5()
                        .py_0p5()
                        .rounded_full()
                        .bg(palette.lg_surface_elevated)
                        .border_1()
                        .border_color(palette.border)
                        .child(
                            div()
                                .text_color(palette.text_muted)
                                .child(Icon::new(IconName::Search).size(px(13.0))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(props.search_input).appearance(false)),
                        )
                        .when(is_searching, |this| {
                            this.child(
                                div()
                                    .id("sidebar-clear-search")
                                    .p_1()
                                    .rounded_full()
                                    .text_color(palette.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.hover_bg).text_color(palette.text_primary)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_clear(this, SidebarAction::ClearSearch, window, cx);
                                    }))
                                    .child(Icon::new(IconName::Close).size(px(11.0))),
                            )
                        }),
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
                .gap_2()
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
                .when(!props.groups.is_empty() && is_searching && matching_count == 0, |this| {
                    this.child(
                        div()
                            .px_3()
                            .py_6()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(format!("没有匹配的会话 \"{}\"", query_trimmed)),
                    )
                })
                .children(props.groups.iter().enumerate().filter_map(|(g_idx, group)| {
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
                    let on_toggle = on_action.clone();

                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .id(("proj-group", g_idx))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_2()
                                    .py_1()
                                    .rounded(radius_md())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(palette.lg_pill))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_toggle(
                                            this,
                                            SidebarAction::ToggleProject(key_toggle.clone()),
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
                                                div()
                                                    .text_color(palette.text_muted)
                                                    .child(Icon::new(if is_collapsed {
                                                        IconName::ChevronRight
                                                    } else {
                                                        IconName::ChevronDown
                                                    }).size(px(12.0))),
                                            )
                                            .child(
                                                div()
                                                    .text_color(palette.text_secondary)
                                                    .child(Icon::new(if is_collapsed {
                                                        IconName::FolderClosed
                                                    } else {
                                                        IconName::FolderOpen
                                                    }).size(px(13.0))),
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
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(palette.lg_pill)
                                            .border_1()
                                            .border_color(palette.border_subtle)
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(format!("{}", filtered.len())),
                                    ),
                            )
                            .when(!is_collapsed, |this| {
                                this.children(filtered.into_iter().enumerate().map(
                                    |(s_idx, session)| {
                                        let path = session.path.clone();
                                        let cwd = group.cwd.clone();
                                        let on_open = on_action.clone();

                                        let bg = if session.is_active {
                                            palette.lg_surface_elevated
                                        } else {
                                            gpui_kit::transparent_black()
                                        };
                                        let border = if session.is_active {
                                            palette.focus_border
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
                                            .ml_2p5()
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(radius_md())
                                            .bg(bg)
                                            .border_1()
                                            .border_color(border)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(palette.lg_pill)
                                                    .border_color(palette.border_subtle)
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_open(
                                                    this,
                                                    SidebarAction::OpenSession {
                                                        path: path.clone(),
                                                        cwd: cwd.clone(),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(7.0))
                                                    .h(px(7.0))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(if session.is_streaming {
                                                        palette.streaming_green
                                                    } else if session.is_active {
                                                        palette.prism_cyan
                                                    } else {
                                                        palette.text_muted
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
                                                            .font_weight(if session.is_active {
                                                                FontWeight::MEDIUM
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .text_color(title_color)
                                                            .truncate()
                                                            .child(session.title.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.text_muted)
                                                            .child(session.updated_label.clone()),
                                                    ),
                                            )
                                    },
                                ))
                            }),
                    )
                })),
        )
        // Bottom floating Liquid Glass footer: ~/.pi/agent status + Settings trigger
        .child(
            div()
                .mx_2()
                .mb_2()
                .px_3()
                .py_2()
                .rounded(radius_lg())
                .bg(palette.lg_pill)
                .border_1()
                .border_color(palette.border_subtle)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("sidebar-rpc-status")
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.hover_bg))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_reconnect(this, SidebarAction::ReconnectRpc, window, cx);
                        }))
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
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
                                .text_color(palette.text_muted)
                                .truncate()
                                .child(props.agent_dir_label.to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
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
                        .p_1p5()
                        .rounded_full()
                        .border_1()
                        .border_color(gpui_kit::transparent_black())
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(palette.hover_bg)
                                .border_color(palette.border_subtle)
                                .text_color(palette.text_primary)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_settings(this, SidebarAction::OpenSettings, window, cx);
                        }))
                        .child(Icon::new(IconName::Settings).xsmall()),
                ),
        )
}
