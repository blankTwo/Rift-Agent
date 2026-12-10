use std::sync::{Arc, OnceLock};

use gpui_kit::component::{Icon, IconName, Sizable, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{glass_search_field, GLASS_H_SM};
use super::theme::{PiPalette, TITLEBAR_HEIGHT};

fn app_icon_image() -> Arc<Image> {
    static APP_ICON: OnceLock<Arc<Image>> = OnceLock::new();
    APP_ICON
        .get_or_init(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../assets/icon_64.png").to_vec(),
            ))
        })
        .clone()
}

/// Lightweight view model for a session tab in the top titlebar.
#[derive(Clone, Debug)]
pub struct SessionTabItem {
    #[allow(dead_code)]
    pub id: String,
    pub title: String,
    pub is_active: bool,
    pub is_streaming: bool,
}

/// Actions emitted by the titlebar.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum TitlebarAction {
    ToggleSidebar,
    SelectTab(String),
    CloseTab(String),
    NewTab,
    OpenCommandSearch,
    ToggleInspector,
    /// Open or close the right-hand pi-purge status drawer.
    TogglePurgeDrawer,
    PickWorkspace,
}

pub struct TitlebarViewProps<'a> {
    pub tabs: &'a [SessionTabItem],
    pub workspace_name: &'a str,
    pub git_branch: Option<&'a str>,
    pub sidebar_open: bool,
    pub inspector_open: bool,
    pub changes_count: usize,
    pub purge_drawer_open: bool,
    /// Extension last reported the session switch as on.
    pub purge_on: bool,
}

pub fn render_titlebar<V: 'static>(
    props: TitlebarViewProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, TitlebarAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);

    let on_toggle_sidebar = on_action.clone();
    let on_cmd_search = on_action.clone();
    let on_toggle_inspector = on_action.clone();
    let on_toggle_purge = on_action.clone();
    let on_pick_workspace = on_action.clone();
    let active_tab = props
        .tabs
        .iter()
        .find(|t| t.is_active)
        .or_else(|| props.tabs.first());

    TitleBar::new().pl(px(0.0)).child(
        div()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .min_w_0()
            .h(px(TITLEBAR_HEIGHT))
            .bg(palette.lg_surface)
            .border_t_1()
            .border_b_1()
            .border_color(palette.border)
            .pl_2()
            .pr_2p5()
            .gap_2()
            // Left: App icon + Sidebar toggle icon + Active Session Title (never overflows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        img(app_icon_image())
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(5.0))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .id("toggle-sidebar-btn")
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .rounded_full()
                            .bg(if props.sidebar_open {
                                palette.lg_pill
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .border_1()
                            .border_color(if props.sidebar_open {
                                palette.border
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_xs()
                            .text_color(if props.sidebar_open {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.lg_pill)
                                    .border_color(palette.border)
                                    .text_color(palette.text_primary)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_toggle_sidebar(this, TitlebarAction::ToggleSidebar, window, cx);
                            }))
                            .child(
                                Icon::new(if props.sidebar_open {
                                    IconName::PanelLeftClose
                                } else {
                                    IconName::PanelLeftOpen
                                })
                                .xsmall(),
                            ),
                    )
                    .when_some(active_tab, |this, tab| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .overflow_hidden()
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .bg(palette.lg_pill)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(if tab.is_streaming {
                                            palette.streaming_green
                                        } else {
                                            palette.prism_cyan
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_primary)
                                        .truncate()
                                        .child(tab.title.clone()),
                                ),
                        )
                    }),
            )
            // Center: 32px glass search. The titlebar itself holds no text;
            // the clear drop lives on the command field this opens.
            .child(
                glass_search_field(
                    "command-search-trigger",
                    &palette,
                    false,
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("搜索命令与会话..."),
                    |_, _, _| {},
                )
                .height(GLASS_H_SM)
                .width(236.0)
                .on_activate(cx.listener(move |this, _, window, cx| {
                    on_cmd_search(this, TitlebarAction::OpenCommandSearch, window, cx);
                })),
            )
            // Right: Workspace badge, Git branch pill, Inspector toggle icon
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap_1p5()
                    .child(
                        div()
                            .id("workspace-badge")
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(palette.lg_pill)
                            .border_1()
                            .border_color(palette.border)
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.hover_bg)
                                    .border_color(palette.focus_border)
                                    .text_color(palette.text_primary)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_pick_workspace(this, TitlebarAction::PickWorkspace, window, cx);
                            }))
                            .child(Icon::new(IconName::Folder).size(px(12.0)))
                            .child(
                                div()
                                    .max_w(px(128.0))
                                    .truncate()
                                    .child(props.workspace_name.to_string()),
                            ),
                    )
                    .when_some(props.git_branch, |this, branch| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_2p5()
                                .py_1()
                                .rounded_full()
                                .bg(palette.accent_soft)
                                .border_1()
                                .border_color(palette.border)
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.accent)
                                .child("git:")
                                .child(div().max_w(px(110.0)).truncate().child(branch.to_string())),
                        )
                    })
                    .child(
                        div()
                            .id("toggle-purge-drawer-btn")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded_full()
                            .bg(if props.purge_drawer_open {
                                palette.lg_pill
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .border_1()
                            .border_color(if props.purge_drawer_open || props.purge_on {
                                palette.border
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if props.purge_on {
                                palette.accent
                            } else if props.purge_drawer_open {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.lg_pill)
                                    .border_color(palette.border)
                                    .text_color(palette.text_primary)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_toggle_purge(
                                    this,
                                    TitlebarAction::TogglePurgeDrawer,
                                    window,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::CircleCheck).xsmall()),
                    )
                    .child(
                        div()
                            .id("toggle-inspector-btn")
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(if props.inspector_open {
                                palette.lg_pill
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .border_1()
                            .border_color(if props.inspector_open {
                                palette.border
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_xs()
                            .text_color(if props.inspector_open {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.lg_pill)
                                    .border_color(palette.border)
                                    .text_color(palette.text_primary)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_toggle_inspector(
                                    this,
                                    TitlebarAction::ToggleInspector,
                                    window,
                                    cx,
                                );
                            }))
                            .child(
                                Icon::new(if props.inspector_open {
                                    IconName::PanelRightClose
                                } else {
                                    IconName::PanelRightOpen
                                })
                                .xsmall(),
                            )
                            .child(if props.changes_count > 0 {
                                format!("变更 ({})", props.changes_count)
                            } else {
                                "检查器".to_string()
                            }),
                    ),
            ),
    )
}
