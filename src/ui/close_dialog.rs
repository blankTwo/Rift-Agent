use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::*;

use super::glass::{glass_button, glass_emphasis, GLASS_GAP};
use super::theme::{radius_sm, radius_xl, PiPalette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDialogAction {
    Quit,
    Tray,
    Dismiss,
}

/// First-close confirmation: quit the process, or hide to the tray.
pub fn render_close_dialog<V: 'static>(
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, CloseDialogAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let on_dismiss_backdrop = on_action.clone();
    let on_dismiss_x = on_action.clone();
    let on_quit = on_action.clone();
    let on_tray = on_action.clone();

    div()
        .id("close-dialog-backdrop")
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
            on_dismiss_backdrop(this, CloseDialogAction::Dismiss, window, cx);
        }))
        .child(
            div()
                .id("close-dialog-card")
                .occlude()
                .w(px(460.0))
                .max_w(px(540.0))
                .rounded(radius_xl())
                .bg(palette.elevated_bg)
                .border_1()
                .border_color(palette.border)
                .shadow_xl()
                .overflow_hidden()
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
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_5()
                        .py_3p5()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(palette.accent),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child("关闭窗口"),
                                ),
                        )
                        .child(
                            div()
                                .id("close-dialog-close-x")
                                .p_1p5()
                                .rounded(radius_sm())
                                .text_color(palette.text_muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_dismiss_x(this, CloseDialogAction::Dismiss, window, cx);
                                }))
                                .child(Icon::new(IconName::Close).xsmall()),
                        ),
                )
                .child(
                    div()
                        .p_5()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(palette.text_secondary)
                                .child("关闭窗口时，要退出程序，还是最小化到托盘？"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_muted)
                                .child("之后可以在「设置 → 外观」里更改。"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(GLASS_GAP))
                        .px_5()
                        .py_3()
                        .bg(palette.sidebar_bg)
                        .border_t_1()
                        .border_color(palette.border_subtle)
                        .child(
                            glass_button("close-dialog-quit", &palette, cx)
                                .small()
                                .label("退出程序")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_quit(this, CloseDialogAction::Quit, window, cx);
                                })),
                        )
                        .child(
                            glass_emphasis("close-dialog-tray", &palette, cx)
                                .small()
                                .label("最小化到托盘")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_tray(this, CloseDialogAction::Tray, window, cx);
                                })),
                        ),
                ),
        )
}
