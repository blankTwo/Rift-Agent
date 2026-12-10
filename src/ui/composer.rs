use gpui_kit::component::{
    input::{Textarea, TextareaState},
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::glass::{glass_button, glass_emphasis, GLASS_GAP};
use super::theme::{lg_specular_border_bg, radius_sm, PiPalette, CHAT_MAX_WIDTH};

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
}

pub struct ComposerViewProps<'a> {
    pub input_state: &'a Entity<TextareaState>,
    pub input_text: &'a str,
    pub is_streaming: bool,
    pub model_label: &'a str,
    pub thinking_level: &'a str,
    pub context_usage_label: &'a str,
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
                // Obsidian Prism + Apple Liquid Glass Review Changes bar when files are modified
                .when(props.changed_files_count > 0, |this| {
                    this.child(
                        div()
                            .w_full()
                            .p(px(1.0))
                            .rounded(px(13.0))
                            .bg(lg_specular_border_bg(&palette))
                            .child(
                                div()
                                    .id("review-changes-bar")
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px_3()
                                    .py_1p5()
                                    .rounded(px(12.0))
                                    .bg(palette.lg_surface_elevated)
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
                                                    .bg(palette.prism_cyan),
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
                                            .rounded_full()
                                            .bg(if props.inspector_open {
                                                palette.lg_pill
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
                                                    .border_color(palette.border)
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
                            ),
                    )
                })
                // `/` Slash command popup menu (Apple Liquid Glass)
                .when(show_slash, |this| {
                    this.child(
                        div()
                            .w_full()
                            .p(px(1.5))
                            .rounded(px(14.0))
                            .bg(lg_specular_border_bg(&palette))
                            .shadow_lg()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .max_h(px(216.0))
                                    .overflow_hidden()
                                    .rounded(px(12.5))
                                    .bg(palette.lg_surface_elevated)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px_3()
                                            .py_1p5()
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
                                            .children(props.slash_suggestions.iter().take(6).enumerate().map(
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
                                                        .bg(if is_selected {
                                                            palette.active_tab_bg
                                                        } else {
                                                            hsla(0.0, 0.0, 0.0, 0.0)
                                                        })
                                                        .border_1()
                                                        .border_color(if is_selected {
                                                            palette.focus_border
                                                        } else {
                                                            hsla(0.0, 0.0, 0.0, 0.0)
                                                        })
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
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded_full()
                                                                .bg(palette.lg_pill)
                                                                .border_1()
                                                                .border_color(palette.border_subtle)
                                                                .text_xs()
                                                                .text_color(palette.text_muted)
                                                                .child(cmd.source.clone()),
                                                        )
                                                },
                                            )),
                                    ),
                            ),
                    )
                })
                // `@` File reference popup menu (Apple Liquid Glass)
                .when(show_files, |this| {
                    this.child(
                        div()
                            .w_full()
                            .p(px(1.5))
                            .rounded(px(14.0))
                            .bg(lg_specular_border_bg(&palette))
                            .shadow_lg()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .max_h(px(216.0))
                                    .overflow_hidden()
                                    .rounded(px(12.5))
                                    .bg(palette.lg_surface_elevated)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px_3()
                                            .py_1p5()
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
                                            .children(props.file_suggestions.iter().take(6).enumerate().map(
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
                                                        .bg(if is_selected {
                                                            palette.active_tab_bg
                                                        } else {
                                                            hsla(0.0, 0.0, 0.0, 0.0)
                                                        })
                                                        .border_1()
                                                        .border_color(if is_selected {
                                                            palette.focus_border
                                                        } else {
                                                            hsla(0.0, 0.0, 0.0, 0.0)
                                                        })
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
                                                                .text_color(palette.prism_cyan)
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
                            ),
                    )
                })
                // Floating Apple Liquid Glass composer card with live flowing 4-sided Obsidian Prism border
                .child(
                    div()
                        .w_full()
                        .p(px(1.5))
                        .rounded(px(20.0))
                        .bg(lg_specular_border_bg(&palette))
                        .shadow_sm()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w_full()
                                .rounded(px(18.5))
                                .overflow_hidden()
                                .bg(palette.lg_surface_elevated)
                                // Composer inner body
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .px_3p5()
                                        .py_2p5()
                                        .child(Textarea::new(props.input_state).appearance(false))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .pt_2()
                                                .border_t_1()
                                                .border_color(palette.border_subtle)
                                                // Left sleek Liquid Glass pills: Model Crystal, Thinking, Context Vial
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
                                                                .pl_1p5()
                                                                .pr_2p5()
                                                                .py_1()
                                                                .rounded_full()
                                                                .bg(if props.model_picker_open {
                                                                    palette.active_tab_bg
                                                                } else {
                                                                    palette.lg_pill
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
                                                                        .border_color(palette.border)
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
                                                                .child(render_model_glyph_crystal(
                                                                    props.model_label,
                                                                    &palette,
                                                                ))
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
                                                                .rounded_full()
                                                                .bg(if props.thinking_picker_open {
                                                                    palette.active_tab_bg
                                                                } else {
                                                                    palette.lg_pill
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
                                                                        .border_color(palette.border)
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
                                                                        .bg(palette.prism_iris),
                                                                )
                                                                .child(format!("思考: {}", props.thinking_level))
                                                                .child(
                                                                    Icon::new(IconName::ChevronDown)
                                                                        .xsmall()
                                                                        .text_color(palette.text_muted),
                                                                ),
                                                        )
                                                        // Liquid Glass Context Vial capsule
                                                        .child(render_context_vial(
                                                            context_ratio,
                                                            props.context_usage_label,
                                                            &palette,
                                                        )),
                                                )
                                                // Right: Polished Prism-Indigo Send / Steer / Queue / Abort CTA
                                                .child({
                                                    let mut buttons: Vec<AnyElement> = Vec::new();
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
                                                    if props.is_streaming && !has_text {
                                                        let on_abort = on_primary.clone();
                                                        buttons.push(
                                                            render_cta_button(
                                                                "composer-abort",
                                                                "中止",
                                                                palette.danger,
                                                                gpui_kit::white(),
                                                                ComposerAction::Abort,
                                                                &palette,
                                                                cx,
                                                                on_abort,
                                                            )
                                                            .into_any_element(),
                                                        );
                                                    } else {
                                                        let (btn_id, label, action) =
                                                            if props.is_streaming && has_text {
                                                                (
                                                                    "composer-steer",
                                                                    "转向",
                                                                    ComposerAction::Steer,
                                                                )
                                                            } else {
                                                                (
                                                                    "composer-send",
                                                                    "发送",
                                                                    ComposerAction::Send,
                                                                )
                                                            };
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
                ),
        )
}

/// Floating Liquid Glass CTA button used by the composer action bar.
fn render_cta_button<V: 'static>(
    id: &'static str,
    label: &'static str,
    bg: Hsla,
    fg: Hsla,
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
        .px_3p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(palette.lg_specular_top)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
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

/// Faceted crystal accent glyph inspired by `obsidian-prism-main/model-glyph-crystal.js`.
/// Adapts its prismatic facet gradient to the active model family.
fn render_model_glyph_crystal(model_label: &str, palette: &PiPalette) -> impl IntoElement {
    let lower = model_label.to_ascii_lowercase();
    let (facet_start, facet_end, glyph) = if lower.contains("claude")
        || lower.contains("sonnet")
        || lower.contains("opus")
        || lower.contains("haiku")
    {
        (palette.prism_amber, palette.prism_coral, "✦")
    } else if lower.contains("gpt")
        || lower.contains("openai")
        || lower.contains("codex")
        || lower.contains("o1")
        || lower.contains("o3")
        || lower.contains("o4")
    {
        (palette.streaming_green, palette.prism_cyan, "❖")
    } else if lower.contains("deepseek") {
        (palette.prism_cobalt, palette.prism_cyan, "◆")
    } else if lower.contains("glm") || lower.contains("zhipu") || lower.contains("zcode") {
        (palette.prism_indigo, palette.prism_iris, "◈")
    } else {
        (palette.prism_cyan, palette.prism_iris, "✦")
    };

    let crystal_bg = linear_gradient(
        135.0,
        linear_color_stop(facet_start, 0.0),
        linear_color_stop(facet_end, 1.0),
    );

    div()
        .w(px(16.0))
        .h(px(16.0))
        .rounded_full()
        .p(px(1.0))
        .bg(crystal_bg)
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(
            div()
                .w_full()
                .h_full()
                .rounded_full()
                .bg(if palette.is_dark {
                    hsla(228.0 / 360.0, 0.32, 0.10, 0.72)
                } else {
                    hsla(0.0, 0.0, 1.0, 0.78)
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.0))
                .font_weight(FontWeight::BOLD)
                .text_color(facet_start)
                .child(glyph),
        )
}

/// Sleek Apple Liquid Glass Context Vial capsule inspired by `vial-core.js` & `usage-core.js`.
/// Renders a translucent glass vial tube with a luminous fluid bar that shifts
/// cyan -> iris -> amber -> coral as context usage climbs, alongside percentage and token text.
fn render_context_vial(
    context_ratio: Option<f32>,
    context_usage_label: &str,
    palette: &PiPalette,
) -> impl IntoElement {
    let ratio_clamped = context_ratio.map(|r| r.clamp(0.0, 1.0));
    let (fluid_start, fluid_end, accent_fg) = match ratio_clamped {
        Some(r) if r >= 0.85 => (palette.prism_amber, palette.prism_coral, palette.prism_coral),
        Some(r) if r >= 0.65 => (palette.prism_iris, palette.prism_amber, palette.prism_amber),
        Some(r) if r >= 0.40 => (palette.prism_cyan, palette.prism_iris, palette.prism_iris),
        _ => (palette.prism_cobalt, palette.prism_cyan, palette.prism_cyan),
    };

    let fluid_bg = linear_gradient(
        90.0,
        linear_color_stop(fluid_start, 0.0),
        linear_color_stop(fluid_end, 1.0),
    );
    let pct_text = ratio_clamped
        .filter(|_| !context_usage_label.contains('%'))
        .map(|r| format!("{}%", (r * 100.0).round() as u32));

    div()
        .flex()
        .items_center()
        .gap_1p5()
        .px_2p5()
        .py_1()
        .rounded_full()
        .bg(palette.lg_pill)
        .border_1()
        .border_color(palette.border_subtle)
        .when_some(ratio_clamped, |this, ratio| {
            let track_w = 38.0_f32;
            let fill_w = (track_w * ratio.clamp(0.08, 1.0)).max(4.0);
            this.child(
                // Glass vial capsule
                div()
                    .w(px(track_w + 2.0))
                    .h(px(9.0))
                    .p(px(1.0))
                    .rounded_full()
                    .bg(palette.code_bg)
                    .border_1()
                    .border_color(palette.border)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .child(
                        // Luminous fluid level
                        div()
                            .h_full()
                            .w(px(fill_w))
                            .rounded_full()
                            .bg(fluid_bg)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                // Top meniscus specular sheen
                                div()
                                    .w_full()
                                    .h(px(1.5))
                                    .bg(hsla(0.0, 0.0, 1.0, if palette.is_dark { 0.45 } else { 0.65 })),
                            ),
                    ),
            )
        })
        .when_some(pct_text, |this, pct| {
            this.child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent_fg)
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
