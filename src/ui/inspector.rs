use std::collections::{BTreeMap, HashSet};

use gpui_kit::component::{
    input::{Input, InputState},
    scroll::ScrollableElement,
    Icon, IconName, Sizable,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::sessions::git::{FileChangeStatus, GitChanges};

use super::glass::glass_search_field;
use super::theme::{radius_md, radius_sm, PiPalette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorTab {
    Changes,
    Files,
    Tree,
}

/// One row of the session branch tree (`get_tree`).
#[derive(Clone, Debug)]
pub struct TreeRow {
    pub entry_id: String,
    pub depth: usize,
    /// pi's `fork` (position "before") only accepts user messages; every other
    /// entry is rejected by the child. Rows are still listed, they just are not
    /// clickable, instead of offering an action that always errors.
    pub forkable: bool,
    pub label: String,
    pub detail: String,
    pub is_leaf: bool,
    pub is_current: bool,
}

#[derive(Clone, Debug)]
pub enum InspectorAction {
    SwitchTab(InspectorTab),
    SelectFile(String),
    ToggleDiffFile(String),
    ToggleAllDiffs,
    ToggleFileDir(String),
    ClearFilesSearch,
    InsertFileRef(String),
    Refresh,
    /// Fork the active session from a session entry picked in the tree.
    ForkFromEntry(String),
}

pub struct InspectorViewProps<'a> {
    pub active_tab: InspectorTab,
    pub git_changes: &'a GitChanges,
    pub selected_diff_file: Option<&'a str>,
    pub collapsed_diff_files: &'a HashSet<String>,
    pub workspace_files: &'a [String],
    /// The list was cut at the indexer's cap; say so instead of implying these
    /// are all the files in the workspace.
    pub workspace_files_truncated: bool,
    pub files_search_input: &'a Entity<InputState>,
    pub files_search_query: &'a str,
    pub collapsed_file_dirs: &'a HashSet<String>,
    pub tree_rows: &'a [TreeRow],
    pub width: f32,
}

pub fn render_inspector<V: 'static>(
    props: InspectorViewProps<'_>,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, InspectorAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let palette = PiPalette::from_app(cx);
    let changes_count = props.git_changes.files.len();

    let on_tab_changes = on_action.clone();
    let on_tab_files = on_action.clone();
    let on_tab_tree = on_action.clone();
    let on_refresh = on_action.clone();

    div()
        .relative()
        .flex()
        .flex_col()
        .w(px(props.width))
        .h_full()
        .flex_shrink_0()
        .bg(palette.panel_bg)
        .border_l_1()
        .border_color(palette.border)
        // Header Segmented Tabs: Changes (N) | Files | Tree + Refresh
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .p_0p5()
                        .rounded(radius_md())
                        .bg(palette.surface_subtle)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .child(render_tab_pill(
                            "tab-changes",
                            &format!("变更 ({})", changes_count),
                            props.active_tab == InspectorTab::Changes,
                            &palette,
                            cx.listener(move |this, _, window, cx| {
                                on_tab_changes(
                                    this,
                                    InspectorAction::SwitchTab(InspectorTab::Changes),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                        .child(render_tab_pill(
                            "tab-files",
                            "文件",
                            props.active_tab == InspectorTab::Files,
                            &palette,
                            cx.listener(move |this, _, window, cx| {
                                on_tab_files(
                                    this,
                                    InspectorAction::SwitchTab(InspectorTab::Files),
                                    window,
                                    cx,
                                );
                            }),
                        ))
                        .child(render_tab_pill(
                            "tab-tree",
                            "分支",
                            props.active_tab == InspectorTab::Tree,
                            &palette,
                            cx.listener(move |this, _, window, cx| {
                                on_tab_tree(
                                    this,
                                    InspectorAction::SwitchTab(InspectorTab::Tree),
                                    window,
                                    cx,
                                );
                            }),
                        )),
                )
                .child(
                    div()
                        .id("inspector-refresh-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(radius_sm())
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.hover_bg).text_color(palette.text_primary))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_refresh(this, InspectorAction::Refresh, window, cx);
                        }))
                        .child(Icon::new(IconName::RefreshCw).xsmall()),
                ),
        )
        // Body
        .child(match props.active_tab {
            InspectorTab::Changes => render_changes_tab(
                props.git_changes,
                props.selected_diff_file,
                props.collapsed_diff_files,
                &palette,
                cx,
                on_action,
            )
            .into_any_element(),
            InspectorTab::Files => render_files_tab(
                props.workspace_files,
                props.workspace_files_truncated,
                props.files_search_input,
                props.files_search_query,
                props.collapsed_file_dirs,
                &palette,
                cx,
                on_action,
            )
            .into_any_element(),
            InspectorTab::Tree => {
                render_tree_tab(props.tree_rows, &palette, cx, on_action).into_any_element()
            }
        })
}

fn render_tab_pill(
    id: &'static str,
    label: &str,
    active: bool,
    palette: &PiPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let bg = if active {
        palette.active_tab_bg
    } else {
        gpui_kit::transparent_black()
    };
    let border = if active {
        palette.border
    } else {
        gpui_kit::transparent_black()
    };
    let fg = if active {
        palette.text_primary
    } else {
        palette.text_secondary
    };

    div()
        .id(id)
        .px_2p5()
        .py_1()
        .rounded(radius_sm())
        .bg(bg)
        .border_1()
        .border_color(border)
        .when(active, |s| s.shadow_xs())
        .text_xs()
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| {
            if active {
                s.bg(palette.active_tab_bg)
            } else {
                s.bg(palette.hover_bg).text_color(palette.text_primary)
            }
        })
        .on_click(on_click)
        .child(label.to_string())
}

fn render_tree_tab<V: 'static>(
    rows: &[TreeRow],
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, InspectorAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    if rows.is_empty() {
        return div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(palette.text_muted)
            .child("暂无会话分支数据（在命令面板选择「会话分支树」可重新拉取）")
            .into_any_element();
    }

    let total = rows.len();

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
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
                .child(
                    div()
                        .text_color(palette.text_muted)
                        .child(format!("{} 个会话条目", total)),
                )
                .child(
                    div()
                        .text_color(palette.text_muted)
                        .child("点击用户消息条目从该处分叉"),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_0p5()
                .children(rows.iter().enumerate().map(|(idx, row)| {
                    let entry_id = row.entry_id.clone();
                    let forkable = row.forkable;
                    let on_pick = on_action.clone();
                    let indent = 8.0 + row.depth as f32 * 12.0;
                    let accent = if row.is_current {
                        palette.accent
                    } else if row.is_leaf {
                        palette.success
                    } else {
                        palette.border_strong
                    };

                    div()
                        .id(("inspector-tree-row", idx))
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl(px(indent))
                        .pr_2()
                        .py_1p5()
                        .rounded(radius_sm())
                        .when(forkable, |this| this.cursor_pointer())
                        .when(row.is_current, |s| s.bg(palette.selected_bg))
                        .when(forkable, |this| {
                            this.hover(|s| {
                                if row.is_current {
                                    s.bg(palette.selected_bg)
                                } else {
                                    s.bg(palette.hover_bg)
                                }
                            })
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    on_pick(
                                        this,
                                        InspectorAction::ForkFromEntry(entry_id.clone()),
                                        window,
                                        cx,
                                    );
                                },
                            ))
                        })
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(accent),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(if row.is_current {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if row.is_current {
                                            palette.text_primary
                                        } else {
                                            palette.text_secondary
                                        })
                                        .truncate()
                                        .child(row.label.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .truncate()
                                        .child(row.detail.clone()),
                                ),
                        )
                        .when(row.is_leaf, |s| {
                            s.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded(radius_sm())
                                    .bg(palette.pill_bg)
                                    .text_xs()
                                    .text_color(palette.text_secondary)
                                    .child("叶子"),
                            )
                        })
                })),
        )
        .into_any_element()
}

fn status_badge_colors(status: FileChangeStatus, palette: &PiPalette) -> (Hsla, Hsla) {
    match status {
        FileChangeStatus::Added | FileChangeStatus::Untracked => {
            (palette.diff_add_bg, palette.diff_add_fg)
        }
        FileChangeStatus::Deleted => (palette.diff_del_bg, palette.diff_del_fg),
        FileChangeStatus::Modified | FileChangeStatus::Renamed => {
            (palette.accent_soft, palette.accent)
        }
        FileChangeStatus::Conflicted => (palette.diff_del_bg, palette.warning),
    }
}

fn render_changes_tab<V: 'static>(
    git: &GitChanges,
    selected_file: Option<&str>,
    collapsed_diff_files: &HashSet<String>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, InspectorAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    if !git.is_git_repo {
        return div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(palette.text_muted)
            .child("当前目录不是 Git 仓库")
            .into_any_element();
    }

    if git.files.is_empty() {
        return div()
            .flex_1()
            .p_4()
            .text_xs()
            .text_color(palette.text_muted)
            .child("工作区无未提交变更")
            .into_any_element();
    }

    let all_collapsed = git
        .files
        .iter()
        .all(|f| collapsed_diff_files.contains(&f.path));
    let on_toggle_all = on_action.clone();

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        // Summary bar with Collapse All / Expand All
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
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_color(palette.text_muted)
                                .child(format!("{} 处变更", git.files.len())),
                        )
                        .child(
                            div()
                                .text_color(palette.diff_add_fg)
                                .child(format!("+{}", git.total_added)),
                        )
                        .child(
                            div()
                                .text_color(palette.diff_del_fg)
                                .child(format!("-{}", git.total_removed)),
                        ),
                )
                .child(
                    div()
                        .id("toggle-all-diffs")
                        .px_2()
                        .py_0p5()
                        .rounded(radius_sm())
                        .bg(palette.card_bg)
                        .border_1()
                        .border_color(palette.border)
                        .text_xs()
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(palette.hover_bg)
                                .border_color(palette.border_strong)
                                .text_color(palette.text_primary)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            on_toggle_all(this, InspectorAction::ToggleAllDiffs, window, cx);
                        }))
                        .child(if all_collapsed {
                            "全部展开"
                        } else {
                            "全部收起"
                        }),
                ),
        )
        // Collapsible per-file diffs
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .children(git.files.iter().enumerate().map(|(idx, file)| {
                    let is_selected = selected_file == Some(file.path.as_str());
                    let is_collapsed = collapsed_diff_files.contains(&file.path);
                    let path_select = file.path.clone();
                    let path_toggle = file.path.clone();
                    let on_select = on_action.clone();
                    let on_toggle = on_action.clone();
                    let (badge_bg, badge_fg) = status_badge_colors(file.status, palette);

                    // An empty per-file diff used to fall back to the whole
                    // repo diff, so an untracked (or binary) file showed other
                    // files' hunks under its own header. The global diff is only
                    // this file's diff when it is the only file.
                    let diff_source = if !file.diff.is_empty() {
                        file.diff.as_str()
                    } else if git.files.len() == 1 {
                        git.unified_diff.as_str()
                    } else {
                        ""
                    };
                    // "No diff" has a reason; name it, or the user concludes the
                    // file simply has no changes.
                    let empty_reason = if file.status == FileChangeStatus::Untracked {
                        "未跟踪文件：git 还没记录它，`git add -N` 后才会出现 diff".to_string()
                    } else if file.diff.is_empty() {
                        "没有可显示的文本 diff（二进制文件，或只有文件模式变化）".to_string()
                    } else {
                        "暂无 Diff 预览".to_string()
                    };
                    let parsed_lines = if is_collapsed {
                        Vec::new()
                    } else {
                        parse_unified_diff(diff_source)
                    };

                    div()
                        .flex()
                        .flex_col()
                        .rounded(radius_md())
                        .border_1()
                        .border_color(if is_selected {
                            palette.focus_border
                        } else {
                            palette.border
                        })
                        .bg(palette.card_bg)
                        .overflow_hidden()
                        .child(
                            div()
                                .id(("changed-file", idx))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_2p5()
                                .py_1p5()
                                .bg(if is_selected {
                                    palette.selected_bg
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .cursor_pointer()
                                .hover(|s| {
                                    if is_selected {
                                        s.bg(palette.selected_bg)
                                    } else {
                                        s.bg(palette.hover_bg)
                                    }
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    on_select(
                                        this,
                                        InspectorAction::SelectFile(path_select.clone()),
                                        window,
                                        cx,
                                    );
                                    on_toggle(
                                        this,
                                        InspectorAction::ToggleDiffFile(path_toggle.clone()),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            div().text_color(palette.text_muted).child(
                                                Icon::new(if is_collapsed {
                                                    IconName::ChevronRight
                                                } else {
                                                    IconName::ChevronDown
                                                })
                                                .size(px(12.0)),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(radius_sm())
                                                .bg(badge_bg)
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(badge_fg)
                                                .child(file.status.code()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(if is_selected {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if is_selected {
                                                    palette.text_primary
                                                } else {
                                                    palette.text_secondary
                                                })
                                                .truncate()
                                                .child(file.path.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .text_xs()
                                        .when(file.added > 0, |this| {
                                            this.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded(radius_sm())
                                                    .bg(palette.diff_add_bg)
                                                    .text_color(palette.diff_add_fg)
                                                    .child(format!("+{}", file.added)),
                                            )
                                        })
                                        .when(file.removed > 0, |this| {
                                            this.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded(radius_sm())
                                                    .bg(palette.diff_del_bg)
                                                    .text_color(palette.diff_del_fg)
                                                    .child(format!("-{}", file.removed)),
                                            )
                                        }),
                                ),
                        )
                        .when(!is_collapsed, |this| {
                            this.child(
                                div()
                                    .border_t_1()
                                    .border_color(palette.border_subtle)
                                    .py_1()
                                    .bg(palette.code_bg)
                                    .flex()
                                    .flex_col()
                                    .when(parsed_lines.is_empty(), |this| {
                                        this.child(
                                            div()
                                                .p_2()
                                                .text_xs()
                                                .text_color(palette.text_muted)
                                                .child(empty_reason.clone()),
                                        )
                                    })
                                    .children(parsed_lines.iter().take(250).map(|row| {
                                        let (bg, fg) = match row.kind {
                                            DiffLineKind::Add => {
                                                (palette.diff_add_bg, palette.diff_add_fg)
                                            }
                                            DiffLineKind::Del => {
                                                (palette.diff_del_bg, palette.diff_del_fg)
                                            }
                                            DiffLineKind::Hunk => {
                                                (palette.accent_soft, palette.diff_hunk_fg)
                                            }
                                            DiffLineKind::Context => (
                                                gpui_kit::transparent_black(),
                                                palette.text_secondary,
                                            ),
                                        };

                                        div()
                                            .flex()
                                            .items_start()
                                            .w_full()
                                            .bg(bg)
                                            .px_2()
                                            .py_0p5()
                                            .gap_1p5()
                                            .text_xs()
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .flex_shrink_0()
                                                    .text_color(palette.diff_gutter_fg)
                                                    .child(
                                                        row.old_line
                                                            .map(|n| n.to_string())
                                                            .unwrap_or_default(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(28.0))
                                                    .flex_shrink_0()
                                                    .text_color(palette.diff_gutter_fg)
                                                    .child(
                                                        row.new_line
                                                            .map(|n| n.to_string())
                                                            .unwrap_or_default(),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_color(fg)
                                                    .child(row.text.clone()),
                                            )
                                    })),
                            )
                            // A silent cut reads as a complete diff. Name the tail
                            // that is not on screen so a review knows to look.
                            .when(parsed_lines.len() > 250, |this| {
                                this.child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .text_color(palette.text_muted)
                                        .child(format!(
                                            "… 还有 {} 行未显示（只渲染前 250 行）",
                                            parsed_lines.len() - 250
                                        )),
                                )
                            })
                        })
                })),
        )
        .into_any_element()
}

#[derive(Clone, Copy)]
enum DiffLineKind {
    Add,
    Del,
    Hunk,
    Context,
}

struct DiffRow {
    kind: DiffLineKind,
    old_line: Option<usize>,
    new_line: Option<usize>,
    text: String,
}

fn parse_unified_diff(diff: &str) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    let mut old_ln: usize = 0;
    let mut new_ln: usize = 0;

    for line in diff.lines() {
        if line.starts_with("@@") {
            if let Some((o, n)) = parse_hunk_header(line) {
                old_ln = o;
                new_ln = n;
            }
            rows.push(DiffRow {
                kind: DiffLineKind::Hunk,
                old_line: None,
                new_line: None,
                text: line.to_string(),
            });
        } else if line.starts_with('+') && !line.starts_with("+++") {
            rows.push(DiffRow {
                kind: DiffLineKind::Add,
                old_line: None,
                new_line: Some(new_ln),
                text: line.to_string(),
            });
            new_ln = new_ln.saturating_add(1);
        } else if line.starts_with('-') && !line.starts_with("---") {
            rows.push(DiffRow {
                kind: DiffLineKind::Del,
                old_line: Some(old_ln),
                new_line: None,
                text: line.to_string(),
            });
            old_ln = old_ln.saturating_add(1);
        } else if line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("--- ")
            || line.starts_with("+++ ")
        {
            rows.push(DiffRow {
                kind: DiffLineKind::Context,
                old_line: None,
                new_line: None,
                text: line.to_string(),
            });
        } else {
            rows.push(DiffRow {
                kind: DiffLineKind::Context,
                old_line: if old_ln > 0 { Some(old_ln) } else { None },
                new_line: if new_ln > 0 { Some(new_ln) } else { None },
                text: line.to_string(),
            });
            if old_ln > 0 {
                old_ln = old_ln.saturating_add(1);
            }
            if new_ln > 0 {
                new_ln = new_ln.saturating_add(1);
            }
        }
    }

    rows
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    let minus_part = line.split('-').nth(1)?;
    let old_str = minus_part.split([',', ' ']).next()?;
    let plus_part = line.split('+').nth(1)?;
    let new_str = plus_part.split([',', ' ']).next()?;
    let old_start = old_str.parse::<usize>().ok()?;
    let new_start = new_str.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

// Eight positional parameters, all of them distinct pieces of the file index
// (the list, its cap flag, the search box, the query, collapse state, three
// callbacks). Bundling them into a struct would only move the argument list.
#[allow(clippy::too_many_arguments)]
fn render_files_tab<V: 'static>(
    files: &[String],
    truncated: bool,
    search_input: &Entity<InputState>,
    search_query: &str,
    collapsed_dirs: &HashSet<String>,
    palette: &PiPalette,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, InspectorAction, &mut Window, &mut Context<V>) + Clone + 'static,
) -> impl IntoElement {
    let query_trimmed = search_query.trim();
    let query_lower = query_trimmed.to_lowercase();
    let is_searching = !query_lower.is_empty();

    let mut grouped: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut match_count: usize = 0;

    for path in files {
        if is_searching && !path.to_lowercase().contains(&query_lower) {
            continue;
        }
        match_count += 1;
        let (dir, name) = match path.rsplit_once('/') {
            Some((d, n)) => (d.to_string(), n.to_string()),
            None => (".".to_string(), path.clone()),
        };
        grouped.entry(dir).or_default().push((path.clone(), name));
    }

    let on_clear = on_action.clone();

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        // Filter bar
        .child(
            div()
                .p_2p5()
                .border_b_1()
                .border_color(palette.border_subtle)
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    glass_search_field(
                        "inspector-files-search",
                        palette,
                        is_searching,
                        Input::new(search_input).appearance(false),
                        cx.listener(move |this, _, window, cx| {
                            on_clear(this, InspectorAction::ClearFilesSearch, window, cx);
                        }),
                    )
                    .w_full(),
                )
                .when(is_searching, |this| {
                    this.child(
                        div()
                            .px_1()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(format!("找到 {} 个匹配文件", match_count)),
                    )
                })
                .when(truncated && !is_searching, |this| {
                    this.child(div().px_1().text_xs().text_color(palette.text_muted).child(
                        format!("只索引了前 {} 个文件，搜索也只在这些文件里找", files.len()),
                    ))
                }),
        )
        // Collapsible directory sections
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .when(files.is_empty(), |this| {
                    this.child(
                        div()
                            .p_3()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("暂无已索引的工作区文件"),
                    )
                })
                .when(
                    !files.is_empty() && is_searching && match_count == 0,
                    |this| {
                        this.child(div().p_3().text_xs().text_color(palette.text_muted).child(
                            if truncated {
                                format!(
                                    "已索引的文件里没有匹配项 \"{}\"（索引只覆盖前 {} 个文件）",
                                    query_trimmed,
                                    files.len()
                                )
                            } else {
                                format!("没有匹配的文件 \"{}\"", query_trimmed)
                            },
                        ))
                    },
                )
                .children(
                    grouped
                        .into_iter()
                        .enumerate()
                        .map(|(d_idx, (dir, entries))| {
                            let is_collapsed = collapsed_dirs.contains(&dir) && !is_searching;
                            let dir_toggle = dir.clone();
                            let on_toggle_dir = on_action.clone();
                            let dir_label = if dir == "." { "root" } else { dir.as_str() };

                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(
                                    div()
                                        .id(("ws-dir", d_idx))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .px_2()
                                        .py_1()
                                        .rounded(radius_sm())
                                        // Searching overrides collapse, so a
                                        // click here would write state with no
                                        // visible effect and no way to undo it.
                                        .when(!is_searching, |this| {
                                            this.cursor_pointer()
                                                .hover(|s| s.bg(palette.hover_bg))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        on_toggle_dir(
                                                            this,
                                                            InspectorAction::ToggleFileDir(
                                                                dir_toggle.clone(),
                                                            ),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .min_w_0()
                                                .child(
                                                    div().text_color(palette.text_muted).child(
                                                        Icon::new(if is_collapsed {
                                                            IconName::ChevronRight
                                                        } else {
                                                            IconName::ChevronDown
                                                        })
                                                        .size(px(12.0)),
                                                    ),
                                                )
                                                .child(
                                                    div().text_color(palette.text_muted).child(
                                                        Icon::new(if is_collapsed {
                                                            IconName::FolderClosed
                                                        } else {
                                                            IconName::FolderOpen
                                                        })
                                                        .size(px(12.0)),
                                                    ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(palette.text_secondary)
                                                        .truncate()
                                                        .child(dir_label.to_string()),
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
                                                .child(format!("{}", entries.len())),
                                        ),
                                )
                                .when(!is_collapsed, |this| {
                                    this.children(entries.into_iter().enumerate().map(
                                        |(f_idx, (full_path, name))| {
                                            let on_insert = on_action.clone();
                                            div()
                                                .id(("ws-file", d_idx * 1000 + f_idx))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .ml_3()
                                                .px_2()
                                                .py_1()
                                                .rounded(radius_sm())
                                                .text_xs()
                                                .text_color(palette.text_secondary)
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(palette.hover_bg)
                                                        .text_color(palette.text_primary)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        on_insert(
                                                            this,
                                                            InspectorAction::InsertFileRef(
                                                                full_path.clone(),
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
                                                        .gap_1p5()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_color(palette.text_muted)
                                                                .child(
                                                                    Icon::new(IconName::FileText)
                                                                        .size(px(12.0)),
                                                                ),
                                                        )
                                                        .child(div().truncate().child(name)),
                                                )
                                                .child(
                                                    div()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded(radius_sm())
                                                        .bg(palette.pill_bg)
                                                        .text_xs()
                                                        .text_color(palette.text_muted)
                                                        .child("@"),
                                                )
                                        },
                                    ))
                                })
                        }),
                ),
        )
}
