//! 项目列表栏的绘制。

use super::*;

/// 绘制项目列表栏：卡片里每行一个项目名，当前项目高亮。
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
    for (at, folder) in app.state.projects.iter().enumerate() {
        let row = winc_layout::project_row(card, at);
        if row.bottom() > card.bottom() {
            break;
        }
        let on = current == Some(folder.as_path());
        let hovered = app.pointer.hover == Hover::Project(at);
        draw_button(frame, p, row, card, hovered, on);
        let name = winc_editor::display_name(folder);
        let color = if on { p.text } else { p.text_muted };
        let clip = row.inset(4.0, 0.0).intersect(card);
        ui_text(frame, app, row.x + 8.0, row, &name, color, clip);
    }
}
