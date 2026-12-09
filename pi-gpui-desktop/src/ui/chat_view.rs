use std::ops::Range;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::theme::{
    lg_specular_border_bg, radius_lg, radius_md, radius_sm, radius_xl, PiPalette, CHAT_MAX_WIDTH,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Done,
    Error,
}

#[derive(Clone, Debug)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub args_summary: String,
    pub args_pretty: String,
    pub output: String,
    pub duration_ms: Option<u64>,
    pub status: ToolStatus,
    pub expanded: bool,
}

#[derive(Clone, Debug)]
pub struct ThinkingBlock {
    pub text: String,
    pub duration_secs: Option<f32>,
    pub is_streaming: bool,
    pub expanded: bool,
}

#[derive(Clone, Debug)]
pub enum ChatItem {
    User {
        id: String,
        text: String,
        timestamp: Option<String>,
    },
    Assistant {
        id: String,
        thinking: Option<ThinkingBlock>,
        tool_calls: Vec<ToolCallItem>,
        text: String,
        is_streaming: bool,
    },
    SystemNotice {
        id: String,
        text: String,
        is_error: bool,
    },
}

#[derive(Clone, Debug)]
pub enum ChatAction {
    ToggleThinking(String),
    ToggleToolCall { message_id: String, tool_id: String },
    ToggleAllTools(String),
    CopyCode(String),
    CopyMessage(String),
    ForkFromMessage(String),
    QuickPrompt(String),
    ScrollToBottom,
}

pub struct ChatViewProps<'a> {
    pub items: &'a [ChatItem],
    pub workspace_name: &'a str,
    pub model_label: &'a str,
    pub scroll_handle: &'a ScrollHandle,
}

const QUICK_PROMPTS: &[(&str, &str, &str)] = &[
    (
        "梳理代码架构",
        "快速了解核心模块与数据流向",
        "请为当前仓库生成一份简洁的架构总览，说明核心模块职责与关键数据流。",
    ),
    (
        "审查 Git 变更",
        "排查未提交改动中的缺陷与边界情况",
        "请检查当前未提交的 Git diff，重点排查潜在缺陷、回归风险与边界情况。",
    ),
    (
        "补充单元测试",
        "为关键业务逻辑补齐自动化测试",
        "请找出当前仓库中最关键但缺少测试覆盖的模块，并为其编写清晰的单元测试。",
    ),
    (
        "排查编译警告",
        "清理编译器警告与代码规范问题",
        "请检查当前项目的编译警告或 lint 提示，并给出安全可靠的清理修复方案。",
    ),
];

pub fn render_chat_view<V: 'static>(
    props: ChatViewProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ChatAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let mono_font = cx.theme().mono_font_family.clone();
    let max_y = f32::from(props.scroll_handle.max_offset().y);
    let current_y = -f32::from(props.scroll_handle.offset().y);
    let show_scroll_to_bottom =
        !props.items.is_empty() && max_y > 40.0 && (max_y - current_y) > 48.0;
    let on_scroll_bottom = on_action.clone();

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(palette.app_bg)
        .child(
            div()
                .id("chat-scroll-area")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(props.scroll_handle)
                .on_scroll(cx.listener(|_, _, _, cx| {
                    cx.notify();
                }))
                .child(
                    div()
                        .w_full()
                        .max_w(px(CHAT_MAX_WIDTH))
                        .mx_auto()
                        .px_6()
                        .py_6()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .when(props.items.is_empty(), |this| {
                            this.child(render_empty_state(
                                props.workspace_name,
                                props.model_label,
                                &palette,
                                cx,
                                on_action.clone(),
                            ))
                        })
                        .children(props.items.iter().enumerate().map(|(m_idx, item)| {
                            render_chat_item(
                                m_idx,
                                item,
                                &palette,
                                &mono_font,
                                cx,
                                on_action.clone(),
                            )
                        })),
                ),
        )
        .vertical_scrollbar(props.scroll_handle)
        .when(show_scroll_to_bottom, |this| {
            this.child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("chat-scroll-to-bottom-btn")
                            .occlude()
                            .w(px(34.0))
                            .h(px(34.0))
                            .rounded(px(10.0))
                            .bg(palette.lg_surface_elevated)
                            .border_1()
                            .border_color(palette.border)
                            .shadow_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.text_secondary)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .hover(|s| {
                                s.bg(palette.hover_bg)
                                    .border_color(palette.focus_border)
                                    .text_color(palette.text_primary)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                on_scroll_bottom(this, ChatAction::ScrollToBottom, window, cx);
                            }))
                            .child(Icon::new(IconName::ArrowDown).small()),
                    ),
            )
        })
}

fn render_empty_state<V: 'static>(
    workspace_name: &str,
    model_label: &str,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ChatAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let dot_colors = [
        palette.prism_cobalt,
        palette.prism_cyan,
        palette.prism_iris,
        palette.prism_amber,
    ];

    let render_chip = |idx: usize,
                       title: &'static str,
                       desc: &'static str,
                       prompt: &'static str,
                       cx: &mut Context<V>| {
        let prompt_str = prompt.to_string();
        let on_pick = on_action.clone();
        let dot_color = dot_colors[idx % dot_colors.len()];
        div()
            .id(("quick-prompt-chip", idx))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(radius_lg())
            .bg(palette.lg_surface)
            .border_1()
            .border_color(palette.border_subtle)
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .hover(|s| {
                s.bg(palette.lg_surface_elevated)
                    .border_color(palette.focus_border)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                on_pick(
                    this,
                    ChatAction::QuickPrompt(prompt_str.clone()),
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3p5()
                    .py_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(dot_color),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .truncate()
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .truncate()
                            .child(desc),
                    ),
            )
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .py_12()
        .child(
            div()
                .w_full()
                .max_w(px(640.0))
                .p(px(1.5))
                .rounded(radius_xl())
                .bg(lg_specular_border_bg(palette))
                .shadow_lg()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .rounded(px(16.5))
                        .bg(palette.lg_surface_elevated)
                        .overflow_hidden()
                                    .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .items_center()
                                .px_6()
                                .py_7()
                                .gap_5()
                                // Workspace + Model Liquid Glass pill badge
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .px_3p5()
                                        .py_1()
                                        .rounded_full()
                                        .bg(palette.lg_pill)
                                        .border_1()
                                        .border_color(palette.border)
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(palette.prism_cyan),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(workspace_name.to_string()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child("·"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .child(model_label.to_string()),
                                        ),
                                )
                                // Studio headline + subtitle
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_xl()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child("准备开始做什么？"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child(
                                                    "在下方输入任务，使用 / 唤起命令，使用 @ 引用工作区文件",
                                                ),
                                        ),
                                )
                                // 2x2 Quick-start Chinese studio prompt cards
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_col()
                                        .gap_2p5()
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .gap_2p5()
                                                .child(render_chip(
                                                    0,
                                                    QUICK_PROMPTS[0].0,
                                                    QUICK_PROMPTS[0].1,
                                                    QUICK_PROMPTS[0].2,
                                                    cx,
                                                ))
                                                .child(render_chip(
                                                    1,
                                                    QUICK_PROMPTS[1].0,
                                                    QUICK_PROMPTS[1].1,
                                                    QUICK_PROMPTS[1].2,
                                                    cx,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .gap_2p5()
                                                .child(render_chip(
                                                    2,
                                                    QUICK_PROMPTS[2].0,
                                                    QUICK_PROMPTS[2].1,
                                                    QUICK_PROMPTS[2].2,
                                                    cx,
                                                ))
                                                .child(render_chip(
                                                    3,
                                                    QUICK_PROMPTS[3].0,
                                                    QUICK_PROMPTS[3].1,
                                                    QUICK_PROMPTS[3].2,
                                                    cx,
                                                )),
                                        ),
                                ),
                        ),
                ),
        )
}

fn render_chat_item<V: 'static>(
    m_idx: usize,
    item: &ChatItem,
    palette: &PiPalette,
    mono_font: &SharedString,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ChatAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    match item {
        ChatItem::User {
            id,
            text,
            timestamp,
        } => {
            let msg_id_fork = id.clone();
            let text_for_copy = text.clone();
            let on_copy = on_action.clone();
            let on_fork = on_action.clone();
            let group_name: SharedString = format!("user-msg-{}", m_idx).into();

            // Subtle tinted translucent Apple Liquid Glass surface for user bubbles
            let user_glass_bg = if palette.is_dark {
                hsla(220.0 / 360.0, 0.42, 0.20, 0.72)
            } else {
                hsla(216.0 / 360.0, 0.85, 0.94, 0.84)
            };

            div()
                .flex()
                .justify_end()
                .w_full()
                .child(
                    div()
                        .group(group_name.clone())
                        .max_w(px(640.0))
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap_1()
                        // Right-aligned Apple Liquid Glass bubble (no "我" / "你")
                        .child(
                            div()
                                .p(px(1.0))
                                .rounded(radius_xl())
                                .bg(lg_specular_border_bg(palette))
                                .shadow_sm()
                                .child(
                                    div()
                                        .rounded(px(17.0))
                                        .bg(user_glass_bg)
                                        .overflow_hidden()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .px_4()
                                                .py_2p5()
                                                .text_sm()
                                                .line_height(relative(1.55))
                                                .text_color(palette.text_primary)
                                                .child(text.clone()),
                                        ),
                                ),
                        )
                        // Subtle timestamp + hover-revealed Copy / Fork glass pills
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap_1p5()
                                .px_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .opacity(0.0)
                                        .group_hover(group_name, |s| s.opacity(1.0))
                                        .child(
                                            div()
                                                .id(("user-copy", m_idx))
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(palette.lg_pill)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .hover(|s| {
                                                    s.bg(palette.hover_bg)
                                                        .border_color(palette.border)
                                                        .text_color(palette.text_primary)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                text_for_copy.clone(),
                                                            ),
                                                        );
                                                        on_copy(
                                                            this,
                                                            ChatAction::CopyMessage(
                                                                text_for_copy.clone(),
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .child(Icon::new(IconName::Copy).xsmall())
                                                        .child("复制"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(("user-fork", m_idx))
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(palette.lg_pill)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .hover(|s| {
                                                    s.bg(palette.hover_bg)
                                                        .border_color(palette.border)
                                                        .text_color(palette.text_primary)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        on_fork(
                                                            this,
                                                            ChatAction::ForkFromMessage(
                                                                msg_id_fork.clone(),
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child("分支"),
                                        ),
                                )
                                .when_some(timestamp.as_ref(), |this, ts| {
                                    this.child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(ts.clone()),
                                    )
                                }),
                        ),
                )
                .into_any_element()
        }

        ChatItem::SystemNotice { text, is_error, .. } => {
            let color = if *is_error {
                palette.danger
            } else {
                palette.text_secondary
            };
            let border = if *is_error {
                palette.danger
            } else {
                palette.border
            };
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3p5()
                .py_2()
                .rounded(radius_lg())
                .bg(palette.lg_surface)
                .border_1()
                .border_color(border)
                .text_xs()
                .text_color(color)
                .child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(if *is_error {
                            palette.danger
                        } else {
                            palette.text_muted
                        }),
                )
                .child(text.clone())
                .into_any_element()
        }

        ChatItem::Assistant {
            id,
            thinking,
            tool_calls,
            text,
            is_streaming,
        } => {
            let msg_id_thinking = id.clone();
            let msg_id_all_tools = id.clone();
            let msg_id_fork = id.clone();
            let text_for_copy = text.clone();
            let on_toggle_thinking = on_action.clone();
            let on_toggle_all_tools = on_action.clone();
            let on_copy_msg = on_action.clone();
            let on_fork_msg = on_action.clone();
            let asst_group: SharedString = format!("asst-msg-{}", m_idx).into();
            let any_tool_expanded = tool_calls.iter().any(|t| t.expanded);

            div()
                .group(asst_group.clone())
                .flex()
                .flex_col()
                .gap_2p5()
                .w_full()
                // Thinking accordion (Apple Liquid Glass specular surface)
                .when_some(thinking.as_ref(), |this, tb| {
                    let label = if tb.is_streaming {
                        "思考中...".to_string()
                    } else if let Some(secs) = tb.duration_secs {
                        format!("已思考 {:.1}s", secs)
                    } else {
                        "思考过程".to_string()
                    };

                    this.child(
                        div()
                            .p(px(1.0))
                            .rounded(radius_lg())
                            .bg(lg_specular_border_bg(palette))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .rounded(px(11.0))
                                    .bg(palette.lg_surface)
                                    .overflow_hidden()
                                                            .child(
                                        div()
                                            .id(("thinking-toggle", m_idx))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_t(px(11.0))
                                            .when(!tb.expanded || tb.text.is_empty(), |s| {
                                                s.rounded_b(px(11.0))
                                            })
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .hover(|s| s.bg(palette.hover_bg))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                on_toggle_thinking(
                                                    this,
                                                    ChatAction::ToggleThinking(
                                                        msg_id_thinking.clone(),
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
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(
                                                        div()
                                                            .w(px(6.0))
                                                            .h(px(6.0))
                                                            .rounded_full()
                                                            .bg(if tb.is_streaming {
                                                                palette.streaming_green
                                                            } else {
                                                                palette.prism_iris
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(label),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(palette.lg_pill)
                                                    .border_1()
                                                    .border_color(palette.border_subtle)
                                                    .text_xs()
                                                    .text_color(palette.text_secondary)
                                                    .child(
                                                        Icon::new(if tb.expanded {
                                                            IconName::ChevronDown
                                                        } else {
                                                            IconName::ChevronRight
                                                        })
                                                        .xsmall(),
                                                    )
                                                    .child(if tb.expanded { "收起" } else { "展开" }),
                                            ),
                                    )
                                    .when(tb.expanded && !tb.text.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .px_3()
                                                .py_2p5()
                                                .rounded_b(px(11.0))
                                                .border_t_1()
                                                .border_color(palette.border_subtle)
                                                .bg(palette.code_bg)
                                                .child(
                                                    div()
                                                        .pl_2p5()
                                                        .border_l_2()
                                                        .border_color(palette.prism_iris)
                                                        .text_xs()
                                                        .line_height(relative(1.55))
                                                        .text_color(palette.text_secondary)
                                                        .child(tb.text.clone()),
                                                ),
                                        )
                                    }),
                            ),
                    )
                })
                // Tool call step cards (Apple Liquid Glass)
                .when(!tool_calls.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .when(tool_calls.len() > 1, |col| {
                                col.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .px_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child(format!("{} 次工具调用", tool_calls.len())),
                                        )
                                        .child(
                                            div()
                                                .id(("toggle-all-tools", m_idx))
                                                .px_2()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(palette.lg_pill)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .hover(|s| {
                                                    s.bg(palette.hover_bg)
                                                        .text_color(palette.text_primary)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        on_toggle_all_tools(
                                                            this,
                                                            ChatAction::ToggleAllTools(
                                                                msg_id_all_tools.clone(),
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(if any_tool_expanded {
                                                    "全部收起"
                                                } else {
                                                    "全部展开"
                                                }),
                                        ),
                                )
                            })
                            .children(tool_calls.iter().enumerate().map(|(t_idx, tc)| {
                                render_tool_call_card(
                                    m_idx,
                                    t_idx,
                                    id,
                                    tc,
                                    palette,
                                    mono_font,
                                    cx,
                                    on_action.clone(),
                                )
                            })),
                    )
                })
                // Real Streaming Markdown response
                .when(!text.is_empty(), |this| {
                    this.child(render_markdown_blocks(
                        m_idx,
                        text,
                        *is_streaming,
                        palette,
                        mono_font,
                        cx,
                        on_action.clone(),
                    ))
                })
                // Hover-revealed message actions (Copy / Fork Liquid Glass pills)
                .when(!*is_streaming && !text.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .opacity(0.0)
                            .group_hover(asst_group, |s| s.opacity(1.0))
                            .child(
                                div()
                                    .id(("asst-copy", m_idx))
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(palette.lg_pill)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .text_xs()
                                    .text_color(palette.text_secondary)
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
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text_for_copy.clone(),
                                        ));
                                        on_copy_msg(
                                            this,
                                            ChatAction::CopyMessage(text_for_copy.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(Icon::new(IconName::Copy).xsmall())
                                            .child("复制"),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("asst-fork", m_idx))
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(palette.lg_pill)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .text_xs()
                                    .text_color(palette.text_secondary)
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
                                        on_fork_msg(
                                            this,
                                            ChatAction::ForkFromMessage(msg_id_fork.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child("从此处分支"),
                            ),
                    )
                })
                // Obsidian Prism streaming pulse & cursor indicator
                .when(*is_streaming, |this| {
                    this.child(render_streaming_indicator(palette))
                })
                .into_any_element()
        }
    }
}

/// Sleek glowing Obsidian Prism streaming pulse / cursor indicator.
fn render_streaming_indicator(palette: &PiPalette) -> impl IntoElement {
    let cursor_gradient = linear_gradient(
        180.0,
        linear_color_stop(palette.prism_cyan, 0.0),
        linear_color_stop(palette.prism_iris, 1.0),
    );
    let mut halo = palette.prism_cyan;
    halo.a = if palette.is_dark { 0.24 } else { 0.18 };

    div()
        .flex()
        .items_center()
        .gap_2()
        .pt_0p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2p5()
                .py_1()
                .rounded_full()
                .bg(palette.lg_pill)
                .border_1()
                .border_color(palette.border_subtle)
                // Glowing prism vertical stream cursor
                .child(
                    div()
                        .w(px(3.0))
                        .h(px(12.0))
                        .rounded_full()
                        .bg(cursor_gradient),
                )
                // Concentric luminous pulse orb
                .child(
                    div()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded_full()
                        .bg(halo)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded_full()
                                .bg(palette.prism_cyan),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .child("正在生成回复..."),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_tool_call_card<V: 'static>(
    m_idx: usize,
    t_idx: usize,
    message_id: &str,
    tc: &ToolCallItem,
    palette: &PiPalette,
    mono_font: &SharedString,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ChatAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let msg_id_tool = message_id.to_string();
    let tool_id = tc.id.clone();

    let (status_text, status_color) = match tc.status {
        ToolStatus::Running => ("运行中", palette.warning),
        ToolStatus::Done => ("已完成", palette.success),
        ToolStatus::Error => ("出错", palette.danger),
    };

    let duration_str = tc
        .duration_ms
        .map(|ms| {
            if ms >= 1000 {
                format!("{:.2}s", ms as f64 / 1000.0)
            } else {
                format!("{}ms", ms)
            }
        })
        .unwrap_or_default();

    div()
        .p(px(1.0))
        .rounded(radius_lg())
        .bg(lg_specular_border_bg(palette))
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(px(11.0))
                .bg(palette.lg_surface)
                .overflow_hidden()
                    .child(
                    div()
                        .id(("tool-toggle", m_idx * 1000 + t_idx))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_1p5()
                        .rounded_t(px(11.0))
                        .when(!tc.expanded, |s| s.rounded_b(px(11.0)))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .hover(|s| s.bg(palette.hover_bg))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_action(
                                this,
                                ChatAction::ToggleToolCall {
                                    message_id: msg_id_tool.clone(),
                                    tool_id: tool_id.clone(),
                                },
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
                                .flex_1()
                                .child(
                                    div()
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded_full()
                                        .bg(palette.lg_pill)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .child(
                                            Icon::new(if tc.expanded {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            })
                                            .xsmall(),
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
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(tc.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .truncate()
                                        .child(tc.args_summary.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .when(!duration_str.is_empty(), |this| {
                                    this.child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(duration_str),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(palette.lg_pill)
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .bg(status_color),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(status_color)
                                                .child(status_text),
                                        ),
                                ),
                        ),
                )
                .when(tc.expanded, |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .px_3()
                            .py_2p5()
                            .border_t_1()
                            .border_color(palette.border_subtle)
                            .when(!tc.args_pretty.is_empty(), |this| {
                                this.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_muted)
                                                .child("参数"),
                                        )
                                        .child(
                                            div()
                                                .p_2p5()
                                                .rounded(radius_sm())
                                                .bg(palette.code_bg)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .font_family(mono_font.clone())
                                                .text_xs()
                                                .line_height(relative(1.5))
                                                .text_color(palette.text_secondary)
                                                .child(tc.args_pretty.clone()),
                                        ),
                                )
                            })
                            .when(!tc.output.is_empty(), |this| {
                                this.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(palette.text_muted)
                                                .child("输出"),
                                        )
                                        .child(
                                            div()
                                                .p_2p5()
                                                .rounded(radius_sm())
                                                .bg(palette.code_bg)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .font_family(mono_font.clone())
                                                .text_xs()
                                                .line_height(relative(1.5))
                                                .text_color(palette.text_primary)
                                                .child(tc.output.clone()),
                                        ),
                                )
                            }),
                    )
                }),
        )
}

// ============================================================================
// Streaming Markdown Parser & Rich Renderer
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
struct BulletItem {
    indent: usize,
    text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NumberedItem {
    indent: usize,
    number: String,
    text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MarkdownBlock {
    Heading {
        level: usize,
        text: String,
    },
    Paragraph(String),
    BulletList(Vec<BulletItem>),
    NumberedList(Vec<NumberedItem>),
    Blockquote(Vec<String>),
    HorizontalRule,
    Code {
        lang: String,
        code: String,
        is_closed: bool,
    },
}

fn render_markdown_blocks<V: 'static>(
    m_idx: usize,
    input: &str,
    is_streaming: bool,
    palette: &PiPalette,
    mono_font: &SharedString,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ChatAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let blocks = parse_markdown_blocks(input);
    let block_count = blocks.len();

    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .children(blocks.into_iter().enumerate().map(|(b_idx, block)| {
            // Only treat unclosed inline markdown tokens as streaming on the tail block
            let tail_streaming = is_streaming && (b_idx + 1 == block_count);
            match block {
                MarkdownBlock::Heading { level, text } => {
                    let styled = render_inline_markdown(&text, tail_streaming, palette, mono_font);
                    match level {
                        1 => div()
                            .pt_2()
                            .pb_1()
                            .border_b_1()
                            .border_color(palette.border_subtle)
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .text_color(palette.text_primary)
                            .child(styled)
                            .into_any_element(),
                        2 => div()
                            .pt_1p5()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(styled)
                            .into_any_element(),
                        3 => div()
                            .pt_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(styled)
                            .into_any_element(),
                        _ => div()
                            .pt_0p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_secondary)
                            .child(styled)
                            .into_any_element(),
                    }
                }
                MarkdownBlock::Paragraph(text) => div()
                    .text_sm()
                    .line_height(relative(1.62))
                    .text_color(palette.text_primary)
                    .child(render_inline_markdown(
                        &text,
                        tail_streaming,
                        palette,
                        mono_font,
                    ))
                    .into_any_element(),
                MarkdownBlock::BulletList(items) => {
                    let item_count = items.len();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .children(items.into_iter().enumerate().map(|(i_idx, item)| {
                            let item_streaming = tail_streaming && (i_idx + 1 == item_count);
                            let indent_px = (item.indent.min(4) as f32) * 14.0;
                            let dot_color = if item.indent == 0 {
                                palette.prism_cyan
                            } else {
                                palette.prism_iris
                            };
                            div()
                                .flex()
                                .items_start()
                                .gap_2p5()
                                .pl(px(4.0 + indent_px))
                                .child(
                                    div()
                                        .mt(px(8.0))
                                        .w(px(5.0))
                                        .h(px(5.0))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(dot_color),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .line_height(relative(1.6))
                                        .text_color(palette.text_primary)
                                        .child(render_inline_markdown(
                                            &item.text,
                                            item_streaming,
                                            palette,
                                            mono_font,
                                        )),
                                )
                        }))
                        .into_any_element()
                }
                MarkdownBlock::NumberedList(items) => {
                    let item_count = items.len();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .children(items.into_iter().enumerate().map(|(i_idx, item)| {
                            let item_streaming = tail_streaming && (i_idx + 1 == item_count);
                            let indent_px = (item.indent.min(4) as f32) * 14.0;
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .pl(px(2.0 + indent_px))
                                .child(
                                    div()
                                        .min_w(px(22.0))
                                        .pt(px(1.0))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(palette.prism_cobalt)
                                        .child(format!("{}.", item.number)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_sm()
                                        .line_height(relative(1.6))
                                        .text_color(palette.text_primary)
                                        .child(render_inline_markdown(
                                            &item.text,
                                            item_streaming,
                                            palette,
                                            mono_font,
                                        )),
                                )
                        }))
                        .into_any_element()
                }
                MarkdownBlock::Blockquote(lines) => {
                    let joined = lines.join("\n");
                    div()
                        .px_3p5()
                        .py_2p5()
                        .rounded(radius_md())
                        .bg(palette.lg_surface)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .child(
                            div()
                                .pl_3()
                                .border_l_2()
                                .border_color(palette.prism_iris)
                                .text_sm()
                                .line_height(relative(1.58))
                                .text_color(palette.text_secondary)
                                .child(render_inline_markdown(
                                    &joined,
                                    tail_streaming,
                                    palette,
                                    mono_font,
                                )),
                        )
                        .into_any_element()
                }
                MarkdownBlock::HorizontalRule => div()
                    .my_1()
                    .w_full()
                    .h(px(1.0))
                    .bg(palette.border)
                    .into_any_element(),
                MarkdownBlock::Code {
                    lang,
                    code,
                    is_closed,
                } => {
                    let header_label = if lang.is_empty() {
                        "代码".to_string()
                    } else {
                        lang
                    };
                    let code_for_copy = code.clone();
                    let on_copy = on_action.clone();

                    div()
                        .p(px(1.0))
                        .rounded(radius_lg())
                        .bg(lg_specular_border_bg(palette))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .rounded(px(11.0))
                                .bg(palette.code_bg)
                                .overflow_hidden()
                                                    .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_t(px(11.0))
                                        .bg(palette.lg_surface)
                                        .border_b_1()
                                        .border_color(palette.border_subtle)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_full()
                                                        .bg(palette.lg_pill)
                                                        .border_1()
                                                        .border_color(palette.border_subtle)
                                                        .child(
                                                            div()
                                                                .w(px(5.0))
                                                                .h(px(5.0))
                                                                .rounded_full()
                                                                .bg(palette.prism_cyan),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(palette.text_secondary)
                                                                .child(header_label),
                                                        ),
                                                )
                                                .when(!is_closed && is_streaming, |this| {
                                                    this.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(palette.text_muted)
                                                            .child("输出中..."),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id(("copy-code-btn", m_idx * 1000 + b_idx))
                                                .px_2p5()
                                                .py_0p5()
                                                .rounded_full()
                                                .bg(palette.lg_pill)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .hover(|s| {
                                                    s.bg(palette.hover_bg)
                                                        .border_color(palette.border)
                                                        .text_color(palette.text_primary)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                code_for_copy.clone(),
                                                            ),
                                                        );
                                                        on_copy(
                                                            this,
                                                            ChatAction::CopyCode(
                                                                code_for_copy.clone(),
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .child(Icon::new(IconName::Copy).xsmall())
                                                        .child("复制"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .p_3()
                                        .font_family(mono_font.clone())
                                        .text_xs()
                                        .line_height(relative(1.58))
                                        .text_color(palette.text_primary)
                                        .child(code),
                                ),
                        )
                        .into_any_element()
                }
            }
        }))
}

fn parse_markdown_blocks(input: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut para_buf: Vec<&str> = Vec::new();
    let mut bullet_buf: Vec<BulletItem> = Vec::new();
    let mut numbered_buf: Vec<NumberedItem> = Vec::new();
    let mut quote_buf: Vec<String> = Vec::new();

    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();

    let flush_para = |buf: &mut Vec<&str>, out: &mut Vec<MarkdownBlock>| {
        if !buf.is_empty() {
            out.push(MarkdownBlock::Paragraph(buf.join("\n")));
            buf.clear();
        }
    };
    let flush_bullets = |buf: &mut Vec<BulletItem>, out: &mut Vec<MarkdownBlock>| {
        if !buf.is_empty() {
            out.push(MarkdownBlock::BulletList(std::mem::take(buf)));
        }
    };
    let flush_numbered = |buf: &mut Vec<NumberedItem>, out: &mut Vec<MarkdownBlock>| {
        if !buf.is_empty() {
            out.push(MarkdownBlock::NumberedList(std::mem::take(buf)));
        }
    };
    let flush_quote = |buf: &mut Vec<String>, out: &mut Vec<MarkdownBlock>| {
        if !buf.is_empty() {
            out.push(MarkdownBlock::Blockquote(std::mem::take(buf)));
        }
    };

    let flush_all = |para: &mut Vec<&str>,
                     bullets: &mut Vec<BulletItem>,
                     numbered: &mut Vec<NumberedItem>,
                     quote: &mut Vec<String>,
                     out: &mut Vec<MarkdownBlock>| {
        flush_para(para, out);
        flush_bullets(bullets, out);
        flush_numbered(numbered, out);
        flush_quote(quote, out);
    };

    for line in input.lines() {
        let trimmed = line.trim_start();

        // Fenced code blocks ```lang
        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push(MarkdownBlock::Code {
                    lang: std::mem::take(&mut code_lang),
                    code: std::mem::take(&mut code_buf),
                    is_closed: true,
                });
                in_code = false;
            } else {
                flush_all(
                    &mut para_buf,
                    &mut bullet_buf,
                    &mut numbered_buf,
                    &mut quote_buf,
                    &mut blocks,
                );
                code_lang = rest.trim().to_string();
                in_code = true;
            }
            continue;
        }

        if in_code {
            if !code_buf.is_empty() {
                code_buf.push('\n');
            }
            code_buf.push_str(line);
            continue;
        }

        // Blank line flushes current open block
        if trimmed.is_empty() {
            flush_all(
                &mut para_buf,
                &mut bullet_buf,
                &mut numbered_buf,
                &mut quote_buf,
                &mut blocks,
            );
            continue;
        }

        // Horizontal rule: --- / *** / ___
        if is_horizontal_rule(trimmed) {
            flush_all(
                &mut para_buf,
                &mut bullet_buf,
                &mut numbered_buf,
                &mut quote_buf,
                &mut blocks,
            );
            blocks.push(MarkdownBlock::HorizontalRule);
            continue;
        }

        // Headings: # / ## / ### / ####
        if let Some((level, heading_text)) = parse_heading_line(trimmed) {
            flush_all(
                &mut para_buf,
                &mut bullet_buf,
                &mut numbered_buf,
                &mut quote_buf,
                &mut blocks,
            );
            blocks.push(MarkdownBlock::Heading {
                level,
                text: heading_text.to_string(),
            });
            continue;
        }

        // Blockquotes: > ...
        if let Some(rest) = trimmed.strip_prefix('>') {
            flush_para(&mut para_buf, &mut blocks);
            flush_bullets(&mut bullet_buf, &mut blocks);
            flush_numbered(&mut numbered_buf, &mut blocks);
            let content = rest.strip_prefix(' ').unwrap_or(rest).to_string();
            quote_buf.push(content);
            continue;
        }

        // Bullet list items: - / * / + / •
        if let Some(item) = parse_bullet_line(line) {
            flush_para(&mut para_buf, &mut blocks);
            flush_numbered(&mut numbered_buf, &mut blocks);
            flush_quote(&mut quote_buf, &mut blocks);
            bullet_buf.push(item);
            continue;
        }

        // Numbered list items: 1. / 2. / 10)
        if let Some(item) = parse_numbered_line(line) {
            flush_para(&mut para_buf, &mut blocks);
            flush_bullets(&mut bullet_buf, &mut blocks);
            flush_quote(&mut quote_buf, &mut blocks);
            numbered_buf.push(item);
            continue;
        }

        // Regular paragraph line
        flush_bullets(&mut bullet_buf, &mut blocks);
        flush_numbered(&mut numbered_buf, &mut blocks);
        flush_quote(&mut quote_buf, &mut blocks);
        para_buf.push(line);
    }

    if in_code {
        blocks.push(MarkdownBlock::Code {
            lang: code_lang,
            code: code_buf,
            is_closed: false,
        });
    } else {
        flush_all(
            &mut para_buf,
            &mut bullet_buf,
            &mut numbered_buf,
            &mut quote_buf,
            &mut blocks,
        );
    }

    blocks
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => {
                    marker = Some(ch);
                    count = 1;
                }
                Some(m) if m == ch => count += 1,
                _ => return false,
            }
        } else {
            return false;
        }
    }
    count >= 3
}

fn parse_heading_line(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=4).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if let Some(after_space) = rest.strip_prefix(' ') {
            let text = after_space.trim();
            if !text.is_empty() {
                return Some((hashes, text));
            }
        }
    }
    None
}

fn parse_bullet_line(line: &str) -> Option<BulletItem> {
    let leading_spaces = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let trimmed = &line[leading_spaces..];
    let rest = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
        .or_else(|| trimmed.strip_prefix("• "))?;
    Some(BulletItem {
        indent: leading_spaces / 2,
        text: rest.to_string(),
    })
}

fn parse_numbered_line(line: &str) -> Option<NumberedItem> {
    let leading_spaces = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let trimmed = &line[leading_spaces..];
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len == 0 || digit_len > 4 {
        return None;
    }
    let after_digits = &trimmed[digit_len..];
    let rest = after_digits
        .strip_prefix(". ")
        .or_else(|| after_digits.strip_prefix(") "))?;
    Some(NumberedItem {
        indent: leading_spaces / 2,
        number: trimmed[..digit_len].to_string(),
        text: rest.to_string(),
    })
}

// ============================================================================
// Inline Markdown Parser (Streaming-Safe, Zero Flicker)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InlineKind {
    Bold,
    Italic,
    BoldItalic,
    Code,
    Strikethrough,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedInline {
    plain_text: String,
    spans: Vec<(Range<usize>, InlineKind)>,
}

fn parse_inline_spans(input: &str, is_streaming: bool) -> ParsedInline {
    let mut plain = String::with_capacity(input.len());
    let mut spans: Vec<(Range<usize>, InlineKind)> = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // 1. Escaped markdown punctuation (\*, \`, \_, \~, \[, \])
        if bytes[i] == b'\\' && i + 1 < len {
            let next = bytes[i + 1];
            if matches!(next, b'*' | b'`' | b'_' | b'~' | b'[' | b']' | b'\\') {
                plain.push(next as char);
                i += 2;
                continue;
            }
        }

        // 2. Inline code (`...` or ``...``)
        if bytes[i] == b'`' {
            let tick_count = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            let delim = &input[i..i + tick_count];
            let content_start = i + tick_count;
            if let Some(rel_end) = input[content_start..].find(delim) {
                let code_text = &input[content_start..content_start + rel_end];
                if !code_text.is_empty() {
                    let start = plain.len();
                    plain.push(' ');
                    plain.push_str(code_text);
                    plain.push(' ');
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Code));
                }
                i = content_start + rel_end + tick_count;
                continue;
            } else if is_streaming {
                // Gracefully render unclosed inline code during live streaming
                let rest = &input[content_start..];
                if !rest.is_empty() {
                    let start = plain.len();
                    plain.push(' ');
                    plain.push_str(rest);
                    plain.push(' ');
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Code));
                }
                break;
            }
        }

        // 3. Bold + Italic (***...***)
        if input[i..].starts_with("***") {
            let content_start = i + 3;
            if let Some(rel_end) = input[content_start..].find("***") {
                if rel_end > 0 {
                    let start = plain.len();
                    plain.push_str(&input[content_start..content_start + rel_end]);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::BoldItalic));
                    i = content_start + rel_end + 3;
                    continue;
                }
            } else if is_streaming {
                let rest = &input[content_start..];
                if !rest.is_empty() {
                    let start = plain.len();
                    plain.push_str(rest);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::BoldItalic));
                }
                break;
            }
        }

        // 4. Bold (**...**)
        if input[i..].starts_with("**") {
            let content_start = i + 2;
            if let Some(rel_end) = input[content_start..].find("**") {
                if rel_end > 0 {
                    let start = plain.len();
                    plain.push_str(&input[content_start..content_start + rel_end]);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Bold));
                    i = content_start + rel_end + 2;
                    continue;
                }
            } else if is_streaming {
                let rest = &input[content_start..];
                if !rest.is_empty() {
                    let start = plain.len();
                    plain.push_str(rest);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Bold));
                }
                break;
            }
        }

        // 5. Strikethrough (~~...~~)
        if input[i..].starts_with("~~") {
            let content_start = i + 2;
            if let Some(rel_end) = input[content_start..].find("~~") {
                if rel_end > 0 {
                    let start = plain.len();
                    plain.push_str(&input[content_start..content_start + rel_end]);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Strikethrough));
                    i = content_start + rel_end + 2;
                    continue;
                }
            } else if is_streaming {
                let rest = &input[content_start..];
                if !rest.is_empty() {
                    let start = plain.len();
                    plain.push_str(rest);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Strikethrough));
                }
                break;
            }
        }

        // 6. Markdown links [label](url)
        if bytes[i] == b'[' {
            if let Some(close_bracket) = input[i + 1..].find(']') {
                let label_end = i + 1 + close_bracket;
                if label_end + 1 < len && bytes[label_end + 1] == b'(' {
                    if let Some(close_paren) = input[label_end + 2..].find(')') {
                        let label = &input[i + 1..label_end];
                        if !label.is_empty() {
                            let start = plain.len();
                            plain.push_str(label);
                            let end = plain.len();
                            spans.push((start..end, InlineKind::Link));
                        }
                        i = label_end + 2 + close_paren + 1;
                        continue;
                    } else if is_streaming {
                        let label = &input[i + 1..label_end];
                        if !label.is_empty() {
                            let start = plain.len();
                            plain.push_str(label);
                            let end = plain.len();
                            spans.push((start..end, InlineKind::Link));
                        }
                        break;
                    }
                }
            }
        }

        // 7. Italic (*...*) — require non-whitespace after opening *
        if bytes[i] == b'*' && (i + 1 < len && bytes[i + 1] != b'*' && !bytes[i + 1].is_ascii_whitespace()) {
            let content_start = i + 1;
            if let Some(rel_end) = find_single_delim(&input[content_start..], b'*') {
                if rel_end > 0 {
                    let start = plain.len();
                    plain.push_str(&input[content_start..content_start + rel_end]);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Italic));
                    i = content_start + rel_end + 1;
                    continue;
                }
            } else if is_streaming {
                let rest = &input[content_start..];
                if !rest.is_empty() {
                    let start = plain.len();
                    plain.push_str(rest);
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Italic));
                }
                break;
            }
        }

        // 8. Underscore italic (_..._) — avoid matching snake_case identifiers
        if bytes[i] == b'_' {
            let prev_is_word = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let next_ok = i + 1 < len && bytes[i + 1] != b'_' && !bytes[i + 1].is_ascii_whitespace();
            if !prev_is_word && next_ok {
                let content_start = i + 1;
                if let Some(rel_end) = find_closing_underscore(&input[content_start..]) {
                    if rel_end > 0 {
                        let start = plain.len();
                        plain.push_str(&input[content_start..content_start + rel_end]);
                        let end = plain.len();
                        spans.push((start..end, InlineKind::Italic));
                        i = content_start + rel_end + 1;
                        continue;
                    }
                }
            }
        }

        // Default: copy next UTF-8 char verbatim
        let ch = input[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }

    ParsedInline {
        plain_text: plain,
        spans,
    }
}

fn find_single_delim(s: &str, delim: u8) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == delim {
            let next_same = idx + 1 < bytes.len() && bytes[idx + 1] == delim;
            let prev_ws = idx > 0 && bytes[idx - 1].is_ascii_whitespace();
            if !next_same && !prev_ws {
                return Some(idx);
            }
        }
        idx += 1;
    }
    None
}

fn find_closing_underscore(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    for idx in 0..bytes.len() {
        if bytes[idx] == b'_' {
            let prev_ws = idx > 0 && bytes[idx - 1].is_ascii_whitespace();
            let next_word = idx + 1 < bytes.len()
                && (bytes[idx + 1].is_ascii_alphanumeric() || bytes[idx + 1] == b'_');
            if !prev_ws && !next_word {
                return Some(idx);
            }
        }
    }
    None
}

fn render_inline_markdown(
    input: &str,
    is_streaming: bool,
    palette: &PiPalette,
    mono_font: &SharedString,
) -> StyledText {
    let parsed = parse_inline_spans(input, is_streaming);
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(parsed.spans.len());
    let mut font_overrides: Vec<(Range<usize>, SharedString)> = Vec::new();

    let code_fg = if palette.is_dark {
        palette.prism_cyan
    } else {
        palette.prism_cobalt
    };
    let code_bg = if palette.is_dark {
        hsla(210.0 / 360.0, 0.45, 0.55, 0.16)
    } else {
        hsla(215.0 / 360.0, 0.65, 0.48, 0.12)
    };

    for (range, kind) in parsed.spans {
        if range.is_empty() {
            continue;
        }
        let style = match kind {
            InlineKind::Bold => HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                color: Some(palette.text_primary),
                ..Default::default()
            },
            InlineKind::Italic => HighlightStyle {
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
            InlineKind::BoldItalic => HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                font_style: Some(FontStyle::Italic),
                color: Some(palette.text_primary),
                ..Default::default()
            },
            InlineKind::Code => {
                font_overrides.push((range.clone(), mono_font.clone()));
                HighlightStyle {
                    color: Some(code_fg),
                    background_color: Some(code_bg),
                    ..Default::default()
                }
            }
            InlineKind::Strikethrough => HighlightStyle {
                color: Some(palette.text_muted),
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(palette.text_muted),
                }),
                ..Default::default()
            },
            InlineKind::Link => HighlightStyle {
                color: Some(palette.accent),
                underline: Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(palette.accent),
                    wavy: false,
                }),
                ..Default::default()
            },
        };
        highlights.push((range, style));
    }

    let mut styled = StyledText::new(parsed.plain_text);
    if !highlights.is_empty() {
        styled = styled.with_highlights(highlights);
    }
    if !font_overrides.is_empty() {
        styled = styled.with_font_family_overrides(font_overrides);
    }
    styled
}

#[cfg(test)]
mod tests {
    use super::{parse_inline_spans, parse_markdown_blocks, InlineKind, MarkdownBlock};

    #[test]
    fn parses_blocks_headings_lists_quotes_hr_and_code() {
        let md = "\
# 主标题
## 次标题
普通段落包含 **加粗** 与 `code`。

- 第一项
  - 嵌套项
• 圆点项

1. 步骤一
2. 步骤二

> 引用内容第一行
> 引用内容第二行

---

```rust
fn main() {}
```";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 8);
        assert!(matches!(&blocks[0], MarkdownBlock::Heading { level: 1, text } if text == "主标题"));
        assert!(matches!(&blocks[1], MarkdownBlock::Heading { level: 2, text } if text == "次标题"));
        assert!(matches!(&blocks[2], MarkdownBlock::Paragraph(_)));
        assert!(matches!(&blocks[3], MarkdownBlock::BulletList(items) if items.len() == 3 && items[1].indent == 1));
        assert!(matches!(&blocks[4], MarkdownBlock::NumberedList(items) if items.len() == 2 && items[0].number == "1"));
        assert!(matches!(&blocks[5], MarkdownBlock::Blockquote(lines) if lines.len() == 2));
        assert!(matches!(&blocks[6], MarkdownBlock::HorizontalRule));
        assert!(matches!(
            &blocks[7],
            MarkdownBlock::Code { lang, code, is_closed: true }
            if lang == "rust" && code == "fn main() {}"
        ));
    }

    #[test]
    fn parses_unclosed_code_block_during_streaming() {
        let md = "正在输出：\n```ts\nconst x = 1;";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(
            &blocks[1],
            MarkdownBlock::Code { lang, code, is_closed: false }
            if lang == "ts" && code == "const x = 1;"
        ));
    }

    #[test]
    fn parses_inline_markdown_and_streaming_unclosed_tokens() {
        let parsed = parse_inline_spans(
            "使用 **Liquid Glass** 和 `chat_view.rs` 来 *优化* [文档](https://example.com) ~~旧版~~",
            false,
        );
        assert_eq!(
            parsed.plain_text,
            "使用 Liquid Glass 和  chat_view.rs  来 优化 文档 旧版"
        );
        assert_eq!(parsed.spans.len(), 5);
        assert_eq!(parsed.spans[0].1, InlineKind::Bold);
        assert_eq!(parsed.spans[1].1, InlineKind::Code);
        assert_eq!(parsed.spans[2].1, InlineKind::Italic);
        assert_eq!(parsed.spans[3].1, InlineKind::Link);
        assert_eq!(parsed.spans[4].1, InlineKind::Strikethrough);

        // Snake_case identifiers must NOT be misparsed as underscore italics
        let snake = parse_inline_spans("调用 render_chat_view 函数", false);
        assert_eq!(snake.plain_text, "调用 render_chat_view 函数");
        assert!(snake.spans.is_empty());

        // Unclosed **bold and `code during live streaming must not flicker raw delimiters
        let streaming_bold = parse_inline_spans("正在输出 **重要内容", true);
        assert_eq!(streaming_bold.plain_text, "正在输出 重要内容");
        assert_eq!(streaming_bold.spans.len(), 1);
        assert_eq!(streaming_bold.spans[0].1, InlineKind::Bold);

        let streaming_code = parse_inline_spans("运行 `cargo test", true);
        assert_eq!(streaming_code.plain_text, "运行  cargo test ");
        assert_eq!(streaming_code.spans.len(), 1);
        assert_eq!(streaming_code.spans[0].1, InlineKind::Code);
    }
}
