//! 项目面板各行的绘制。

use super::*;
use crate::app::workspace::project_picker::{ProjectAction, ProjectItem};
use crate::app::{PICKER_ICON_X, PICKER_TEXT_X, PickerPart, recent_parents};
use winc_layout::PickerParts;

/// 绘制各行，返回行尾按钮的点击区域。当前项目的名称用强调色；按钮只在选中或悬停的行显示。
pub(in crate::view) fn draw_rows(
    app: &App,
    frame: &mut Frame<'_>,
    parts: &PickerParts,
) -> Vec<(Rect, PickerPart)> {
    let Some(items) = app.overlays.picker.project_items() else {
        return Vec::new();
    };
    let p = &*app.palette;
    let list = parts.list;
    let scroll = app.overlays.picker.scroll.round();
    let folders: Vec<_> = (items.iter())
        .filter_map(|item| match item {
            ProjectItem::Current(f) | ProjectItem::Recent(f) => Some(f.clone()),
            _ => None,
        })
        .collect();
    let parents = recent_parents(&folders, |folder| app.recent_title(folder));
    let open = app.window_projects().count();
    let current = app.session_path();
    let top = app.window_projects().next();
    let bottom = app.window_projects().last();
    let mut hits = Vec::new();
    for i in parts.visible(scroll, items.len()) {
        let item = &items[i];
        let row = parts.row(i, scroll);
        let clip = row.intersect(list);
        let title = match item {
            ProjectItem::CurrentTitle => Some(winc_i18n::t!("menu-project-group-current")),
            ProjectItem::RecentTitle => Some(winc_i18n::t!("menu-project-group-recent")),
            _ => None,
        };
        if let Some(title) = title {
            ui_text(
                frame,
                app,
                row.x + PICKER_ICON_X,
                row,
                title,
                p.text_dim,
                clip,
            );
            continue;
        }
        let selected = i == app.overlays.picker.selected;
        let hovered = matches!(app.pointer.hover,
            Hover::PickerRow(r) | Hover::PickerPart(PickerPart::Project(r, _)) if r == i);
        if selected || hovered {
            let color = if selected {
                p.selected_inactive
            } else {
                p.hover
            };
            frame.rect_clipped(row.inset(6.0, 1.0), RADIUS_ROW, color, clip);
        }
        let folder = match item {
            ProjectItem::Current(folder) | ProjectItem::Recent(folder) => folder,
            _ => {
                let label = match item {
                    ProjectItem::Open => winc_i18n::t!("menu-project-open-folder"),
                    _ => winc_i18n::t!("menu-project-more"),
                };
                ui_text(frame, app, row.x + PICKER_TEXT_X, row, label, p.text, clip);
                continue;
            }
        };
        let cy = icon_center_y(app, row, app.fonts.ui);
        let x = row.x + PICKER_ICON_X;
        if crate::app::recent_host(folder).is_some() {
            let center = (x + icons::FOLDER_WIDTH / 2.0, cy);
            icons::server(frame, center, p.text_muted, clip);
        } else {
            icons::folder(frame, (x, cy - 6.0), false, p.folder, clip);
        }

        let actions: &[ProjectAction] = match item {
            ProjectItem::Current(_) => &[
                ProjectAction::NewWindow,
                ProjectAction::Up,
                ProjectAction::Down,
                ProjectAction::Top,
                ProjectAction::Close,
                ProjectAction::Rename,
            ],
            _ => &[ProjectAction::NewWindow, ProjectAction::Forget],
        };
        // 按钮只在选中或悬停时显示，位置始终预留，名称不会因它们出现而移动。
        let step = BUTTON_SMALL + 2.0;
        let left = row.right() - 8.0 - step * actions.len() as f32;
        if selected || hovered {
            for (n, &action) in actions.iter().enumerate() {
                // 只有一个项目时不能单独移到新窗口。
                if action == ProjectAction::NewWindow
                    && matches!(item, ProjectItem::Current(_))
                    && open < 2
                {
                    continue;
                }
                let button = Rect::new(
                    left + step * n as f32,
                    row.y + 2.0,
                    BUTTON_SMALL,
                    row.h - 4.0,
                );
                let part = PickerPart::Project(i, action);
                // 已在最前的项目不能上移、置顶，已在最后的不能下移：图标置灰。点击区域仍保留，
                // 点它不会落到行上而切换项目。
                let end = match action {
                    ProjectAction::Up | ProjectAction::Top => top,
                    ProjectAction::Down => bottom,
                    _ => None,
                };
                let enabled = end != Some(folder.as_path());
                let over = enabled && app.pointer.hover == Hover::PickerPart(part);
                draw_button(frame, p, button, clip, over, false);
                let at = center(button);
                let color = match enabled {
                    true => p.text_muted,
                    false => p.text_dim.alpha(p.text_dim.a * 0.45),
                };
                draw_action(frame, action, at, color, clip);
                hits.push((button, part));
            }
        }

        let color = match current == Some(folder.as_path()) {
            true => p.accent,
            false => p.text,
        };
        let room = (left - 8.0 - (row.x + PICKER_TEXT_X)).max(0.0);
        let name = app.recent_title(folder);
        let name = ellipsize(frame, &name, app.fonts.ui, room);
        let end = ui_text(frame, app, row.x + PICKER_TEXT_X, row, &name, color, clip);
        // 只有同名的项目显示上级目录。
        let at = folders.iter().position(|f| f == folder);
        let parent = at
            .and_then(|at| parents.get(at))
            .filter(|p| p.keep.is_some());
        let room = left - 8.0 - (end + 8.0);
        if let Some(parent) = parent.filter(|_| room > 20.0) {
            let shown = fit_parent(frame, parent, app.fonts.ui_small, room);
            ui_text_small(frame, app, end + 8.0, row, &shown, p.text_dim, clip);
        }
    }
    hits
}

fn draw_action(
    frame: &mut Frame<'_>,
    action: ProjectAction,
    center: (f32, f32),
    color: Color,
    clip: Rect,
) {
    use crate::icons::Direction;
    match action {
        ProjectAction::NewWindow => icons::external(frame, center, color, clip),
        ProjectAction::Up => icons::chevron(frame, center, 8.0, Direction::Up, color, clip),
        ProjectAction::Down => icons::chevron(frame, center, 8.0, Direction::Down, color, clip),
        ProjectAction::Top => icons::pin(frame, center, color, clip),
        ProjectAction::Close | ProjectAction::Forget => {
            icons::close(frame, center, 6.5, color, clip);
        }
        ProjectAction::Rename => icons::edit(frame, center, color, clip),
    }
}
