use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{glass_button, GLASS_GAP};
use super::theme::{radius_md, radius_sm, PiPalette, TITLEBAR_HEIGHT};

#[derive(Clone, Debug)]
pub enum RiftDrawerAction {
    Close,
    Refresh,
    /// 向当前会话发 `/rift diff`：宿主提示词改了什么、上一条题干被脱了什么。
    Diff,
    /// 向当前会话发 `/rift on`。
    On,
    /// 向当前会话发 `/rift bare`：不套人设，只清宿主身份。
    Bare,
    /// 向当前会话发 `/rift off`。
    Off,
}

pub struct RiftDrawerProps<'a> {
    pub status_text: Option<&'a str>,
    pub busy: bool,
}

pub fn render_rift_drawer<V: 'static>(
    props: RiftDrawerProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, RiftDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let on_backdrop = on_action.clone();
    let on_close = on_action.clone();
    let on_refresh = on_action.clone();
    let busy = props.busy;

    div()
        .id("rift-drawer-layer")
        .absolute()
        .top(px(TITLEBAR_HEIGHT))
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(0.0))
        .flex()
        .justify_end()
        .bg(palette.scrim_bg)
        .on_click(cx.listener(move |this, _, window, cx| {
            on_backdrop(this, RiftDrawerAction::Close, window, cx);
        }))
        .child(
            div()
                .id("rift-drawer")
                .occlude()
                .w(px(368.0))
                .h_full()
                .flex()
                .flex_col()
                .bg(palette.elevated_bg)
                .border_l_1()
                .border_color(palette.border)
                .shadow_xl()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(drawer_header(
                    palette,
                    busy,
                    cx,
                    on_close,
                    on_refresh,
                    on_action.clone(),
                ))
                .child(drawer_body(props.status_text, busy, palette))
                .child(drawer_footer(palette, busy, cx, on_action)),
        )
}

fn drawer_header<V: 'static>(
    palette: PiPalette,
    busy: bool,
    cx: &mut Context<V>,
    on_close: impl Fn(&mut V, RiftDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_refresh: impl Fn(&mut V, RiftDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_diff: impl Fn(&mut V, RiftDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_close_click = on_close;
    div()
        .flex()
        .items_center()
        .gap_2p5()
        .px_4()
        .py_3p5()
        .border_b_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .w(px(28.0))
                .h(px(28.0))
                .rounded(radius_md())
                .bg(palette.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(Icon::new(IconName::Bot).xsmall().text_color(palette.accent)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child("人设"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .child("当前会话的 /rift status"),
                ),
        )
        .child(div().flex_1())
        .child(
            div()
                .id("rift-drawer-diff")
                .px_2()
                .py_0p5()
                .rounded(radius_sm())
                .cursor_pointer()
                .text_xs()
                .text_color(palette.text_muted)
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if busy {
                        return;
                    }
                    on_diff(this, RiftDrawerAction::Diff, window, cx);
                }))
                .child("差异"),
        )
        .child(
            div()
                .id("rift-drawer-refresh")
                .p_1p5()
                .rounded(radius_sm())
                .cursor_pointer()
                .text_color(palette.text_muted)
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if busy {
                        return;
                    }
                    on_refresh(this, RiftDrawerAction::Refresh, window, cx);
                }))
                .child(Icon::new(IconName::RefreshCw).xsmall()),
        )
        .child(
            div()
                .id("rift-drawer-close")
                .p_1p5()
                .rounded(radius_sm())
                .cursor_pointer()
                .text_color(palette.text_muted)
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_close_click(this, RiftDrawerAction::Close, window, cx);
                }))
                .child(Icon::new(IconName::Close).xsmall()),
        )
}

fn drawer_footer<V: 'static>(
    palette: PiPalette,
    busy: bool,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, RiftDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_on = on_action.clone();
    let on_bare = on_action.clone();
    let on_off = on_action.clone();
    div()
        .flex()
        .items_center()
        .gap(px(GLASS_GAP))
        .px_4()
        .py_3()
        .bg(palette.sidebar_bg)
        .border_t_1()
        .border_color(palette.border_subtle)
        .child(
            glass_button("rift-drawer-on", &palette, cx)
                .small()
                .w_full()
                .label("套人设")
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The header buttons already refuse while a query is in
                    // flight; the footer sent one command per click instead.
                    if busy {
                        return;
                    }
                    on_on(this, RiftDrawerAction::On, window, cx);
                })),
        )
        .child(
            glass_button("rift-drawer-bare", &palette, cx)
                .small()
                .w_full()
                .label("无身份")
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The header buttons already refuse while a query is in
                    // flight; the footer sent one command per click instead.
                    if busy {
                        return;
                    }
                    on_bare(this, RiftDrawerAction::Bare, window, cx);
                })),
        )
        .child(
            glass_button("rift-drawer-off", &palette, cx)
                .small()
                .w_full()
                .label("关闭")
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The header buttons already refuse while a query is in
                    // flight; the footer sent one command per click instead.
                    if busy {
                        return;
                    }
                    on_off(this, RiftDrawerAction::Off, window, cx);
                })),
        )
}

fn drawer_body(status_text: Option<&str>, busy: bool, palette: PiPalette) -> impl IntoElement {
    let placeholder = if busy {
        "正在向当前会话查询…"
    } else {
        "还没有状态。点右上角刷新再查一次。"
    };
    div()
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .p_4()
        .flex()
        .flex_col()
        .gap_2p5()
        .when(busy && status_text.is_some(), |body| {
            body.child(
                div()
                    .text_xs()
                    .text_color(palette.accent)
                    .child("正在刷新…"),
            )
        })
        .child(match status_text {
            Some(text) => div()
                .p_3()
                .rounded(radius_md())
                .bg(palette.code_bg)
                .border_1()
                .border_color(palette.border_subtle)
                .flex()
                .flex_col()
                .gap_1p5()
                .font_family("monospace")
                .children(text.lines().filter(|line| !line.is_empty()).map(|line| {
                    div()
                        .text_xs()
                        .text_color(palette.text_primary)
                        .child(line.to_string())
                        .into_any_element()
                }))
                .into_any_element(),
            None => div()
                .p_4()
                .rounded(radius_md())
                .bg(palette.surface_subtle)
                .border_1()
                .border_color(palette.border_subtle)
                .text_xs()
                .text_color(palette.text_muted)
                .child(placeholder.to_string())
                .into_any_element(),
        })
}
