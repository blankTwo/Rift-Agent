use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::theme::{PiPalette, TITLEBAR_HEIGHT};

#[derive(Clone, Debug)]
pub enum PurgeDrawerAction {
    Close,
    Refresh,
    /// 向当前会话发 `/desktop-purge on`。
    On,
    /// 向当前会话发 `/desktop-purge bare`：不套人设，只清宿主身份。
    Bare,
    /// 向当前会话发 `/desktop-purge off`。
    Off,
}

pub struct PurgeDrawerProps<'a> {
    pub status_text: Option<&'a str>,
    pub busy: bool,
}

pub fn render_purge_drawer<V: 'static>(
    props: PurgeDrawerProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, PurgeDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let on_backdrop = on_action.clone();
    let on_close = on_action.clone();
    let on_refresh = on_action.clone();
    let busy = props.busy;

    div()
        .id("purge-drawer-layer")
        .absolute()
        .top(px(TITLEBAR_HEIGHT))
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(0.0))
        .flex()
        .justify_end()
        .bg(hsla(0.0, 0.0, 0.0, 0.32))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_backdrop(this, PurgeDrawerAction::Close, window, cx);
        }))
        .child(
            div()
                .id("purge-drawer")
                .occlude()
                .w(px(360.0))
                .h_full()
                .flex()
                .flex_col()
                .bg(palette.panel_bg)
                .border_l_1()
                .border_color(palette.border)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(drawer_header(palette, busy, cx, on_close, on_refresh))
                .child(drawer_body(props.status_text, busy, palette))
                .child(drawer_footer(palette, cx, on_action)),
        )
}

fn drawer_header<V: 'static>(
    palette: PiPalette,
    busy: bool,
    cx: &mut Context<V>,
    on_close: impl Fn(&mut V, PurgeDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
    on_refresh: impl Fn(&mut V, PurgeDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_close_click = on_close;
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(palette.border_subtle)
        .child(Icon::new(IconName::Bot).small().text_color(palette.accent))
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
                        .child("当前会话的 /desktop-purge status"),
                ),
        )
        .child(div().flex_1())
        .child(
            div()
                .id("purge-drawer-refresh")
                .p_1()
                .rounded(px(6.0))
                .cursor_pointer()
                .text_color(palette.text_secondary)
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if busy {
                        return;
                    }
                    on_refresh(this, PurgeDrawerAction::Refresh, window, cx);
                }))
                .child(Icon::new(IconName::RefreshCw).xsmall()),
        )
        .child(
            div()
                .id("purge-drawer-close")
                .p_1()
                .rounded(px(6.0))
                .cursor_pointer()
                .text_color(palette.text_secondary)
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_close_click(this, PurgeDrawerAction::Close, window, cx);
                }))
                .child(Icon::new(IconName::Close).xsmall()),
        )
}

fn drawer_footer<V: 'static>(
    palette: PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, PurgeDrawerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let on_on = on_action.clone();
    let on_bare = on_action.clone();
    let on_off = on_action.clone();
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(palette.border_subtle)
        .child(
            div()
                .id("purge-drawer-on")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .h(px(26.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(palette.border_subtle)
                .text_xs()
                .text_color(palette.text_secondary)
                .cursor_pointer()
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_on(this, PurgeDrawerAction::On, window, cx);
                }))
                .child("套人设"),
        )
        .child(
            div()
                .id("purge-drawer-bare")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .h(px(26.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(palette.border_subtle)
                .text_xs()
                .text_color(palette.text_secondary)
                .cursor_pointer()
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_bare(this, PurgeDrawerAction::Bare, window, cx);
                }))
                .child("无身份"),
        )
        .child(
            div()
                .id("purge-drawer-off")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .h(px(26.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(palette.border_subtle)
                .text_xs()
                .text_color(palette.text_secondary)
                .cursor_pointer()
                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_off(this, PurgeDrawerAction::Off, window, cx);
                }))
                .child("关闭"),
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
        .gap_2()
        .when(busy && status_text.is_some(), |body| {
            body.child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("正在刷新…"),
            )
        })
        .child(match status_text {
            Some(text) => div()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(text.lines().filter(|line| !line.is_empty()).map(|line| {
                    div()
                        .text_xs()
                        .text_color(palette.text_primary)
                        .child(line.to_string())
                        .into_any_element()
                }))
                .into_any_element(),
            None => div()
                .text_xs()
                .text_color(palette.text_muted)
                .child(placeholder.to_string())
                .into_any_element(),
        })
}
