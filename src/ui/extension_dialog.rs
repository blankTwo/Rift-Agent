use gpui_kit::component::{
    input::{Input, InputState, Textarea, TextareaState},
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{glass_button, glass_emphasis, GLASS_GAP};
use super::theme::{radius_md, radius_sm, radius_xl, PiPalette};

/// Active modal request derived from `extension_ui_request`.
#[derive(Clone, Debug)]
pub enum ActiveExtensionDialog {
    Select {
        id: String,
        title: String,
        options: Vec<String>,
    },
    Confirm {
        id: String,
        title: String,
        message: String,
    },
    Input {
        id: String,
        title: String,
        /// The request's own placeholder / prefill. Kept on the dialog, not on
        /// the shared input buffer, because the buffer is one entity for every
        /// tab: the text has to be re-applied when this tab becomes active.
        placeholder: String,
    },
    Editor {
        id: String,
        title: String,
        prefill: String,
    },
}

impl ActiveExtensionDialog {
    pub fn request_id(&self) -> &str {
        match self {
            Self::Select { id, .. }
            | Self::Confirm { id, .. }
            | Self::Input { id, .. }
            | Self::Editor { id, .. } => id,
        }
    }

    /// What an input/editor dialog should start with. Empty for the kinds that
    /// take no text.
    pub fn seed_text(&self) -> (String, String) {
        match self {
            Self::Input { placeholder, .. } => (String::new(), placeholder.clone()),
            Self::Editor { prefill, .. } => (prefill.clone(), String::new()),
            _ => (String::new(), String::new()),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Select { title, .. }
            | Self::Confirm { title, .. }
            | Self::Input { title, .. }
            | Self::Editor { title, .. } => title,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ExtensionDialogAction {
    SelectOption { id: String, value: String },
    ConfirmResult { id: String, confirmed: bool },
    SubmitInput { id: String },
    Cancel { id: String },
}

pub fn render_extension_dialog<V: 'static>(
    dialog: &ActiveExtensionDialog,
    input_state: &Entity<InputState>,
    editor_state: &Entity<TextareaState>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ExtensionDialogAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let cancel_id = dialog.request_id().to_string();
    let cancel_id_x = cancel_id.clone();
    let on_cancel_backdrop = on_action.clone();
    let on_cancel_x = on_action.clone();
    let on_cancel_btn = on_action.clone();

    div()
        .id("extension-dialog-backdrop")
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
            on_cancel_backdrop(
                this,
                ExtensionDialogAction::Cancel {
                    id: cancel_id.clone(),
                },
                window,
                cx,
            );
        }))
        .child(
            div()
                .id("extension-dialog-card")
                .occlude()
                .w(px(460.0))
                .max_w(px(540.0))
                // A request can carry any number of options or a long message.
                // Without a ceiling the card grew past the window and the
                // footer buttons — the only way to answer — went off screen.
                .max_h(px(560.0))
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
                // Header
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
                                        .truncate()
                                        .child(dialog.title().to_string()),
                                ),
                        )
                        .child(
                            div()
                                .id("ext-dialog-close-x")
                                .p_1p5()
                                .rounded(radius_sm())
                                .text_color(palette.text_muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_cancel_x(
                                        this,
                                        ExtensionDialogAction::Cancel {
                                            id: cancel_id_x.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }))
                                .child(Icon::new(IconName::Close).xsmall()),
                        ),
                )
                // Body + Footer per variant
                .child(match dialog {
                    ActiveExtensionDialog::Select { id, options, .. } => {
                        let req_id = id.clone();
                        let cancel_req = id.clone();
                        div()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .child(
                                div()
                                    .id("ext-select-options")
                                    .p_5()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .children(options.iter().enumerate().map(|(idx, opt)| {
                                        let opt_val = opt.clone();
                                        let id_for_opt = req_id.clone();
                                        let on_pick = on_action.clone();
                                        div()
                                            .id(("ext-select-opt", idx))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px_3p5()
                                            .py_2p5()
                                            .rounded(radius_md())
                                            .bg(palette.card_bg)
                                            .border_1()
                                            .border_color(palette.border)
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .hover(|s| {
                                                s.bg(palette.selected_bg)
                                                    .border_color(palette.focus_border)
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_pick(
                                                    this,
                                                    ExtensionDialogAction::SelectOption {
                                                        id: id_for_opt.clone(),
                                                        value: opt_val.clone(),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(opt.clone())
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_muted)
                                                    .child("选择"),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_5()
                                    .py_3()
                                    .bg(palette.sidebar_bg)
                                    .border_t_1()
                                    .border_color(palette.border_subtle)
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child("点击任意选项进行选择"),
                                    )
                                    .child(
                                        glass_button("ext-select-cancel", &palette, cx)
                                            .small()
                                            .label("取消")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_cancel_btn(
                                                    this,
                                                    ExtensionDialogAction::Cancel {
                                                        id: cancel_req.clone(),
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                            .into_any_element()
                    }
                    ActiveExtensionDialog::Confirm { id, message, .. } => {
                        let yes_id = id.clone();
                        let no_id = id.clone();
                        let on_yes = on_action.clone();
                        let on_no = on_action.clone();
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .p_5()
                                    .text_sm()
                                    .text_color(palette.text_secondary)
                                    .child(message.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_5()
                                    .py_3()
                                    .bg(palette.sidebar_bg)
                                    .border_t_1()
                                    .border_color(palette.border_subtle)
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child("点击下方按钮确认或取消"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(GLASS_GAP))
                                            .child(
                                                glass_button("ext-confirm-no", &palette, cx)
                                                    .small()
                                                    .label("取消")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            on_no(
                                                            this,
                                                            ExtensionDialogAction::ConfirmResult {
                                                                id: no_id.clone(),
                                                                confirmed: false,
                                                            },
                                                            window,
                                                            cx,
                                                        );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                glass_emphasis("ext-confirm-yes", &palette, cx)
                                                    .small()
                                                    .label("确认")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            on_yes(
                                                            this,
                                                            ExtensionDialogAction::ConfirmResult {
                                                                id: yes_id.clone(),
                                                                confirmed: true,
                                                            },
                                                            window,
                                                            cx,
                                                        );
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            .into_any_element()
                    }
                    ActiveExtensionDialog::Input { id, .. }
                    | ActiveExtensionDialog::Editor { id, .. } => {
                        let submit_id = id.clone();
                        let cancel_req = id.clone();
                        let on_submit = on_action.clone();
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div().p_5().child(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .rounded(radius_md())
                                        .bg(palette.input_bg)
                                        .border_1()
                                        .border_color(palette.border_strong)
                                        // `editor` is the multi-line kind: a
                                        // one-line input hid the newlines the
                                        // extension sent and could not produce
                                        // any of its own.
                                        .when(
                                            matches!(dialog, ActiveExtensionDialog::Editor { .. }),
                                            |el| {
                                                el.child(
                                                    Textarea::new(editor_state).appearance(false),
                                                )
                                            },
                                        )
                                        .when(
                                            matches!(dialog, ActiveExtensionDialog::Input { .. }),
                                            |el| {
                                                el.child(Input::new(input_state).appearance(false))
                                            },
                                        ),
                                ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .px_5()
                                    .py_3()
                                    .bg(palette.sidebar_bg)
                                    .border_t_1()
                                    .border_color(palette.border_subtle)
                                    .child(div().text_xs().text_color(palette.text_muted).child(
                                        if matches!(dialog, ActiveExtensionDialog::Editor { .. }) {
                                            "Enter 换行，Ctrl+Enter 提交"
                                        } else {
                                            "填写完成后点击提交"
                                        },
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(GLASS_GAP))
                                            .child(
                                                glass_button("ext-input-cancel", &palette, cx)
                                                    .small()
                                                    .label("取消")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            on_cancel_btn(
                                                                this,
                                                                ExtensionDialogAction::Cancel {
                                                                    id: cancel_req.clone(),
                                                                },
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                glass_emphasis("ext-input-submit", &palette, cx)
                                                    .small()
                                                    .label("提交")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            on_submit(
                                                            this,
                                                            ExtensionDialogAction::SubmitInput {
                                                                id: submit_id.clone(),
                                                            },
                                                            window,
                                                            cx,
                                                        );
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            .into_any_element()
                    }
                }),
        )
}
