use std::cell::{Ref, RefCell, RefMut};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::RiftAgentApp;

use super::theme::{radius_lg, radius_md, radius_pill, radius_sm, PiPalette, CHAT_MAX_WIDTH};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Done,
    Error,
    /// The turn ended while the tool was still running — an abort, a killed
    /// child, a dropped `tool_execution_end`. Nothing will ever close the card,
    /// so it must stop claiming to be in flight.
    Interrupted,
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

/// One thing the assistant did inside a run, in the order it happened.
///
/// A run that calls a tool is several assistant messages in pi's history:
/// think, call, read the result, think again. Giving each message its own row
/// drew a slab per step -- seven commands became seven two-line entries with
/// the same shape. A row now groups the steps of one run, so the transcript
/// keeps one entry per prompt.
#[derive(Clone, Debug)]
pub enum TurnStep {
    Thinking(ThinkingBlock),
    Tool(ToolCallItem),
}

impl TurnStep {
    pub fn as_tool(&self) -> Option<&ToolCallItem> {
        match self {
            TurnStep::Tool(tc) => Some(tc),
            TurnStep::Thinking(_) => None,
        }
    }
}

/// The tool step with this id, if this run recorded one.
pub(crate) fn tool_step_mut<'a>(
    steps: &'a mut [TurnStep],
    id: &str,
) -> Option<&'a mut ToolCallItem> {
    steps.iter_mut().find_map(|step| match step {
        TurnStep::Tool(tc) if tc.id == id => Some(tc),
        _ => None,
    })
}

/// The tool step for `id`, created as a running placeholder when missing.
pub(crate) fn add_tool_step<'a>(
    steps: &'a mut Vec<TurnStep>,
    id: &str,
    name: &str,
) -> &'a mut ToolCallItem {
    let mut index = steps
        .iter()
        .position(|step| matches!(step, TurnStep::Tool(tc) if tc.id == id));
    if index.is_none() {
        steps.push(TurnStep::Tool(ToolCallItem {
            id: id.to_string(),
            name: name.to_string(),
            args_summary: String::new(),
            args_pretty: String::new(),
            output: String::new(),
            duration_ms: None,
            status: ToolStatus::Running,
            expanded: false,
        }));
        index = Some(steps.len() - 1);
    }
    match steps.get_mut(index.unwrap_or_default()) {
        Some(TurnStep::Tool(tc)) => tc,
        _ => unreachable!("the tool step was found or just pushed"),
    }
}

/// Record a call the agent is about to execute.
pub(crate) fn upsert_tool_step(
    steps: &mut Vec<TurnStep>,
    id: &str,
    name: &str,
    args_summary: String,
    args_pretty: String,
) {
    if tool_step_mut(steps, id).is_some() {
        let tc = add_tool_step(steps, id, name);
        tc.name = name.to_string();
        tc.args_summary = args_summary;
        tc.args_pretty = args_pretty;
        tc.status = ToolStatus::Running;
        return;
    }
    // The streamed placeholder never received the final id (e.g. after a
    // dropped tool_call_end): upgrade it in place instead of appending a
    // duplicate row.
    let placeholder = steps.iter_mut().find_map(|step| match step {
        TurnStep::Tool(tc)
            if tc.name == name
                && tc.status == ToolStatus::Running
                && tc.output.is_empty()
                && tc.args_summary.is_empty() =>
        {
            Some(tc)
        }
        _ => None,
    });
    if let Some(tc) = placeholder {
        tc.id = id.to_string();
        tc.args_summary = args_summary;
        tc.args_pretty = args_pretty;
        return;
    }
    let tc = add_tool_step(steps, id, name);
    tc.args_summary = args_summary;
    tc.args_pretty = args_pretty;
}

/// Now, in the same unit the stored messages carry.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Debug)]
pub enum ChatItem {
    User {
        #[allow(dead_code)]
        id: String,
        text: String,
        /// Images pasted with this prompt. Empty for a plain text message, and
        /// for a reloaded history written by a client that had no image path.
        images: Vec<Arc<Image>>,
        timestamp: Option<String>,
    },
    Assistant {
        id: String,
        /// Everything that happened before the answer, in order.
        steps: Vec<TurnStep>,
        text: String,
        is_streaming: bool,
        /// When the run's first step arrived: the run's clock.
        started_ms: i64,
        /// Set when the run stops; `None` while it is still going.
        ended_ms: Option<i64>,
        /// A finished run keeps one header line and unfolds on a click.
        expanded: bool,
    },
    SystemNotice {
        #[allow(dead_code)]
        id: String,
        text: String,
        is_error: bool,
    },
}

#[derive(Clone, Debug)]
pub enum ChatAction {
    /// Unfold the steps of a run (the answer stays visible either way).
    ToggleRun(String),
    /// A run can think more than once, so the step says which thought.
    ToggleThinking {
        message_id: String,
        step_index: usize,
    },
    ToggleToolCall {
        message_id: String,
        tool_id: String,
    },
    CopyCode(String),
    CopyMessage(String),
    QuickPrompt(String),
}

/// A tab's transcript rows, in a cell the virtual list can reach.
///
/// The list renders a row from a `'static` closure, which means it cannot
/// borrow the app's transcript, and the app cannot be read while it is being
/// updated — so the rows live here, behind a handle the list owns. The handle
/// is shared rather than copied: a long session holds megabytes of tool output,
/// and a per-frame copy to feed the list would cost more than drawing it.
#[derive(Clone, Default)]
pub(crate) struct Transcript(Rc<RefCell<Vec<ChatItem>>>);

impl Transcript {
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    pub fn push(&self, item: ChatItem) {
        self.0.borrow_mut().push(item);
    }

    /// Swap the whole transcript (a reload hands over the authoritative one).
    pub fn replace(&self, items: Vec<ChatItem>) {
        *self.0.borrow_mut() = items;
    }

    pub fn borrow(&self) -> Ref<'_, Vec<ChatItem>> {
        self.0.borrow()
    }

    /// Held across a whole handler when the stream keeps rewriting one bubble;
    /// callers clone the handle first so the guard borrows nothing from the tab.
    pub fn borrow_mut(&self) -> RefMut<'_, Vec<ChatItem>> {
        self.0.borrow_mut()
    }
}

pub struct ChatViewProps<'a> {
    /// The rows the list draws, shared with the owning tab.
    pub messages: Transcript,
    /// The tab is still reading this session off disk, so an empty transcript
    /// means "not yet" rather than "nothing here".
    pub loading: bool,
    /// Speed of the reply that is streaming right now, `≈136 tok/s`, or nothing
    /// before there is enough of it to divide. The composer shows the last
    /// finished reply instead: this number exists only while it is true.
    pub live_speed: Option<String>,
    /// Only for row listeners: the rows themselves come from `messages`.
    pub app: Entity<RiftAgentApp>,
    pub scroller: Entity<MessageScrollerState>,
    pub workspace_name: &'a str,
    pub model_label: &'a str,
}

/// How much of a turn's thinking shows before it has to be asked for.
const THINKING_PREVIEW_CHARS: usize = 320;

/// How tall one expanded tool body may get before it scrolls inside itself.
/// A `bash` call can print thousands of lines; without a cap, expanding one
/// pushed every later turn off the screen, and the list's own scrollbar then
/// had no useful ratio left. Tall enough for a stack trace, short enough that
/// the turn below stays visible.
const EXPANDED_BODY_MAX_HEIGHT: f32 = 360.0;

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

/// What the transcript list has to do when a session's length changed.
///
/// The list owns its row measurements, so the app can only report what
/// happened. Kept pure so the rule is testable without a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListSync {
    /// Same tab, same length: the list already matches the transcript.
    Keep,
    /// Rewind and start over. A tab switch moves every row, and a shrink moves
    /// the rows that survive, so neither leaves a usable offset behind.
    Reset,
    /// Append this many rows to the tail.
    Append(usize),
}

pub(crate) fn list_sync(current: usize, wanted: usize, switched: bool) -> ListSync {
    if switched || current > wanted {
        ListSync::Reset
    } else if current < wanted {
        ListSync::Append(wanted - current)
    } else {
        ListSync::Keep
    }
}

pub fn render_chat_view(
    props: ChatViewProps<'_>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let mono_font = cx.theme().mono_font_family.clone();
    // An empty session has no rows to virtualize, and the welcome cards have to
    // be centered against the whole viewport rather than inside a row.
    let is_empty = props.messages.is_empty();

    // The list pads the first and last row itself so its scroll extent covers
    // its own furniture, which means the room around the transcript travels as
    // list padding instead of a wrapper's.
    let mut list_padding = div().px_6().py_7();
    let list_style = list_padding.style().clone();

    // Every row is a full-width wrapper, so the column's width has to be a row
    // style; the list would otherwise hand it back to the viewport. The gap
    // between rows is the list's own, so no padding here -- on the last row it
    // would land on top of the list's bottom inset.
    let mut row_layout = div().max_w(px(CHAT_MAX_WIDTH)).mx_auto();
    let row_style = row_layout.style().clone();

    let mut jump_button = div()
        .bg(palette.elevated_bg)
        .border_color(palette.border_strong)
        .text_color(palette.text_secondary);
    let jump_button_style = jump_button.style().clone();

    let app_bg = palette.app_bg;
    let row_palette = palette;
    let body: AnyElement = if is_empty {
        if props.loading {
            render_loading_state(&palette).into_any_element()
        } else {
            render_empty_state(
                props.workspace_name,
                props.model_label,
                &palette,
                &props.app,
                window,
            )
            .into_any_element()
        }
    } else {
        let entity = props.app.clone();
        let transcript = props.messages.clone();
        MessageScroller::new(
            "chat-transcript",
            props.scroller.clone(),
            move |index, window, _cx| {
                // Borrowed per call, not snapshotted: a streaming row changes
                // between frames and the list only asks for the rows it is
                // about to lay out.
                let rows = transcript.borrow();
                match rows.get(index) {
                    Some(item) => render_chat_item(
                        index,
                        item,
                        &row_palette,
                        &mono_font,
                        &entity,
                        window,
                        props.live_speed.as_deref(),
                    ),
                    None => div().into_any_element(),
                }
            },
        )
        .with_jump_button_label("回到底部")
        .with_bottom_fade(app_bg)
        .with_jump_button_style(jump_button_style)
        .with_list_style(list_style)
        .with_row_style(row_style)
        .into_any_element()
    };

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(app_bg)
        .child(body)
}

/// What a tab draws while its transcript is still being read.
///
/// A switch clears the pane before the new rows exist, and an empty pane says
/// nothing about whether work is happening -- it reads as a hang. Bars in the
/// shape of a turn give the wait a frame, and the pulse keeps it from looking
/// like a screenshot of one.
fn render_loading_state(palette: &PiPalette) -> impl IntoElement {
    let bar = |width: Length, height: f32| {
        div()
            .h(px(height))
            .w(width)
            .rounded(px(height / 2.0))
            .bg(palette.pill_bg)
    };
    let group = |header: Length, first: Length, second: Length| {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(bar(header, 12.0))
            .child(bar(first, 13.0))
            .child(bar(second, 13.0))
    };

    let skeleton = div().flex_1().min_h_0().w_full().pt(px(56.0)).px_6().child(
        div()
            // The bars below are relative widths, so this column needs a
            // definite width of its own or they resolve against nothing.
            .w_full()
            .max_w(px(CHAT_MAX_WIDTH))
            .mx_auto()
            .flex()
            .flex_col()
            .gap_7()
            .child(group(
                px(132.0).into(),
                relative(0.96).into(),
                relative(0.71).into(),
            ))
            .child(group(
                px(96.0).into(),
                relative(0.88).into(),
                relative(0.52).into(),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child("正在载入会话…"),
            ),
    );

    skeleton.with_animation(
        "session-loading",
        Animation::new(std::time::Duration::from_millis(1200))
            .repeat()
            .with_max_fps(30.0),
        // Triangle wave: 0 -> 1 -> 0, so the loop has no visible seam.
        |this, delta| this.opacity(0.45 + 0.45 * (1.0 - (2.0 * delta - 1.0).abs())),
    )
}

fn render_empty_state(
    workspace_name: &str,
    model_label: &str,
    palette: &PiPalette,
    entity: &Entity<RiftAgentApp>,
    window: &mut Window,
) -> impl IntoElement {
    let render_chip = |idx: usize,
                       title: &'static str,
                       desc: &'static str,
                       prompt: &'static str,
                       window: &mut Window| {
        let prompt_str = prompt.to_string();
        let on_pick = dispatch;
        div()
            .id(("quick-prompt-chip", idx))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .px_4()
            .py_3()
            .rounded(radius_lg())
            .bg(palette.card_bg)
            .border_1()
            .border_color(palette.border)
            .shadow_xs()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .hover(|s| {
                s.bg(palette.surface_subtle)
                    .border_color(palette.border_strong)
            })
            .on_click(window.listener_for(entity, move |this, _, window, cx| {
                on_pick(
                    this,
                    ChatAction::QuickPrompt(prompt_str.clone()),
                    window,
                    cx,
                );
            }))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.text_primary)
                    .truncate()
                    .child(title),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .truncate()
                    .child(desc),
            )
    };

    div()
        .w_full()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .py_12()
        .child(
            div()
                .w_full()
                .max_w(px(620.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(24.0))
                // Workspace + Model subtle pill badge
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1()
                        .rounded(radius_pill())
                        .bg(palette.pill_bg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded_full()
                                .bg(palette.accent),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text_primary)
                                .child(workspace_name.to_string()),
                        )
                        .child(div().text_xs().text_color(palette.text_muted).child("·"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.text_secondary)
                                .child(model_label.to_string()),
                        ),
                )
                // Calm editorial headline + subtitle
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
                                .child("在下方输入任务，使用 / 唤起命令，使用 @ 引用工作区文件"),
                        ),
                )
                // 2x2 Quick-start prompt cards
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
                                    window,
                                ))
                                .child(render_chip(
                                    1,
                                    QUICK_PROMPTS[1].0,
                                    QUICK_PROMPTS[1].1,
                                    QUICK_PROMPTS[1].2,
                                    window,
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
                                    window,
                                ))
                                .child(render_chip(
                                    3,
                                    QUICK_PROMPTS[3].0,
                                    QUICK_PROMPTS[3].1,
                                    QUICK_PROMPTS[3].2,
                                    window,
                                )),
                        ),
                ),
        )
}

/// Hand a click from a virtualized row back to the app.
///
/// `MessageScroller` builds rows from a `'static` closure, which has no
/// `Context<RiftAgentApp>` to attach a listener to; `Window::listener_for`
/// recovers one when the event fires.
fn dispatch(
    app: &mut RiftAgentApp,
    action: ChatAction,
    window: &mut Window,
    cx: &mut Context<RiftAgentApp>,
) {
    app.handle_chat_action(action, window, cx);
}

#[allow(clippy::too_many_arguments)]
fn render_chat_item(
    m_idx: usize,
    item: &ChatItem,
    palette: &PiPalette,
    mono_font: &SharedString,
    entity: &Entity<RiftAgentApp>,
    window: &mut Window,
    live_speed: Option<&str>,
) -> AnyElement {
    match item {
        ChatItem::User {
            text,
            images,
            timestamp,
            ..
        } => {
            let text_for_copy = text.clone();
            let on_copy = dispatch;
            let group_name: SharedString = format!("user-msg-{}", m_idx).into();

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
                        // A picture is shown at the size the user pasted it, not as
                        // a filename: they pasted it to show that image.
                        .when(!images.is_empty(), |this| {
                            this.child(div().flex().flex_wrap().justify_end().gap_1().children(
                                images.iter().map(|image| {
                                    div()
                                        .w(px(160.0))
                                        .h(px(160.0))
                                        .rounded(radius_md())
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .child(
                                            img(image.clone())
                                                .w_full()
                                                .h_full()
                                                .object_fit(ObjectFit::Cover),
                                        )
                                }),
                            ))
                        })
                        // Right-aligned calm neutral user message card
                        .when(!text.trim().is_empty(), |this| {
                            this.child(
                                div()
                                    .rounded(radius_lg())
                                    .bg(palette.user_card_bg)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .px_4()
                                    .py_2p5()
                                    .text_sm()
                                    .line_height(relative(1.58))
                                    .text_color(palette.text_primary)
                                    .child(text.clone()),
                            )
                        })
                        // Subtle timestamp + hover-revealed ghost actions
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap_1p5()
                                .px_1()
                                // Nothing to copy from an image-only bubble.
                                .when(!text.trim().is_empty(), |this| {
                                    this.child(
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
                                                    .rounded(radius_sm())
                                                    .text_xs()
                                                    .text_color(palette.text_muted)
                                                    .cursor_pointer()
                                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                        cx.stop_propagation();
                                                    })
                                                    .hover(|s| {
                                                        s.bg(palette.hover_bg)
                                                            .text_color(palette.text_primary)
                                                    })
                                                    .on_click(window.listener_for(
                                                        entity,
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
                                                            .child(
                                                                Icon::new(IconName::Copy).xsmall(),
                                                            )
                                                            .child("复制"),
                                                    ),
                                            ),
                                    )
                                })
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
                .rounded(radius_md())
                .bg(palette.surface_subtle)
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
            steps,
            text,
            is_streaming,
            started_ms,
            ended_ms,
            expanded,
        } => {
            let msg_id_run = id.clone();
            let text_for_copy = text.clone();
            let on_toggle_run = dispatch;
            let on_copy_msg = dispatch;
            let asst_group: SharedString = format!("asst-msg-{}", m_idx).into();
            let tool_count = steps.iter().filter(|s| s.as_tool().is_some()).count();
            let elapsed = (*ended_ms).unwrap_or_else(now_ms) - *started_ms;

            div()
                .group(asst_group.clone())
                .flex()
                .flex_col()
                .gap_2p5()
                .w_full()
                // A run of tools is one entry, not one entry per command. The
                // header says what the run did and how long it took, so a
                // seven-step turn is one line in a finished transcript.
                .when(!steps.is_empty(), |this| {
                    this.child(
                        // The whole line is a target, but the highlight is a pill
                        // around the label: a fill across the row read as a table
                        // row that had lost its columns, and it only appeared
                        // under the pointer, so it looked like a glitch. The pill
                        // hovers itself -- a group on the row does not reach it,
                        // because the message already claims that slot.
                        div()
                            .id(("run-toggle", m_idx))
                            .flex()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(window.listener_for(entity, move |this, _, window, cx| {
                                on_toggle_run(
                                    this,
                                    ChatAction::ToggleRun(msg_id_run.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .py_1()
                                    .rounded(radius_md())
                                    .hover(|s| s.bg(palette.hover_bg))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_secondary)
                                            .child(run_summary(steps, tool_count, elapsed)),
                                    )
                                    // The expand mark trails the label. Leading it
                                    // pushed the summary half a character right of
                                    // the steps it unfolds, so a header and the
                                    // block it opened never shared a left edge.
                                    .child(
                                        Icon::new(if *expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .xsmall()
                                        .text_color(palette.text_muted),
                                    ),
                            ),
                    )
                })
                .when(*expanded && !steps.is_empty(), |this| {
                    this.child(div().flex().flex_col().gap_2().pl_2().children(
                        steps.iter().enumerate().map(|(s_idx, step)| {
                            match step {
                                TurnStep::Thinking(tb) => render_thinking_block(
                                    m_idx, s_idx, id, tb, palette, entity, window,
                                ),
                                TurnStep::Tool(tc) => render_tool_call_card(
                                    m_idx, s_idx, id, tc, palette, mono_font, entity, window,
                                )
                                .into_any_element(),
                            }
                        }),
                    ))
                })
                // Real Streaming Markdown response
                .when(!text.is_empty(), |this| {
                    this.child(render_markdown_blocks(
                        m_idx,
                        text,
                        *is_streaming,
                        palette,
                        mono_font,
                        entity,
                        window,
                    ))
                })
                // Hover-revealed message actions (ghost buttons)
                .when(!*is_streaming && !text.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .opacity(0.0)
                            .group_hover(asst_group, |s| s.opacity(1.0))
                            .child(
                                div()
                                    .id(("asst-copy", m_idx))
                                    .px_2()
                                    .py_1()
                                    .rounded(radius_sm())
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .hover(|s| {
                                        s.bg(palette.hover_bg).text_color(palette.text_primary)
                                    })
                                    .on_click(window.listener_for(
                                        entity,
                                        move |this, _, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                text_for_copy.clone(),
                                            ));
                                            on_copy_msg(
                                                this,
                                                ChatAction::CopyMessage(text_for_copy.clone()),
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
                })
                // Subtle streaming indicator
                .when(*is_streaming, |this| {
                    this.child(render_streaming_indicator(
                        palette,
                        &streaming_label(text, steps),
                        live_speed,
                    ))
                })
                .into_any_element()
        }
    }
}

/// What a run did, in the width of the header line.
///
/// It counts by kind rather than listing every command: the list is one click
/// away, and the line has to stay a line.
fn run_summary(steps: &[TurnStep], tool_count: usize, elapsed_ms: i64) -> String {
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for step in steps {
        if let TurnStep::Tool(tc) = step {
            let kind = tool_kind(&tc.name).to_string();
            match kinds.iter_mut().find(|(name, _)| *name == kind) {
                Some((_, count)) => *count += 1,
                None => kinds.push((kind, 1)),
            }
        }
    }
    let mut parts: Vec<String> = kinds
        .iter()
        .take(3)
        .map(|(kind, count)| format!("{} 个{}", count, kind))
        .collect();
    if kinds.len() > 3 {
        let rest: usize = kinds.iter().skip(3).map(|(_, count)| count).sum();
        parts.push(format!("{} 个其他", rest));
    }
    if tool_count == 0 {
        // Nothing ran yet: the run is still thinking, and saying so is the
        // whole of what happened.
        return if elapsed_ms > 0 {
            format!("思考 · 用时 {}", format_elapsed(elapsed_ms))
        } else {
            "思考".to_string()
        };
    }
    if elapsed_ms > 0 {
        parts.push(format!("用时 {}", format_elapsed(elapsed_ms)));
    }
    parts.join(" · ")
}

fn tool_kind(name: &str) -> &str {
    match name {
        "bash" | "shell" => "命令",
        "rg" | "grep" | "search" | "glob" => "搜索",
        "read" | "view" | "cat" => "读取",
        "edit" | "write" | "patch" => "编辑",
        other => other,
    }
}

fn format_elapsed(ms: i64) -> String {
    if ms < 1000 {
        return format!("{} 毫秒", ms.max(0));
    }
    let secs = ms / 1000;
    if secs < 60 {
        return format!("{} 秒", secs);
    }
    format!("{} 分 {:02} 秒", secs / 60, secs % 60)
}

/// Thinking is prose, not a card. A bordered box per turn read as a second kind
/// of tool step, so a long run looked like a stack of identical slabs.
#[allow(clippy::too_many_arguments)]
fn render_thinking_block(
    m_idx: usize,
    step_index: usize,
    message_id: &str,
    tb: &ThinkingBlock,
    palette: &PiPalette,
    entity: &Entity<RiftAgentApp>,
    window: &mut Window,
) -> AnyElement {
    // `ThinkingStart` opens a block before any text exists. An empty one that
    // has stopped is nothing that happened.
    if tb.text.is_empty() && !tb.is_streaming {
        return div().into_any_element();
    }
    let label = if tb.is_streaming {
        "思考中".to_string()
    } else if let Some(secs) = tb.duration_secs {
        format!("思考了 {:.1} 秒", secs)
    } else {
        "思考".to_string()
    };
    // A turn can think for a thousand tokens; all of it pushes the answer off
    // screen, so the opening lines stand in until somebody asks for the rest.
    let long = tb.text.chars().count() > THINKING_PREVIEW_CHARS;
    let shown: String = if tb.expanded || !long {
        tb.text.clone()
    } else {
        let mut cut: String = tb.text.chars().take(THINKING_PREVIEW_CHARS).collect();
        cut.push('\u{2026}');
        cut
    };
    let thinking_id = message_id.to_string();

    div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(palette.text_muted)
                .child(
                    div()
                        .w(px(5.0))
                        .h(px(5.0))
                        .rounded_full()
                        .bg(if tb.is_streaming {
                            palette.streaming_green
                        } else {
                            palette.border_strong
                        }),
                )
                .child(div().child(label))
                .when(long, |this| {
                    this.child(
                        div()
                            .id(("thinking-toggle", m_idx * 1000 + step_index))
                            .px_1()
                            .rounded(radius_sm())
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.hover_bg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(window.listener_for(entity, move |this, _, window, cx| {
                                dispatch(
                                    this,
                                    ChatAction::ToggleThinking {
                                        message_id: thinking_id.clone(),
                                        step_index,
                                    },
                                    window,
                                    cx,
                                );
                            }))
                            .child(if tb.expanded { "收起" } else { "展开" }),
                    )
                }),
        )
        .when(!shown.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .line_height(relative(1.65))
                    .text_color(palette.text_secondary)
                    .child(shown),
            )
        })
        .into_any_element()
}

/// How long a tool name may get before the pill stops being a pill.
const STREAMING_TOOL_NAME_MAX: usize = 18;

/// What is actually happening while the turn runs.
///
/// Every label is a claim about the events already received, not a guess about
/// the model. "正在思考中" used to cover both "reasoning is arriving" and "the
/// request is out and nothing has come back", so a model with thinking
/// switched off -- or one that had already finished thinking -- sat under a
/// label describing work it was not doing, and the line looked frozen while
/// tokens were plainly being written.
fn streaming_label(text: &str, steps: &[TurnStep]) -> String {
    let running = steps
        .iter()
        .rev()
        .find_map(|step| step.as_tool())
        .filter(|tc| matches!(tc.status, ToolStatus::Running));
    if let Some(tc) = running {
        // The tool row already says 运行中; this says why no text arrives, and
        // a slow command can hold the turn for minutes. Naming the kind is what
        // separates "waiting on bash" from "the client died".
        let kind = streaming_tool_name(&tc.name);
        if kind.chars().count() > STREAMING_TOOL_NAME_MAX {
            // The truncation already ends in an ellipsis; a second one reads as
            // a stutter.
            return format!("正在执行 {}", truncate_chars(kind, STREAMING_TOOL_NAME_MAX));
        }
        return format!("正在执行 {kind}...");
    }
    match steps.last() {
        // Reasoning tokens are arriving right now: the one case where the model
        // is genuinely thinking.
        Some(TurnStep::Thinking(tb)) if tb.is_streaming => "模型正在思考...".to_string(),
        // Thinking is over, so an answer (or a tool call) is what is being
        // written -- not more thinking.
        Some(TurnStep::Thinking(_)) => "模型正在生成回复...".to_string(),
        // Between steps the next thing to arrive is the model's own output.
        _ if !text.trim().is_empty() => "模型正在生成回复...".to_string(),
        // Nothing has come back at all: the request is out, the first token is
        // not. Calling that "thinking" claimed a stage the client cannot see.
        _ => "等待模型响应...".to_string(),
    }
}

/// The pill's name for a running tool.
///
/// `tool_kind` turns `bash` into 命令. An MCP tool arrives as
/// `mcp__server__method`, and the server is the part that says where the time
/// is going; the method name only crowds the pill.
fn streaming_tool_name(name: &str) -> &str {
    if let Some(rest) = name.strip_prefix("mcp__") {
        if let Some((server, _)) = rest.split_once("__") {
            return server;
        }
    }
    tool_kind(name)
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Calm, restrained streaming indicator.
///
/// The speed rides here rather than in the composer: this is the line the user
/// stares at while nothing is arriving, and it is the only place a number for
/// *this* reply can be honest about being an estimate.
fn render_streaming_indicator(
    palette: &PiPalette,
    label: &str,
    live_speed: Option<&str>,
) -> impl IntoElement {
    div().flex().items_center().pt_0p5().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1()
            .rounded(radius_pill())
            .bg(palette.surface_subtle)
            .border_1()
            .border_color(palette.border_subtle)
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(palette.streaming_green),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_secondary)
                    .child(label.to_string()),
            )
            .children(live_speed.map(|speed| {
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(speed.to_string())
            })),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_tool_call_card(
    m_idx: usize,
    t_idx: usize,
    message_id: &str,
    tc: &ToolCallItem,
    palette: &PiPalette,
    mono_font: &SharedString,
    entity: &Entity<RiftAgentApp>,
    window: &mut Window,
) -> impl IntoElement {
    let msg_id_tool = message_id.to_string();
    let tool_id = tc.id.clone();

    let (status_text, status_color) = match tc.status {
        ToolStatus::Running => ("运行中", palette.warning),
        ToolStatus::Done => ("已完成", palette.success),
        ToolStatus::Error => ("出错", palette.danger),
        ToolStatus::Interrupted => ("已中断", palette.text_muted),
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
        .flex()
        .flex_col()
        .rounded(radius_md())
        .child(
            div()
                .id(("tool-toggle", m_idx * 1000 + t_idx))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded(radius_md())
                // The row keeps a fill of its own instead of appearing only
                // under the pointer: with no fill, the command on the left and
                // its timing on the right read as two stray fragments of a
                // table, and the row looked unaligned until the pointer
                // summoned a band to hold them together.
                .bg(palette.code_bg)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .hover(|s| s.bg(palette.surface_subtle))
                .on_click(window.listener_for(entity, move |this, _, window, cx| {
                    dispatch(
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
                            Icon::new(if tc.expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(palette.text_muted),
                        )
                        .child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded(radius_sm())
                                .bg(palette.pill_bg)
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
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
                        .gap_2p5()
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
                                .gap_1p5()
                                .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(status_color))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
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
                    .gap_2p5()
                    .px_3()
                    .py_2p5()
                    .mt_1()
                    .rounded(radius_md())
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.surface_subtle)
                    .when(!tc.args_pretty.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_muted)
                                        .child("参数"),
                                )
                                .child(
                                    div()
                                        .p_2p5()
                                        .max_h(px(EXPANDED_BODY_MAX_HEIGHT))
                                        .rounded(radius_sm())
                                        .bg(palette.code_bg)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .font_family(mono_font.clone())
                                        .text_xs()
                                        .line_height(relative(1.5))
                                        .text_color(palette.text_secondary)
                                        .child(tc.args_pretty.clone())
                                        // The id belongs to the scrollable wrapper, not
                                        // the box: one call site serves every tool row, so
                                        // two open rows would otherwise share one offset.
                                        .overflow_y_scrollbar()
                                        .id(("tool-args", m_idx * 1000 + t_idx)),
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
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_muted)
                                        .child("输出"),
                                )
                                .child(
                                    div()
                                        .p_2p5()
                                        .max_h(px(EXPANDED_BODY_MAX_HEIGHT))
                                        .rounded(radius_sm())
                                        .bg(palette.code_bg)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .font_family(mono_font.clone())
                                        .text_xs()
                                        .line_height(relative(1.5))
                                        .text_color(palette.text_primary)
                                        .child(tc.output.clone())
                                        .overflow_y_scrollbar()
                                        .id(("tool-output", m_idx * 1000 + t_idx)),
                                ),
                        )
                    }),
            )
        })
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
    Table(TableBlock),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColumnAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TableBlock {
    header: Vec<String>,
    aligns: Vec<ColumnAlign>,
    rows: Vec<Vec<String>>,
}

fn render_markdown_blocks(
    m_idx: usize,
    input: &str,
    is_streaming: bool,
    palette: &PiPalette,
    mono_font: &SharedString,
    entity: &Entity<RiftAgentApp>,
    window: &mut Window,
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
                                        .bg(palette.text_muted),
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
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text_secondary)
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
                        .py_2()
                        .rounded(radius_md())
                        .bg(palette.surface_subtle)
                        .border_l_2()
                        .border_color(palette.border_strong)
                        .text_sm()
                        .line_height(relative(1.58))
                        .text_color(palette.text_secondary)
                        .child(render_inline_markdown(
                            &joined,
                            tail_streaming,
                            palette,
                            mono_font,
                        ))
                        .into_any_element()
                }
                MarkdownBlock::Table(table) => {
                    render_table(table, tail_streaming, palette, mono_font)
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
                    let on_copy = dispatch;

                    div()
                        .flex()
                        .flex_col()
                        .rounded(radius_lg())
                        .bg(palette.code_bg)
                        .border_1()
                        .border_color(palette.border)
                        .overflow_hidden()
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
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(palette.text_secondary)
                                                .child(header_label),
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
                                        .px_2()
                                        .py_0p5()
                                        .rounded(radius_sm())
                                        .text_xs()
                                        .text_color(palette.text_secondary)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .hover(|s| {
                                            s.bg(palette.hover_bg).text_color(palette.text_primary)
                                        })
                                        .on_click(window.listener_for(
                                            entity,
                                            move |this, _, window, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    code_for_copy.clone(),
                                                ));
                                                on_copy(
                                                    this,
                                                    ChatAction::CopyCode(code_for_copy.clone()),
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
                                .line_height(relative(1.6))
                                .text_color(palette.text_primary)
                                .child(code),
                        )
                        .into_any_element()
                }
            }
        }))
}

/// A GitHub-flavoured table.
///
/// GPUI has no table layout pass, so every column takes an equal share of the
/// width: a cell that wraps is better than a column running off the edge of the
/// transcript, which is what a content-sized column does on a long cell.
fn render_table(
    table: TableBlock,
    is_streaming: bool,
    palette: &PiPalette,
    mono_font: &SharedString,
) -> AnyElement {
    let cols = table.header.len().max(1);
    let aligns: Vec<ColumnAlign> = (0..cols)
        .map(|ix| table.aligns.get(ix).copied().unwrap_or(ColumnAlign::Left))
        .collect();
    let weights = table_column_weights(&table);
    let row_count = table.rows.len();

    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(radius_md())
        .border_1()
        .border_color(palette.border)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_start()
                .px_1p5()
                .py_1p5()
                .bg(palette.surface_subtle)
                .border_b_1()
                .border_color(palette.border)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette.text_secondary)
                .children(table.header.iter().enumerate().map(|(ix, cell)| {
                    render_table_cell(
                        cell,
                        aligns[ix],
                        weights[ix],
                        ix + 1 == cols,
                        is_streaming,
                        palette,
                        mono_font,
                    )
                })),
        )
        .children(table.rows.into_iter().enumerate().map(|(row_ix, row)| {
            div()
                .flex()
                .items_start()
                .px_1p5()
                .py_1p5()
                .when(row_ix + 1 < row_count, |this| {
                    this.border_b_1().border_color(palette.border_subtle)
                })
                .text_sm()
                .line_height(relative(1.55))
                .text_color(palette.text_primary)
                .children((0..cols).map(|ix| {
                    let cell = row.get(ix).map(String::as_str).unwrap_or("");
                    render_table_cell(
                        cell,
                        aligns[ix],
                        weights[ix],
                        ix + 1 == cols,
                        is_streaming,
                        palette,
                        mono_font,
                    )
                }))
        }))
        .into_any_element()
}

/// Equal shares waste width: 特性 is two characters and its neighbour is thirty.
/// A column's share is its widest cell, clamped so one runaway cell cannot
/// squeeze the others to nothing.
fn table_column_weights(table: &TableBlock) -> Vec<f32> {
    (0..table.header.len().max(1))
        .map(|ix| {
            let widest = table
                .rows
                .iter()
                .filter_map(|row| row.get(ix).map(|cell| cell.chars().count()))
                .chain(table.header.get(ix).map(|cell| cell.chars().count()))
                .max()
                .unwrap_or(0);
            widest.clamp(6, 40) as f32
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn render_table_cell(
    text: &str,
    align: ColumnAlign,
    weight: f32,
    is_last: bool,
    is_streaming: bool,
    palette: &PiPalette,
    mono_font: &SharedString,
) -> AnyElement {
    div()
        .flex_grow(weight)
        .flex_basis(px(0.0))
        .min_w_0()
        .px_1p5()
        .when(!is_last, |this| {
            this.border_r_1().border_color(palette.border_subtle)
        })
        .when(align == ColumnAlign::Center, |this| this.text_center())
        .when(align == ColumnAlign::Right, |this| this.text_right())
        .child(render_inline_markdown(
            text,
            is_streaming,
            palette,
            mono_font,
        ))
        .into_any_element()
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
    let mut table: Option<TableBlock> = None;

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

        // A table swallows rows and nothing else. The first line that is not
        // one ends it here, before any other rule can claim that line, and the
        // line itself is then handled by the rules below.
        if table.is_some() {
            if looks_like_table_row(trimmed) && parse_table_separator(trimmed).is_none() {
                if let Some(open) = table.as_mut() {
                    let cols = open.header.len();
                    open.rows.push(table_row_cells(trimmed, cols));
                }
                continue;
            }
            flush_table(&mut table, &mut blocks);
        }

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

        // GFM table: the separator row is what makes the line above it a
        // header. Without this the pipes reached the screen as text, which is
        // how every table a model wrote used to render.
        if let Some(aligns) = parse_table_separator(trimmed) {
            if let Some(header) = para_buf.last().copied() {
                let header_cells = split_table_row(header);
                if looks_like_table_row(header) && header_cells.len() == aligns.len() {
                    para_buf.pop();
                    flush_all(
                        &mut para_buf,
                        &mut bullet_buf,
                        &mut numbered_buf,
                        &mut quote_buf,
                        &mut blocks,
                    );
                    table = Some(TableBlock {
                        header: header_cells,
                        aligns,
                        rows: Vec::new(),
                    });
                    continue;
                }
            }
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

    flush_table(&mut table, &mut blocks);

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

fn flush_table(table: &mut Option<TableBlock>, out: &mut Vec<MarkdownBlock>) {
    if let Some(table) = table.take() {
        out.push(MarkdownBlock::Table(table));
    }
}

/// A row without a separator above it is just a paragraph with pipes in it, so
/// the separator is what decides. GFM also lets the outer pipes go.
fn looks_like_table_row(line: &str) -> bool {
    line.contains('|')
}

/// The cells of a row, padded or cut to `cols`. Rows in the wild disagree about
/// how many cells they have, and a ragged table draws borders where there is no
/// cell.
fn table_row_cells(line: &str, cols: usize) -> Vec<String> {
    let mut cells = split_table_row(line);
    cells.resize(cols, String::new());
    cells
}

/// Split on pipes, ignoring the ones inside code spans or behind a backslash: a
/// cell is allowed to contain `a|b` and `\|`.
fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let body = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let body = body.strip_suffix('|').unwrap_or(body);

    let mut cells: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_code = false;
    let mut escaped = false;
    for ch in body.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => {
                cur.push(ch);
                escaped = true;
            }
            '`' => {
                in_code = !in_code;
                cur.push(ch);
            }
            '|' if !in_code => {
                cells.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    cells.push(cur.trim().to_string());
    cells
        .into_iter()
        .map(|cell| cell.replace("\\|", "|"))
        .collect()
}

/// `|---|---:|:---:|` -> the alignment of each column, or `None` when the line
/// is not a separator (anything else, including a plain `---` rule).
fn parse_table_separator(line: &str) -> Option<Vec<ColumnAlign>> {
    if !line.contains('|') {
        return None;
    }
    let cells = split_table_row(line);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in &cells {
        let cell = cell.trim();
        let dashes = cell.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
            return None;
        }
        aligns.push(match (cell.starts_with(':'), cell.ends_with(':')) {
            (true, true) => ColumnAlign::Center,
            (false, true) => ColumnAlign::Right,
            _ => ColumnAlign::Left,
        });
    }
    Some(aligns)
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
    let leading_spaces = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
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
    let leading_spaces = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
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
                    // The background needs breathing room, but only where the
                    // code is actually glued to something: padding on both sides
                    // unconditionally turned "用 `foo` 表示" into "用  foo  表示".
                    let pad_left = plain.chars().last().is_some_and(|ch| !ch.is_whitespace());
                    let after = content_start + rel_end + tick_count;
                    let pad_right = input[after..]
                        .chars()
                        .next()
                        .is_some_and(|ch| !ch.is_whitespace());
                    let start = plain.len();
                    if pad_left {
                        plain.push(' ');
                    }
                    plain.push_str(code_text);
                    if pad_right {
                        plain.push(' ');
                    }
                    let end = plain.len();
                    spans.push((start..end, InlineKind::Code));
                }
                i = content_start + rel_end + tick_count;
                continue;
            } else if is_streaming {
                // Gracefully render unclosed inline code during live streaming
                let rest = &input[content_start..];
                if !rest.is_empty() {
                    let pad_left = plain.chars().last().is_some_and(|ch| !ch.is_whitespace());
                    let start = plain.len();
                    if pad_left {
                        plain.push(' ');
                    }
                    plain.push_str(rest);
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
        if bytes[i] == b'*'
            && (i + 1 < len && bytes[i + 1] != b'*' && !bytes[i + 1].is_ascii_whitespace())
        {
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
            let prev_is_word =
                i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let next_ok =
                i + 1 < len && bytes[i + 1] != b'_' && !bytes[i + 1].is_ascii_whitespace();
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
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> =
        Vec::with_capacity(parsed.spans.len());
    let mut font_overrides: Vec<(Range<usize>, SharedString)> = Vec::new();

    let code_fg = palette.text_primary;
    let code_bg = palette.pill_bg;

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
    use super::{
        list_sync, parse_inline_spans, parse_markdown_blocks, split_table_row, streaming_label,
        ColumnAlign, InlineKind, ListSync, MarkdownBlock, ThinkingBlock, ToolCallItem, ToolStatus,
        TurnStep,
    };

    fn tool_step(status: ToolStatus) -> TurnStep {
        TurnStep::Tool(ToolCallItem {
            id: "t".into(),
            name: "bash".into(),
            args_summary: String::new(),
            args_pretty: String::new(),
            output: String::new(),
            duration_ms: None,
            status,
            expanded: false,
        })
    }

    fn thinking_step() -> TurnStep {
        TurnStep::Thinking(ThinkingBlock {
            text: "考虑中".into(),
            duration_secs: None,
            is_streaming: true,
            expanded: false,
        })
    }

    #[test]
    fn the_indicator_names_what_the_turn_is_doing() {
        // Nothing has come back yet: the request is out, the first token is
        // not. "Thinking" was a guess about a stage the client cannot see.
        assert_eq!(streaming_label("", &[]), "等待模型响应...");
        // A thinking block still marked streaming is the one honest 思考.
        assert_eq!(streaming_label("", &[thinking_step()]), "模型正在思考...");
        // Thinking already ended: the next thing to arrive is the answer.
        let mut done_thinking = thinking_step();
        if let TurnStep::Thinking(tb) = &mut done_thinking {
            tb.is_streaming = false;
        }
        assert_eq!(streaming_label("", &[done_thinking]), "模型正在生成回复...");
        // A running tool names its kind; the row itself is one line away.
        assert_eq!(
            streaming_label("", &[tool_step(ToolStatus::Running)]),
            "正在执行 命令..."
        );
        // The tool finished and the model was asked again: nothing is back yet.
        assert_eq!(
            streaming_label("", &[tool_step(ToolStatus::Done)]),
            "等待模型响应..."
        );
        // Tokens on screen: now it really is writing a reply.
        assert_eq!(
            streaming_label("答案", &[tool_step(ToolStatus::Done)]),
            "模型正在生成回复..."
        );
        // A thinking block is text in `steps`, not text in the reply -- it must
        // not be read as the reply having started.
        assert_eq!(
            streaming_label("  ", &[thinking_step(), tool_step(ToolStatus::Running)]),
            "正在执行 命令..."
        );
    }

    #[test]
    fn a_coarse_tool_name_still_fits_the_pill() {
        // An MCP tool narrows to its server: the method name alone says little
        // about where a minute went.
        let mut mcp = tool_step(ToolStatus::Running);
        if let TurnStep::Tool(tc) = &mut mcp {
            tc.name = "mcp__ghidra__decompile_function_at_address".into();
        }
        assert_eq!(streaming_label("", &[mcp]), "正在执行 ghidra...");
        // Anything still too long is cut once, not twice.
        let mut long = tool_step(ToolStatus::Running);
        if let TurnStep::Tool(tc) = &mut long {
            tc.name = "some_third_party_tool_with_a_very_long_name".into();
        }
        let label = streaming_label("", &[long]);
        assert!(label.ends_with('…'), "unexpected label {label}");
        assert!(label.chars().count() < 32, "label too long: {label}");
    }

    #[test]
    fn an_unchanged_transcript_leaves_the_list_alone() {
        assert_eq!(list_sync(7, 7, false), ListSync::Keep);
        assert_eq!(list_sync(0, 0, false), ListSync::Keep);
    }

    #[test]
    fn a_grown_transcript_appends_only_what_is_new() {
        // Streaming must not rewind the list: the rows already measured stay
        // measured, which is what keeps the tail from flickering.
        assert_eq!(list_sync(0, 1, false), ListSync::Append(1));
        assert_eq!(list_sync(7, 9, false), ListSync::Append(2));
    }

    #[test]
    fn a_shrunk_transcript_starts_over() {
        // Offsets past the new end have no meaning, so a reload that drops rows
        // rewinds rather than clamping somewhere arbitrary.
        assert_eq!(list_sync(9, 7, false), ListSync::Reset);
        assert_eq!(list_sync(3, 0, false), ListSync::Reset);
    }

    #[test]
    fn a_tab_switch_rewinds_even_when_the_length_matches() {
        // Both tabs can hold nine rows and share none of them.
        assert_eq!(list_sync(9, 9, true), ListSync::Reset);
    }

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
        assert!(
            matches!(&blocks[0], MarkdownBlock::Heading { level: 1, text } if text == "主标题")
        );
        assert!(
            matches!(&blocks[1], MarkdownBlock::Heading { level: 2, text } if text == "次标题")
        );
        assert!(matches!(&blocks[2], MarkdownBlock::Paragraph(_)));
        assert!(
            matches!(&blocks[3], MarkdownBlock::BulletList(items) if items.len() == 3 && items[1].indent == 1)
        );
        assert!(
            matches!(&blocks[4], MarkdownBlock::NumberedList(items) if items.len() == 2 && items[0].number == "1")
        );
        assert!(matches!(&blocks[5], MarkdownBlock::Blockquote(lines) if lines.len() == 2));
        assert!(matches!(&blocks[6], MarkdownBlock::HorizontalRule));
        assert!(matches!(
            &blocks[7],
            MarkdownBlock::Code { lang, code, is_closed: true }
            if lang == "rust" && code == "fn main() {}"
        ));
    }

    #[test]
    fn parses_a_gfm_table() {
        let md = "引言\n\n| 特性 | 含义 | 后果 |\n|---|:---:|---:|\n| 无连接 | 直接 sendto | 首包零 RTT |\n| 不可靠 | 不重传 | 丢了就丢 |\n";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert!(matches!(&blocks[0], MarkdownBlock::Paragraph(p) if p == "引言"));
        let MarkdownBlock::Table(table) = &blocks[1] else {
            panic!("not a table: {:?}", blocks[1]);
        };
        assert_eq!(table.header, vec!["特性", "含义", "后果"]);
        assert_eq!(
            table.aligns,
            vec![ColumnAlign::Left, ColumnAlign::Center, ColumnAlign::Right]
        );
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[1], vec!["不可靠", "不重传", "丢了就丢"]);
    }

    #[test]
    fn a_table_ends_at_the_first_line_that_is_not_a_row() {
        let md = "| a | b |\n|---|---|\n| 1 | 2 |\n\n尾段落";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        assert!(matches!(&blocks[0], MarkdownBlock::Table(t) if t.rows.len() == 1));
        assert!(matches!(&blocks[1], MarkdownBlock::Paragraph(p) if p == "尾段落"));
    }

    #[test]
    fn a_short_row_is_padded_and_pipes_inside_cells_stay_put() {
        assert_eq!(
            split_table_row("| `a|b` | x \\| y |"),
            vec!["`a|b`", "x | y"]
        );
        let blocks = parse_markdown_blocks("| a | b |\n|---|---|\n| 1 |");
        let MarkdownBlock::Table(table) = &blocks[0] else {
            panic!("not a table: {:?}", blocks[0]);
        };
        assert_eq!(table.rows[0], vec!["1", ""]);
    }

    #[test]
    fn a_wide_column_gets_a_wider_share() {
        let long =
            "不发握手包，直接 sendto，无法感知对端是否存在；也不确认、不重传，超时了也不告诉你";
        let md = format!("| a | 含义 |\n|---|---|\n| 无连接 | {long} |");
        let blocks = parse_markdown_blocks(&md);
        let MarkdownBlock::Table(table) = &blocks[0] else {
            panic!("not a table: {:?}", blocks[0]);
        };
        let weights = super::table_column_weights(table);
        // A two-character column is not worth a third of the screen, and the
        // long one must not be clamped into unusable narrowness either.
        assert_eq!(weights[0], 6.0);
        assert_eq!(weights[1], 40.0);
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
        // The code span keeps one space of padding where it is glued to text,
        // and none where the surrounding text already has whitespace.
        assert_eq!(
            parsed.plain_text,
            "使用 Liquid Glass 和 chat_view.rs 来 优化 文档 旧版"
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
        assert_eq!(streaming_code.plain_text, "运行 cargo test");
        assert_eq!(streaming_code.spans.len(), 1);
        assert_eq!(streaming_code.spans[0].1, InlineKind::Code);
    }
}
