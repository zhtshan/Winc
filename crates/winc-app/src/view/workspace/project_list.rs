//! 项目列表栏的绘制。

use super::*;
use crate::app::Focus;
use crate::app::workspace::project_list::ProjectRow;

/// 项目名后运行状态图标占的宽度（逻辑像素）。
const SPINNER: f32 = 14.0;

/// 绘制项目列表栏：卡片里每个项目一行，其下是它的终端；当前项目高亮。指针所在的项目行和
/// 标题行右端是「添加项目」按钮。当前项目行右端显示「+」「…」两个按钮，项目名后显示展开、收起箭头；已收起的项目一直显示
/// 箭头，其中有程序运行时箭头前另有转动的圆弧。终端行有程序运行时图标换成转动的圆弧，悬停时右端
/// 显示「×」。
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
    for (at, entry) in app.project_rows().enumerate() {
        let row = winc_layout::project_row(card, at);
        if row.bottom() > card.bottom() {
            break;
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
                draw_button(frame, p, row, card, hovered, on);
                let mut right = row.right() - 4.0;
                if on || hovered {
                    let (plus, more) = winc_layout::project_buttons(row);
                    for (button, over) in [
                        (plus, app.pointer.hover == Hover::ProjectAdd(at)),
                        (more, app.pointer.hover == Hover::ProjectMore(at)),
                    ] {
                        draw_button(frame, p, button, card, over, false);
                    }
                    let center = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    crate::icons::plus(frame, center(plus), 9.0, p.text_muted, card);
                    crate::icons::more(frame, center(more), p.text_muted, card);
                    right = plus.x;
                }
                let name = app.recent_title(folder);
                let color = if on { p.text } else { p.text_muted };
                let collapsed = app.project_collapsed(folder);
                let spins = collapsed && app.project_busy(folder);
                let toggled = on || hovered || collapsed;
                if toggled {
                    right -= winc_layout::PROJECT_TOGGLE;
                }
                if spins {
                    right -= SPINNER;
                }
                let text = Rect::new(row.x, row.y, right - row.x, row.h);
                let clip = text.intersect(card);
                let mut x = ui_text(frame, app, row.x + 8.0, row, &name, color, clip).min(right);
                if spins {
                    let center = (x + SPINNER / 2.0 + 2.0, row.y + row.h / 2.0);
                    let turn = crate::icons::spin_turn();
                    crate::icons::spinner(frame, center, 5.0, turn, p.accent, card);
                    x += SPINNER;
                }
                if toggled {
                    let toggle = winc_layout::project_toggle(row, x);
                    let direction = match collapsed {
                        true => crate::icons::Direction::Right,
                        false => crate::icons::Direction::Down,
                    };
                    let over = app.pointer.hover == Hover::ProjectToggle(at);
                    let color = if over { p.text } else { p.text_muted };
                    let center = (toggle.x + toggle.w / 2.0, toggle.y + toggle.h / 2.0);
                    crate::icons::chevron(frame, center, 6.5, direction, color, card);
                    toggles.push((at, toggle));
                }
            }
            ProjectRow::Terminal(folder, terminal) => {
                draw_button(frame, p, row, card, hovered, false);
                let icon = (row.x + 20.0, row.y + row.h / 2.0);
                let clip = row.inset(4.0, 0.0).intersect(card);
                if terminal.busy {
                    crate::icons::spinner(
                        frame,
                        icon,
                        5.0,
                        crate::icons::spin_turn(),
                        p.accent,
                        clip,
                    );
                } else {
                    crate::icons::terminal(frame, icon, p.text_dim, clip);
                }
                let editing = rename.as_mut().filter(|(id, _)| {
                    app.terminal.rename_in_list && current == Some(folder) && *id == terminal.id
                });
                if let Some((_, field)) = editing {
                    let area = Rect::new(row.x + 28.0, row.y, row.w - 28.0, row.h).inset(0.0, 2.0);
                    let focused = app.focus == Focus::TerminalRename;
                    caret = frame.within(card, |frame| {
                        field_box(app, frame, area, p.editor_bg, focused, false);
                        draw_bar_field(app, frame, area.inset(4.0, 0.0), field, "", focused)
                    });
                    continue;
                }
                let mut right = row.right() - 4.0;
                if hovered {
                    let (_, close) = winc_layout::project_buttons(row);
                    let over = app.pointer.hover == Hover::ProjectClose(at);
                    super::top_bar::draw_tab_close(frame, p, close, over, card);
                    right = close.x;
                }
                let text = Rect::new(row.x, row.y, right - row.x, row.h).intersect(card);
                ui_text(
                    frame,
                    app,
                    row.x + 32.0,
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
