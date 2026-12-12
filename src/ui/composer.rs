use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{
    input::{Textarea, TextareaState},
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{glass_button, glass_emphasis, GLASS_GAP};
use super::theme::{radius_lg, radius_md, radius_pill, radius_sm, PiPalette, CHAT_MAX_WIDTH};

#[derive(Clone, Debug)]
pub struct SlashCommandSuggestion {
    pub name: String,
    pub description: Option<String>,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct FileRefSuggestion {
    pub path: String,
}

/// How many slash-command / file suggestions the popup shows. The renderer and
/// the keyboard navigation must use the same number: they used to differ (6 vs
/// the full list), so Up/Down walked off the popup and Enter ran a row that was
/// never on screen.
pub const COMPOSER_SUGGESTION_LIMIT: usize = 6;

#[derive(Clone, Debug)]
pub enum ComposerAction {
    Send,
    Steer,
    /// Queue the text as a follow-up message handled after the current turn.
    FollowUp,
    Abort,
    ToggleModelPicker,
    ToggleThinkingPicker,
    CycleModel,
    CycleThinkingLevel,
    InsertSlashCommand(String),
    InsertFileRef(String),
    ReviewChanges,
    /// Drop the pending image at this index, in case the wrong one was pasted.
    RemoveAttachment(usize),
}

/// An image waiting to go out with the next prompt.
///
/// Only the thumbnail lives here: the base64 payload stays in app state, because
/// the text engine is not the place for bytes no one can render.
pub struct ComposerAttachment {
    pub thumb: Arc<Image>,
}

/// What a paste hook does with the clipboard payload: `true` means it consumed
/// it, so the input must not also insert the payload as text.
pub type PasteHandler = Rc<dyn Fn(&ClipboardItem, &mut Window, &mut App) -> bool>;

pub struct ComposerViewProps<'a> {
    pub input_state: &'a Entity<TextareaState>,
    pub input_text: &'a str,
    /// Pasted images waiting for the next send, drawn as chips above the input.
    pub attachments: &'a [ComposerAttachment],
    /// Claims image pastes before the text engine sees them.
    pub on_paste: Option<PasteHandler>,
    pub is_streaming: bool,
    pub model_label: &'a str,
    pub thinking_level: &'a str,
    pub context_usage_label: &'a str,
    /// `267.3 tok/s · 缓存 91.1%`, empty when nothing is known yet.
    pub usage_detail: &'a str,
    pub slash_suggestions: &'a [SlashCommandSuggestion],
    pub file_suggestions: &'a [FileRefSuggestion],
    pub selected_suggestion_index: usize,
    pub model_picker_open: bool,
    pub thinking_picker_open: bool,
    pub changed_files_count: usize,
    pub changed_added: usize,
    pub changed_removed: usize,
    pub inspector_open: bool,
    #[allow(dead_code)]
    pub prism_phase: f32,
}

/// The row of pasted images above the input.
///
/// A chip is a picture, not a filename: the user pastes a screenshot because
/// they mean that picture, and a name would make them open it again to check
/// they got the right one.
fn render_attachment_strip<V: 'static>(
    attachments: &[ComposerAttachment],
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ComposerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .gap_2()
        .children(attachments.iter().enumerate().map(|(index, attachment)| {
            let on_remove = on_action.clone();
            div()
                .id(("attachment-chip", index))
                .relative()
                .w(px(64.0))
                .h(px(64.0))
                .rounded(radius_md())
                .overflow_hidden()
                .border_1()
                .border_color(palette.border_subtle)
                .child(
                    img(attachment.thumb.clone())
                        .w_full()
                        .h_full()
                        .object_fit(ObjectFit::Cover),
                )
                // Always visible: a chip that only reveals its × on hover is a
                // chip the user cannot get rid of without hunting for it.
                .child(
                    div()
                        .id(("attachment-remove", index))
                        .absolute()
                        .top_1()
                        .right_1()
                        .w(px(18.0))
                        .h(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(palette.pill_bg)
                        .text_color(palette.text_secondary)
                        .text_xs()
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.selected_bg).text_color(palette.text_primary))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_remove(this, ComposerAction::RemoveAttachment(index), window, cx);
                        }))
                        .child("×"),
                )
        }))
}

pub fn render_composer<V: 'static>(
    props: ComposerViewProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ComposerAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let has_text = !props.input_text.trim().is_empty();
    let show_slash = props.input_text.starts_with('/') && !props.slash_suggestions.is_empty();
    let show_files =
        !show_slash && props.input_text.contains('@') && !props.file_suggestions.is_empty();

    let on_toggle_model = on_action.clone();
    let on_toggle_thinking = on_action.clone();
    let on_review_changes = on_action.clone();
    let on_primary = on_action.clone();
    let context_ratio = parse_context_ratio(props.context_usage_label);

    div()
        .w_full()
        .bg(palette.app_bg)
        .px_6()
        .pb_4()
        .pt_2()
        .child(
            div()
                .w_full()
                .max_w(px(CHAT_MAX_WIDTH))
                .mx_auto()
                .flex()
                .flex_col()
                .gap_2()
                // Review Changes bar when workspace files are modified
                .when(props.changed_files_count > 0, |this| {
                    this.child(
                        div()
                            .id("review-changes-bar")
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .py_2()
                            .rounded(radius_lg())
                            .bg(palette.surface_subtle)
                            .border_1()
                            .border_color(palette.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div()
                                            .w(px(6.0))
                                            .h(px(6.0))
                                            .rounded_full()
                                            .bg(palette.accent),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.text_primary)
                                            .child(format!(
                                                "{} 个文件已变更",
                                                props.changed_files_count
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.diff_add_fg)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(format!("+{}", props.changed_added)),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.diff_del_fg)
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(format!("-{}", props.changed_removed)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("review-changes-btn")
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded(radius_sm())
                                    .bg(if props.inspector_open {
                                        palette.card_bg
                                    } else {
                                        palette.accent_soft
                                    })
                                    .border_1()
                                    .border_color(if props.inspector_open {
                                        palette.border
                                    } else {
                                        palette.focus_border
                                    })
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if props.inspector_open {
                                        palette.text_secondary
                                    } else {
                                        palette.accent
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .hover(|s| {
                                        s.bg(palette.hover_bg)
                                            .border_color(palette.border_strong)
                                            .text_color(palette.text_primary)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        on_review_changes(
                                            this,
                                            ComposerAction::ReviewChanges,
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(if props.inspector_open {
                                        "正在右侧查看"
                                    } else {
                                        "查看变更"
                                    }),
                            ),
                    )
                })
                // `/` Slash command popover
                .when(show_slash, |this| {
                    this.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .max_h(px(224.0))
                            .overflow_hidden()
                            .rounded(radius_lg())
                            .bg(palette.elevated_bg)
                            .border_1()
                            .border_color(palette.border)
                            .shadow_lg()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_3()
                                    .py_1p5()
                                    .bg(palette.surface_subtle)
                                    .border_b_1()
                                    .border_color(palette.border_subtle)
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child("斜杠命令")
                                    .child("点击插入"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .p_1()
                                    .children(props.slash_suggestions.iter().take(COMPOSER_SUGGESTION_LIMIT).enumerate().map(
                                        |(idx, cmd)| {
                                            let name = cmd.name.clone();
                                            let on_pick = on_action.clone();
                                            let is_selected = idx == props.selected_suggestion_index;
                                            div()
                                                .id(("slash-opt", idx))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_3()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(radius_sm())
                                                .when(is_selected, |s| s.bg(palette.selected_bg))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .hover(|s| s.bg(palette.hover_bg))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    on_pick(
                                                        this,
                                                        ComposerAction::InsertSlashCommand(
                                                            name.clone(),
                                                        ),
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
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(palette.accent)
                                                                .child(format!("/{}", cmd.name)),
                                                        )
                                                        .when_some(
                                                            cmd.description.as_ref(),
                                                            |d, desc| {
                                                                d.child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(
                                                                            palette.text_secondary,
                                                                        )
                                                                        .truncate()
                                                                        .child(desc.clone()),
                                                                )
                                                            },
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
                                                        .child(cmd.source.clone()),
                                                )
                                        },
                                    )),
                            ),
                    )
                })
                // `@` File reference popover
                .when(show_files, |this| {
                    this.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .max_h(px(224.0))
                            .overflow_hidden()
                            .rounded(radius_lg())
                            .bg(palette.elevated_bg)
                            .border_1()
                            .border_color(palette.border)
                            .shadow_lg()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_3()
                                    .py_1p5()
                                    .bg(palette.surface_subtle)
                                    .border_b_1()
                                    .border_color(palette.border_subtle)
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child("工作区文件")
                                    .child("点击引用"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .p_1()
                                    .children(props.file_suggestions.iter().take(COMPOSER_SUGGESTION_LIMIT).enumerate().map(
                                        |(idx, file)| {
                                            let path = file.path.clone();
                                            let on_pick = on_action.clone();
                                            let is_selected = idx == props.selected_suggestion_index;
                                            div()
                                                .id(("file-ref-opt", idx))
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded(radius_sm())
                                                .when(is_selected, |s| s.bg(palette.selected_bg))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .hover(|s| s.bg(palette.hover_bg))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    on_pick(
                                                        this,
                                                        ComposerAction::InsertFileRef(path.clone()),
                                                        window,
                                                        cx,
                                                    );
                                                }))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(palette.accent)
                                                        .child("@"),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(palette.text_primary)
                                                        .truncate()
                                                        .child(file.path.clone()),
                                                )
                                        },
                                    )),
                            ),
                    )
                })
                // Grounded prompt input dock
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .rounded(radius_lg())
                        .overflow_hidden()
                        .bg(palette.composer_bg)
                        .border_1()
                        .border_color(
                            if has_text || props.model_picker_open || props.thinking_picker_open {
                                palette.focus_border
                            } else {
                                palette.border_strong
                            },
                        )
                        .shadow_sm()
                        // Composer inner body
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .px_3p5()
                                .py_2p5()
                                .when(!props.attachments.is_empty(), |this| {
                                    this.child(render_attachment_strip(
                                        props.attachments,
                                        &palette,
                                        cx,
                                        on_action.clone(),
                                    ))
                                })
                                .child(
                                    Textarea::new(props.input_state)
                                        .appearance(false)
                                        .when_some(props.on_paste.clone(), |this, handler| {
                                            this.on_paste(move |item, window, cx| {
                                                handler(item, window, cx)
                                            })
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .pt_2()
                                        .border_t_1()
                                        .border_color(palette.border_subtle)
                                        // Left controls: Model, Thinking, Context usage
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .child(
                                                    div()
                                                        .id("model-pill")
                                                        .flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded(radius_md())
                                                        .bg(if props.model_picker_open {
                                                            palette.selected_bg
                                                        } else {
                                                            palette.surface_subtle
                                                        })
                                                        .border_1()
                                                        .border_color(if props.model_picker_open {
                                                            palette.focus_border
                                                        } else {
                                                            palette.border_subtle
                                                        })
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if props.model_picker_open {
                                                            palette.text_primary
                                                        } else {
                                                            palette.text_secondary
                                                        })
                                                        .cursor_pointer()
                                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                            cx.stop_propagation();
                                                        })
                                                        .hover(|s| {
                                                            s.bg(palette.hover_bg)
                                                                .border_color(palette.border_strong)
                                                                .text_color(palette.text_primary)
                                                        })
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            on_toggle_model(
                                                                this,
                                                                ComposerAction::ToggleModelPicker,
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .child(
                                                            div()
                                                                .w(px(6.0))
                                                                .h(px(6.0))
                                                                .rounded_full()
                                                                .bg(palette.accent),
                                                        )
                                                        .child(props.model_label.to_string())
                                                        .child(
                                                            Icon::new(IconName::ChevronDown)
                                                                .xsmall()
                                                                .text_color(palette.text_muted),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id("thinking-pill")
                                                        .flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded(radius_md())
                                                        .bg(if props.thinking_picker_open {
                                                            palette.selected_bg
                                                        } else {
                                                            palette.surface_subtle
                                                        })
                                                        .border_1()
                                                        .border_color(if props.thinking_picker_open {
                                                            palette.focus_border
                                                        } else {
                                                            palette.border_subtle
                                                        })
                                                        .text_xs()
                                                        .text_color(if props.thinking_picker_open {
                                                            palette.text_primary
                                                        } else {
                                                            palette.text_secondary
                                                        })
                                                        .cursor_pointer()
                                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                            cx.stop_propagation();
                                                        })
                                                        .hover(|s| {
                                                            s.bg(palette.hover_bg)
                                                                .border_color(palette.border_strong)
                                                                .text_color(palette.text_primary)
                                                        })
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            on_toggle_thinking(
                                                                this,
                                                                ComposerAction::ToggleThinkingPicker,
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .child(
                                                            div()
                                                                .w(px(6.0))
                                                                .h(px(6.0))
                                                                .rounded_full()
                                                                .bg(if props.thinking_level.eq_ignore_ascii_case("off") {
                                                                    palette.text_muted
                                                                } else {
                                                                    palette.accent
                                                                }),
                                                        )
                                                        .child(format!("思考: {}", props.thinking_level))
                                                        .child(
                                                            Icon::new(IconName::ChevronDown)
                                                                .xsmall()
                                                                .text_color(palette.text_muted),
                                                        ),
                                                )
                                                // Minimalist context usage meter
                                                .child(render_context_meter(
                                                    context_ratio,
                                                    props.context_usage_label,
                                                    &palette,
                                                ))
                                                // Output speed and cache share:
                                                // the two numbers that explain
                                                // why one reply felt slow.
                                                .when(!props.usage_detail.is_empty(), |this| {
                                                    this.child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(palette.text_muted)
                                                            .child(props.usage_detail.to_string()),
                                                    )
                                                }),
                                        )
                                        // Right: Primary Send / Steer / Queue / Abort CTA
                                        .child({
                                            let mut buttons: Vec<AnyElement> = Vec::new();
                                            // 插话: the turn is interrupted with
                                            // this text instead of finishing
                                            // first. `Steer` had a handler, an RPC
                                            // call and a dispatch branch but no
                                            // button, so the only thing the user
                                            // could do mid-turn was queue.
                                            if props.is_streaming && has_text {
                                                let on_steer = on_primary.clone();
                                                buttons.push(
                                                    glass_button("composer-steer", &palette, cx)
                                                        .small()
                                                        .label("插话")
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            on_steer(
                                                                this,
                                                                ComposerAction::Steer,
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .into_any_element(),
                                                );
                                            }
                                            if props.is_streaming && has_text {
                                                let on_follow = on_primary.clone();
                                                buttons.push(
                                                    glass_button("composer-follow-up", &palette, cx)
                                                        .small()
                                                        .label("排队")
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            on_follow(
                                                                this,
                                                                ComposerAction::FollowUp,
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .into_any_element(),
                                                );
                                            }
                                            // Always while streaming: requiring an
                                            // empty composer to stop a run meant the
                                            // only way to abort was to first delete
                                            // whatever you were typing.
                                            if props.is_streaming {
                                                let on_abort = on_primary.clone();
                                                buttons.push(
                                                    render_danger_cta_button(
                                                        "composer-abort",
                                                        "中止",
                                                        ComposerAction::Abort,
                                                        &palette,
                                                        cx,
                                                        on_abort,
                                                    )
                                                    .into_any_element(),
                                                );
                                            } else {
                                                let (btn_id, label, action) =
                                                    ("composer-send", "发送", ComposerAction::Send);
                                                buttons.push(
                                                    glass_emphasis(btn_id, &palette, cx)
                                                        .small()
                                                        .label(label)
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            on_primary(
                                                                this,
                                                                action.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        }))
                                                        .into_any_element(),
                                                );
                                            }
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(GLASS_GAP))
                                                .children(buttons)
                                        }),
                                ),
                        ),
                ),
        )
}

/// Crisp danger CTA button (Abort) matching `glass_button` / `glass_emphasis` geometry.
fn render_danger_cta_button<V: 'static>(
    id: &'static str,
    label: &'static str,
    action: ComposerAction,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_primary: impl Fn(&mut V, ComposerAction, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .h(px(32.0))
        .px_3()
        .rounded(radius_md())
        .bg(palette.danger)
        .border_1()
        .border_color(palette.danger)
        .shadow_xs()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.accent_fg)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .hover(|s| s.opacity(0.9))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_primary(this, action.clone(), window, cx);
        }))
        .child(label)
}

/// Minimalist inline context usage meter with semantic fill color.
fn render_context_meter(
    context_ratio: Option<f32>,
    context_usage_label: &str,
    palette: &PiPalette,
) -> impl IntoElement {
    let ratio_clamped = context_ratio.map(|r| r.clamp(0.0, 1.0));
    let (fill_color, pct_color) = match ratio_clamped {
        Some(r) if r >= 0.85 => (palette.danger, palette.danger),
        Some(r) if r >= 0.65 => (palette.warning, palette.warning),
        _ => (palette.accent, palette.text_secondary),
    };
    let pct_text = ratio_clamped
        .filter(|_| !context_usage_label.contains('%'))
        .map(|r| format!("{}%", (r * 100.0).round() as u32));

    div()
        .flex()
        .items_center()
        .gap_1p5()
        .px_1p5()
        .py_1()
        .when_some(ratio_clamped, |this, ratio| {
            let track_w = 36.0_f32;
            let fill_w = (track_w * ratio.clamp(0.06, 1.0)).max(3.0);
            this.child(
                div()
                    .w(px(track_w))
                    .h(px(4.0))
                    .rounded(radius_pill())
                    .bg(palette.pill_bg)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .h_full()
                            .w(px(fill_w))
                            .rounded(radius_pill())
                            .bg(fill_color),
                    ),
            )
        })
        .when_some(pct_text, |this, pct| {
            this.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pct_color)
                    .child(pct),
            )
        })
        .child(
            div()
                .text_xs()
                .text_color(palette.text_muted)
                .child(context_usage_label.to_string()),
        )
}

fn parse_context_ratio(label: &str) -> Option<f32> {
    let (used_str, total_str) = label.split_once('/')?;
    let used = parse_token_count(used_str)?;
    let total = parse_token_count(total_str)?;
    if total <= 0.0 {
        return None;
    }
    Some((used / total).clamp(0.0, 1.0))
}

fn parse_token_count(raw: &str) -> Option<f32> {
    let cleaned = raw.trim().to_ascii_lowercase().replace(',', "");
    if let Some(num) = cleaned.strip_suffix('k') {
        num.trim().parse::<f32>().ok().map(|v| v * 1000.0)
    } else if let Some(num) = cleaned.strip_suffix('m') {
        num.trim().parse::<f32>().ok().map(|v| v * 1_000_000.0)
    } else {
        cleaned.parse::<f32>().ok()
    }
}
