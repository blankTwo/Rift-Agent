use std::sync::{Arc, OnceLock};

use gpui_kit::component::{Icon, IconName, Sizable, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::bundled_ext::RiftState;

use super::glass::glass_search_field;
use super::theme::{radius_sm, PiPalette, TITLEBAR_HEIGHT};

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
    pub id: String,
    pub title: String,
    pub is_active: bool,
    pub is_streaming: bool,
    /// What this session last reported it is doing to its system prompt.
    /// Shown on the tab itself: with several tabs open, the one rewriting
    /// prompts is not necessarily the one on screen.
    pub rift_state: RiftState,
    /// The session is blocked on an extension dialog. The dialog is rendered
    /// for the active tab only, so without this mark a background tab would sit
    /// there waiting for an answer nobody can see.
    pub has_extension_dialog: bool,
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
    /// Open or close the right-hand rift status drawer.
    ToggleRiftDrawer,
    PickWorkspace,
}

pub struct TitlebarViewProps<'a> {
    pub tabs: &'a [SessionTabItem],
    pub workspace_name: &'a str,
    pub git_branch: Option<&'a str>,
    pub sidebar_open: bool,
    pub inspector_open: bool,
    pub changes_count: usize,
    pub rift_drawer_open: bool,
    /// Extension last reported the session switch as on.
    pub rift_on: bool,
}

/// One chip per open tab: click selects, its `×` closes it.
///
/// The rift label on a chip is the point of the strip: rewrite state is
/// per-session, so with several tabs open the one rewriting prompts is not
/// necessarily the one on screen. `SelectTab` / `CloseTab` / `NewTab` were
/// handled in `app.rs` long before anything emitted them.
fn tab_strip<V: 'static>(
    tabs: &[SessionTabItem],
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, TitlebarAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let closable = tabs.len() > 1;
    div()
        .id("titlebar-tabs")
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        // Tabs keep a readable width and the strip scrolls. Shrinking them to
        // fit instead made every title a sliver once a handful were open, and
        // the last ones were clipped away entirely — still open, unreachable.
        .overflow_x_scroll()
        .children(tabs.iter().map(|tab| {
            let on_select = on_action.clone();
            let on_close = on_action.clone();
            let select_id = tab.id.clone();
            let close_id = tab.id.clone();
            let is_active = tab.is_active;
            div()
                .id(ElementId::Name(format!("tab-{}", tab.id).into()))
                .flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .max_w(px(220.0))
                .h(px(26.0))
                .px_2()
                .rounded(radius_sm())
                .bg(if is_active {
                    palette.active_tab_bg
                } else {
                    gpui_kit::transparent_black()
                })
                .border_1()
                .border_color(if is_active {
                    palette.border
                } else {
                    palette.border_subtle
                })
                .shadow_xs()
                .cursor_pointer()
                .hover(|s| s.bg(palette.hover_bg))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_select(
                        this,
                        TitlebarAction::SelectTab(select_id.clone()),
                        window,
                        cx,
                    );
                }))
                .child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(if tab.is_streaming {
                            palette.streaming_green
                        } else if is_active {
                            palette.accent
                        } else {
                            palette.text_muted
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(if is_active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if is_active {
                            palette.text_primary
                        } else {
                            palette.text_secondary
                        })
                        .truncate()
                        .child(tab.title.clone()),
                )
                .when(tab.has_extension_dialog, |chip| {
                    chip.child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(palette.accent)
                            .child("待回答"),
                    )
                })
                .when(tab.rift_state != RiftState::Off, |chip| {
                    chip.child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(if tab.rift_state == RiftState::Persona {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .child(tab.rift_state.label()),
                    )
                })
                .when(closable, |chip| {
                    chip.child(
                        div()
                            .id(ElementId::Name(format!("close-tab-{}", tab.id).into()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded(radius_sm())
                            .text_color(palette.text_muted)
                            .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                on_close(
                                    this,
                                    TitlebarAction::CloseTab(close_id.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(Icon::new(IconName::Close).xsmall()),
                    )
                })
        }))
        .child({
            let on_new = on_action.clone();
            div()
                .id("new-tab-btn")
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(radius_sm())
                .text_color(palette.text_muted)
                .cursor_pointer()
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_new(this, TitlebarAction::NewTab, window, cx);
                }))
                .child(Icon::new(IconName::Plus).xsmall())
        })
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
    let on_toggle_rift = on_action.clone();
    let on_pick_workspace = on_action.clone();
    let on_tab_action = on_action.clone();

    TitleBar::new().pl(px(0.0)).child(
        div()
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .min_w_0()
            .h(px(TITLEBAR_HEIGHT))
            .bg(palette.sidebar_bg)
            .border_b_1()
            .border_color(palette.border)
            .px_3()
            .gap_2()
            // Left: App icon + Sidebar toggle + Active Session indicator (never overflows)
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
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(radius_sm())
                            .bg(if props.sidebar_open {
                                palette.surface_subtle
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if props.sidebar_open {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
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
                    .when(!props.tabs.is_empty(), |this| {
                        this.child(tab_strip(props.tabs, &palette, cx, on_tab_action))
                    }),
            )
            // Center: Compact command & session search trigger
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
                .height(28.0)
                .width(240.0)
                .on_activate(cx.listener(move |this, _, window, cx| {
                    on_cmd_search(this, TitlebarAction::OpenCommandSearch, window, cx);
                })),
            )
            // Right: Workspace badge, Git branch chip, Rift & Inspector toggles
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
                            .h(px(28.0))
                            .px_2()
                            .rounded(radius_sm())
                            .border_1()
                            .border_color(gpui_kit::transparent_black())
                            .text_xs()
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.hover_bg)
                                    .border_color(palette.border)
                                    .text_color(palette.text_primary)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_pick_workspace(this, TitlebarAction::PickWorkspace, window, cx);
                            }))
                            .child(
                                Icon::new(IconName::Folder)
                                    .size(px(13.0))
                                    .text_color(palette.text_muted),
                            )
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
                                .h(px(24.0))
                                .px_2()
                                .rounded(radius_sm())
                                .bg(palette.pill_bg)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .text_xs()
                                .child(div().text_color(palette.text_muted).child("git:"))
                                .child(
                                    div()
                                        .max_w(px(110.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_secondary)
                                        .truncate()
                                        .child(branch.to_string()),
                                ),
                        )
                    })
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(16.0))
                            .mx_0p5()
                            .bg(palette.border_subtle),
                    )
                    .child(
                        div()
                            .id("toggle-rift-drawer-btn")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(radius_sm())
                            .bg(if props.rift_drawer_open {
                                palette.active_tab_bg
                            } else if props.rift_on {
                                palette.accent_soft
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .border_1()
                            .border_color(if props.rift_drawer_open {
                                palette.border
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .text_color(if props.rift_on {
                                palette.accent
                            } else if props.rift_drawer_open {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.hover_bg)
                                    .border_color(palette.border)
                                    .text_color(palette.text_primary)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_toggle_rift(this, TitlebarAction::ToggleRiftDrawer, window, cx);
                            }))
                            .child(Icon::new(IconName::CircleCheck).xsmall()),
                    )
                    .child(
                        div()
                            .id("toggle-inspector-btn")
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .h(px(28.0))
                            .px_2()
                            .rounded(radius_sm())
                            .bg(if props.inspector_open {
                                palette.active_tab_bg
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
                            .font_weight(if props.inspector_open {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if props.inspector_open {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.hover_bg)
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
                                "变更"
                            } else {
                                "检查器"
                            })
                            .when(props.changes_count > 0, |this| {
                                this.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(radius_sm())
                                        .bg(palette.accent_soft)
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.accent)
                                        .child(format!("{}", props.changes_count)),
                                )
                            }),
                    ),
            ),
    )
}
