//! 项目列表栏的绘制。

use super::*;
use crate::app::workspace::project_list::ProjectRow;

/// 绘制项目列表栏：卡片里每个项目一行，其下是它的终端；当前项目高亮。指针所在的项目行和
/// 当前项目行右端显示「+」「…」两个按钮。
pub(in crate::view) fn draw_project_list(app: &App, frame: &mut Frame<'_>) {
    let l = &app.layout;
    let card = l.projects;
    if card.w <= 0.0 {
        return;
    }
    let p = &*app.palette;
    // 侧栏收起的动画中其内容滑到这一列下面，先用窗口底色盖住整列。
    let column = Rect::new(0.0, 0.0, card.right(), l.status.y);
    frame.surface(column, p.frame_bg);
    frame.surface(card, p.sidebar_bg);
    let current = app.session_path();
    for (at, entry) in app.project_rows().enumerate() {
        let row = winc_layout::project_row(card, at);
        if row.bottom() > card.bottom() {
            break;
        }
        let hovered = matches!(
            app.pointer.hover,
            Hover::Project(i) | Hover::ProjectAdd(i) | Hover::ProjectMore(i) if i == at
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
                let text = Rect::new(row.x, row.y, right - row.x, row.h);
                let clip = text.intersect(card);
                ui_text(frame, app, row.x + 8.0, row, &name, color, clip);
            }
            ProjectRow::Terminal(_, _, name) => {
                draw_button(frame, p, row, card, hovered, false);
                let clip = row.inset(4.0, 0.0).intersect(card);
                let icon = (row.x + 20.0, row.y + row.h / 2.0);
                crate::icons::terminal(frame, icon, p.text_dim, clip);
                ui_text(frame, app, row.x + 32.0, row, name, p.text_muted, clip);
            }
        }
    }
}
