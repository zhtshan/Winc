//! 项目列表栏的绘制。

use super::*;
use crate::app::terminal::{TabMark, TermActivity};
use crate::app::workspace::project_list::ProjectRow;
use crate::app::{Focus, Parent, recent_parents};
use std::path::PathBuf;

/// 项目名后运行状态图标占的宽度（逻辑像素）。
const SPINNER: f32 = 14.0;

/// 状态点占的宽度（逻辑像素）。
const STATUS: f32 = 12.0;

/// 附属工作树的行比主工作树多缩进的宽度（逻辑像素）。
const INDENT: f32 = 14.0;

/// 分支名截短后至少要有的宽度（逻辑像素），放不下时不显示。
const BRANCH_MIN: f32 = 36.0;

/// 以 `center` 为圆心画终端状态点，颜色与终端标签上的相同。
fn status_dot(frame: &mut Frame<'_>, p: &Palette, center: (f32, f32), mark: TabMark, clip: Rect) {
    let dot = Rect::new(center.0 - 3.0, center.1 - 3.0, 6.0, 6.0);
    frame.rect_clipped(dot, 3.0, crate::view::terminal::mark_color(p, mark), clip);
}

/// 返回各项目行名称后要显示的上级目录，顺序与项目行相同；名称不重复的本机项目为 `None`。
fn duplicate_parents(app: &App) -> Vec<Option<Parent>> {
    let folders: Vec<PathBuf> = app
        .project_rows()
        .filter_map(|row| match row {
            ProjectRow::Project(folder) => Some(folder.to_path_buf()),
            ProjectRow::Terminal(..) => None,
        })
        .collect();
    recent_parents(&folders, |folder| app.recent_title(folder))
        .into_iter()
        .map(|parent| parent.keep.is_some().then_some(parent))
        .collect()
}

/// 绘制项目列表栏：卡片里每个项目一行，其下是它的终端；当前项目高亮。标题行右端是「添加项目」
/// 按钮。当前项目行和指针所在的项目行右端显示「+」「…」两个按钮。项目名后一直显示展开、收起
/// 箭头；已收起的项目中有程序运行时，箭头前另有转动的圆弧。终端行右端以圆点表示等待处理、失败、
/// 完成未看；已收起的项目行显示其中最要紧的一个。终端行有程序运行时图标换成转动的
/// 圆弧，Claude Code 空闲时换成它的星芒图标，悬停时右端显示「×」。同名的项目在名称后淡色显示
/// 区分它们的上级目录，放不下的文字截短。
pub(in crate::view) fn draw_project_list(app: &mut App, frame: &mut Frame<'_>) {
    let l = &app.layout;
    let card = l.projects;
    if card.w <= 0.0 {
        return;
    }
    let palette = std::sync::Arc::clone(&app.palette);
    let p = &*palette;
    // 侧栏收起的动画中其内容滑到这一列下面，先用窗口底色盖住整列。
    let column = Rect::new(0.0, 0.0, card.right(), l.status.y);
    frame.surface(column, p.frame_bg);
    frame.surface(card, p.sidebar_bg);
    let header = winc_layout::project_header(card);
    let title = winc_i18n::t!("workspace-projects-title");
    ui_text(
        frame,
        app,
        header.x + 14.0,
        header,
        title,
        p.text_muted,
        card,
    );
    let add = winc_layout::project_new_button(card);
    let over = app.pointer.hover == Hover::ProjectNew;
    draw_button(frame, p, add, card, over, false);
    let center = (add.x + add.w / 2.0, add.y + add.h / 2.0);
    crate::icons::plus(frame, center, 9.0, p.text_muted, card);
    let mut caret = None;
    let mut rename = app.terminal.rename.take();
    let mut toggles = std::mem::take(&mut app.link.project_toggles);
    toggles.clear();
    let current = app.session_path();
    let body = winc_layout::project_body(card);
    let scroll = app.project_scroll();
    let parents = duplicate_parents(app);
    let mut projects = 0;
    for (at, entry) in app.project_rows().enumerate() {
        let row = winc_layout::project_row(card, at, scroll);
        let parent = match entry {
            ProjectRow::Project(_) => {
                projects += 1;
                parents.get(projects - 1)
            }
            ProjectRow::Terminal(..) => None,
        };
        if row.y >= body.bottom() {
            break;
        }
        if row.bottom() <= body.y {
            continue;
        }
        let hovered = matches!(
            app.pointer.hover,
            Hover::Project(i)
                | Hover::ProjectAdd(i)
                | Hover::ProjectMore(i)
                | Hover::ProjectClose(i)
                | Hover::ProjectToggle(i)
                if i == at
        );
        match entry {
            ProjectRow::Project(folder) => {
                let on = current == Some(folder);
                draw_button(frame, p, row, body, hovered, on);
                let mut right = row.right() - 4.0;
                if on || hovered {
                    let (plus, more) = winc_layout::project_buttons(row);
                    for (button, over) in [
                        (plus, app.pointer.hover == Hover::ProjectAdd(at)),
                        (more, app.pointer.hover == Hover::ProjectMore(at)),
                    ] {
                        draw_button(frame, p, button, body, over, false);
                    }
                    let center = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    crate::icons::plus(frame, center(plus), 9.0, p.text_muted, body);
                    crate::icons::more(frame, center(more), p.text_muted, body);
                    right = plus.x;
                }
                let name = app.recent_title(folder);
                let color = if on { p.text } else { p.text_muted };
                let collapsed = app.project_collapsed(folder);
                let spins = collapsed && app.project_busy(folder);
                right -= winc_layout::PROJECT_TOGGLE;
                if spins {
                    right -= SPINNER;
                }
                if collapsed && app.project_mark(folder).is_some() {
                    right -= STATUS;
                }
                let text = Rect::new(row.x, row.y, right - row.x, row.h);
                let clip = text.intersect(body);
                let size = app.fonts.ui;
                let (branch, nested) = app.project_checkout(folder);
                let start = row.x + 8.0 + if nested { INDENT } else { 0.0 };
                let parent = parent.and_then(Option::as_ref);
                // 名称和上级目录可用的宽度，末尾留出与按钮的间隔。
                let room = (right - start - 4.0).max(0.0);
                let reserved = parent.map_or(0.0, |d| recent_parent_space(frame, d, size, room));
                // 名称优先，分支名用余下的宽度（名称长时也保留一部分）；放不下几个字时不显示，
                // 悬停提示中仍有。
                let branch = branch.and_then(|branch| {
                    let need = frame.measure(Font::ui(size), branch);
                    let used = frame.measure(Font::ui(size), &name) + reserved + 6.0;
                    let width = need.min((room - used).max(room * 0.4));
                    let shown = width >= need.min(BRANCH_MIN);
                    shown.then(|| truncate_end(frame, branch, size, width))
                });
                let taken =
                    (branch.as_ref()).map_or(0.0, |b| frame.measure(Font::ui(size), b) + 6.0);
                let room = (room - taken).max(0.0);
                let name = truncate_end(frame, &name, size, room - reserved);
                let mut x = ui_text(frame, app, start, row, &name, color, clip);
                if let Some(parent) = parent {
                    let left = (start + room - x - 6.0).max(0.0);
                    let text = fit_parent(frame, parent, size, left);
                    x = ui_text(frame, app, x + 6.0, row, &text, p.text_dim, clip);
                }
                if let Some(branch) = branch {
                    x = ui_text(frame, app, x + 6.0, row, &branch, p.text_dim, clip);
                }
                x = x.min(right);
                // 收起时终端行不可见，项目行代为显示。
                if let Some(mark) = app.project_mark(folder).filter(|_| collapsed) {
                    let center = (right + STATUS / 2.0, row.y + row.h / 2.0);
                    status_dot(frame, p, center, mark, body);
                }
                if spins {
                    let center = (x + SPINNER / 2.0 + 2.0, row.y + row.h / 2.0);
                    let turn = crate::icons::spin_turn();
                    crate::icons::spinner(frame, center, 5.0, turn, p.accent, body);
                    x += SPINNER;
                }
                let toggle = winc_layout::project_toggle(row, x);
                let direction = match collapsed {
                    true => crate::icons::Direction::Right,
                    false => crate::icons::Direction::Down,
                };
                let over = app.pointer.hover == Hover::ProjectToggle(at);
                let color = if over { p.text } else { p.text_muted };
                let center = (toggle.x + toggle.w / 2.0, toggle.y + toggle.h / 2.0);
                crate::icons::chevron(frame, center, 6.5, direction, color, body);
                toggles.push((at, toggle));
            }
            ProjectRow::Terminal(folder, terminal) => {
                draw_button(frame, p, row, body, hovered, false);
                let indent = match app.project_checkout(folder).1 {
                    true => INDENT,
                    false => 0.0,
                };
                let icon = (row.x + 20.0 + indent, row.y + row.h / 2.0);
                let clip = row.inset(4.0, 0.0).intersect(body);
                match terminal.activity {
                    TermActivity::Running => {
                        let turn = crate::icons::spin_turn();
                        crate::icons::spinner(frame, icon, 5.0, turn, p.accent, clip);
                    }
                    TermActivity::Claude => crate::icons::claude(frame, icon, clip),
                    TermActivity::Idle => {
                        crate::icons::terminal(frame, icon, p.text_dim, clip);
                    }
                }
                let editing = rename.as_mut().filter(|(id, _)| {
                    app.terminal.rename_in_list && current == Some(folder) && *id == terminal.id
                });
                if let Some((_, field)) = editing {
                    let area =
                        Rect::new(row.x + 28.0 + indent, row.y, row.w - 28.0 - indent, row.h)
                            .inset(0.0, 2.0);
                    let focused = app.focus == Focus::TerminalRename;
                    caret = frame.within(body, |frame| {
                        field_box(app, frame, area, p.editor_bg, focused, false);
                        draw_bar_field(app, frame, area.inset(4.0, 0.0), field, "", focused)
                    });
                    continue;
                }
                let mut right = row.right() - 4.0;
                if hovered {
                    let (_, close) = winc_layout::project_buttons(row);
                    let over = app.pointer.hover == Hover::ProjectClose(at);
                    super::top_bar::draw_tab_close(frame, p, close, over, body);
                    right = close.x;
                } else if let Some(mark) = terminal.mark {
                    let center = (right - STATUS / 2.0, row.y + row.h / 2.0);
                    status_dot(frame, p, center, mark, clip);
                    right -= STATUS;
                }
                let text = Rect::new(row.x, row.y, right - row.x, row.h).intersect(body);
                ui_text(
                    frame,
                    app,
                    row.x + 32.0 + indent,
                    row,
                    &terminal.name,
                    p.text_muted,
                    text,
                );
            }
        }
    }
    app.terminal.rename = rename;
    app.link.project_toggles = toggles;
    if let Some(caret) = caret.map(|c| c.intersect(card)).filter(|c| c.w > 0.0) {
        app.ime.cursor = Some(caret);
    }
}
