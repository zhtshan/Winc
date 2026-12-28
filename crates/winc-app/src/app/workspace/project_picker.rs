//! 项目面板：点击侧栏的项目名弹出，复用快速打开的卡片和搜索框。
//!
//! 分「当前窗口」和「最近项目」两组：前者是本系统窗口中打开的项目，顺序由用户调整；后者是
//! 最近列表中的其余目录。末尾两行打开其他目录、弹出原来的项目菜单。

use std::path::{Path, PathBuf};

use super::picker::{PICKER_PAD, PICKER_ROW, PickerMode};
use crate::app::input::context_menu::{MenuTarget, menu_below};
use crate::app::input::palette::{needle, rate};
use crate::app::{App, Focus};
use crate::winc::{ProjectRequest, ProjectShift, Request};
use cpui_render::Rect;
use winc_theme::BAR_HEIGHT;

/// 项目面板的宽度（逻辑像素）：放得下项目名、上级目录和一排按钮。
const WIDTH: f32 = 420.0;

/// 项目面板中的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectItem {
    /// 「当前窗口」分组标题。
    CurrentTitle,
    /// 本窗口中打开的项目。
    Current(PathBuf),
    /// 「最近项目」分组标题。
    RecentTitle,
    /// 最近打开、不在本窗口中的项目。
    Recent(PathBuf),
    /// 在系统对话框中选目录打开。
    Open,
    /// 弹出项目菜单。
    More,
}

impl ProjectItem {
    fn selectable(&self) -> bool {
        !matches!(self, Self::CurrentTitle | Self::RecentTitle)
    }

    /// 是否指同一个项目或操作；项目换了分组仍算同一个。
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Current(a) | Self::Recent(a), Self::Current(b) | Self::Recent(b)) => a == b,
            _ => self == other,
        }
    }
}

/// 项目行右端的按钮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectAction {
    /// 在新系统窗口中打开。
    NewWindow,
    /// 上移一位。
    Up,
    /// 下移一位。
    Down,
    /// 移到最前。
    Top,
    /// 关闭项目，仍留在最近列表中。
    Close,
    /// 重命名。
    Rename,
    /// 从最近列表中移除。
    Forget,
}

impl ProjectAction {
    /// 悬停提示。
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NewWindow => winc_i18n::t!("menu-project-new-window"),
            Self::Up => winc_i18n::t!("menu-project-move-up"),
            Self::Down => winc_i18n::t!("menu-project-move-down"),
            Self::Top => winc_i18n::t!("menu-project-move-top"),
            Self::Close => winc_i18n::t!("menu-project-close"),
            Self::Rename => winc_i18n::t!("menu-project-rename"),
            Self::Forget => winc_i18n::t!("menu-project-forget"),
        }
    }
}

impl App {
    /// 点击项目名：列表可用时弹出项目面板，否则弹出项目菜单。再点一次收起面板。
    pub(in crate::app) fn open_project_picker(&mut self) {
        if self.project_list_offered() && self.overlays.picker.open {
            let shown = self.overlays.picker.project_items().is_some();
            self.close_picker();
            if shown {
                return;
            }
        }
        if !self.project_list_offered() {
            return self.open_project_menu();
        }
        self.finish_name_input();
        self.overlays.picker.mode = PickerMode::Projects(Vec::new());
        self.overlays.picker.log_choices = None;
        self.overlays.picker.tab_windows = None;
        self.overlays.picker.open = true;
        // 不记下当前标签时，`relayout` 会认为标签换了而立即关闭面板。
        self.overlays.picker.doc = self.editor.active().map(|d| d.id);
        self.overlays.picker.input.set_text("");
        self.set_focus(Focus::Picker);
        self.picker_refresh();
        self.relayout();
        self.reset_blink();
        self.request_redraw();
    }

    /// 按查询重建各行。没有匹配项目的分组不列出。
    pub(in crate::app) fn project_picker_refresh(&mut self) {
        let needle = needle(self.overlays.picker.input.text());
        let found = |folder: &Path| {
            needle.is_empty()
                || rate(&needle, &self.recent_title(folder)).is_some()
                || rate(&needle, &winc_editor::display_path(folder, None)).is_some()
        };
        let current: Vec<&Path> = self.window_projects().filter(|f| found(f)).collect();
        let recent: Vec<&PathBuf> = (self.state.recent.iter())
            .filter(|folder| !self.window_projects().any(|open| open == *folder))
            .filter(|folder| found(folder))
            .collect();
        let mut items = Vec::new();
        if !current.is_empty() {
            items.push(ProjectItem::CurrentTitle);
            items.extend(
                current
                    .iter()
                    .map(|f| ProjectItem::Current(f.to_path_buf())),
            );
        }
        if !recent.is_empty() {
            items.push(ProjectItem::RecentTitle);
            items.extend(recent.into_iter().cloned().map(ProjectItem::Recent));
        }
        items.extend([ProjectItem::Open, ProjectItem::More]);
        // 默认选中第一个不是当前项目的项目行，回车即可切换。
        let session = self.session_path();
        let selected = (items.iter())
            .position(|item| match item {
                ProjectItem::Current(f) | ProjectItem::Recent(f) => Some(f.as_path()) != session,
                _ => false,
            })
            .or_else(|| items.iter().position(ProjectItem::selectable));
        self.overlays.picker.selected = selected.unwrap_or(0);
        self.overlays.picker.hits = (0..items.len()).collect();
        self.overlays.picker.mode = PickerMode::Projects(items);
    }

    /// 本系统窗口中打开的项目，按列表顺序。
    pub(crate) fn window_projects(&self) -> impl Iterator<Item = &Path> {
        let views = self.link.projects.iter().filter(|view| view.here);
        views.map(|view| view.folder.as_path())
    }

    /// 项目列表变化后重建打开着的面板，选中项仍是原来的项目，已不在列表中时留在原来的行号。
    pub(crate) fn refresh_project_picker(&mut self) {
        if !self.overlays.picker.open || self.overlays.picker.project_items().is_none() {
            return;
        }
        let (selected, scroll) = (self.overlays.picker.selected, self.overlays.picker.scroll);
        let items = self.overlays.picker.project_items();
        let chosen = items.and_then(|items| items.get(selected)).cloned();
        self.project_picker_refresh();
        let at = chosen.and_then(|chosen| {
            let items = self.overlays.picker.project_items()?;
            items.iter().position(|item| item.same_target(&chosen))
        });
        let last = self.overlays.picker.hits.len().saturating_sub(1);
        self.overlays.picker.selected = at.unwrap_or(selected.min(last));
        self.overlays.picker.scroll = scroll;
        self.hits.picker_parts.clear();
        self.relayout();
        self.request_redraw();
    }

    /// 把面板放到项目名下方，高度按行数，放不下时滚动。
    pub(crate) fn place_project_picker(&mut self, window: (f32, f32)) {
        let Some(items) = self.overlays.picker.project_items() else {
            return;
        };
        if !self.overlays.picker.open {
            return;
        }
        let anchor = self.hits.project;
        let y = anchor.bottom() + 4.0;
        let chrome = BAR_HEIGHT + 2.0 * PICKER_PAD;
        let room = window.1 - self.layout.status.h - y - 8.0 - chrome;
        let fit = ((room / PICKER_ROW).floor().max(1.0) as usize).min(items.len().max(1));
        let w = WIDTH.min(window.0 - 16.0).max(0.0);
        let x = anchor.x.min(window.0 - w - 8.0).max(8.0);
        self.layout.picker = Rect::new(x, y.round(), w, chrome + fit as f32 * PICKER_ROW);
    }

    /// 第 `row` 行能否选中；不是项目面板时为 `true`。
    pub(in crate::app) fn project_row_selectable(&self, row: usize) -> bool {
        let items = self.overlays.picker.project_items();
        items.is_none_or(|items| items.get(row).is_some_and(ProjectItem::selectable))
    }

    /// 项目面板中上下移动一次后选中的行：跳过分组标题，到头时不动。
    pub(in crate::app) fn project_picker_step(&self, down: bool) -> usize {
        let from = self.overlays.picker.selected;
        let count = self.overlays.picker.hits.len();
        let mut rows: Box<dyn Iterator<Item = usize>> = match down {
            true => Box::new(from + 1..count),
            false => Box::new((0..from).rev()),
        };
        rows.find(|&row| self.project_row_selectable(row))
            .unwrap_or(from)
    }

    /// 打开选中的一行。
    pub(in crate::app) fn project_picker_accept(&mut self) {
        let items = self.overlays.picker.project_items();
        let Some(item) = items.and_then(|i| i.get(self.overlays.picker.selected)) else {
            return;
        };
        let item = item.clone();
        let new_window = self.new_window_held();
        let anchor = self.hits.project;
        match item {
            ProjectItem::CurrentTitle | ProjectItem::RecentTitle => {}
            ProjectItem::Current(folder) | ProjectItem::Recent(folder) => {
                self.close_picker();
                if new_window {
                    self.project_to_new_window(folder);
                } else if self.session_path() != Some(folder.as_path()) {
                    if !self.may_exist(&folder) {
                        return self.remove_recent(folder, true);
                    }
                    if let Some(from) = self.link.key {
                        self.send_project(ProjectRequest::Show(from, folder));
                    }
                }
            }
            ProjectItem::Open => {
                self.close_picker();
                self.choose_folder_to_open();
            }
            ProjectItem::More => {
                self.close_picker();
                self.git_discover();
                self.open_context_menu(MenuTarget::Project, menu_below(anchor));
            }
        }
    }

    /// 点击第 `row` 行的按钮 `action`。调整顺序和移除后面板保持打开。
    pub(in crate::app) fn press_project_action(&mut self, row: usize, action: ProjectAction) {
        let items = self.overlays.picker.project_items();
        let folder = match items.and_then(|i| i.get(row)) {
            Some(ProjectItem::Current(f) | ProjectItem::Recent(f)) => f.clone(),
            _ => return,
        };
        let Some(from) = self.link.key else {
            return;
        };
        let shift = |shift| ProjectRequest::Move(from, folder.clone(), shift);
        match action {
            ProjectAction::Up => self.send_project(shift(ProjectShift::Up)),
            ProjectAction::Down => self.send_project(shift(ProjectShift::Down)),
            ProjectAction::Top => self.send_project(shift(ProjectShift::Top)),
            ProjectAction::Forget => self.remove_recent(folder, true),
            ProjectAction::NewWindow => {
                self.close_picker();
                self.project_to_new_window(folder);
            }
            ProjectAction::Close => {
                self.close_picker();
                self.send_project(ProjectRequest::Close(from, folder));
            }
            ProjectAction::Rename => {
                self.close_picker();
                self.ask_rename_recent(folder);
            }
        }
    }

    /// 本窗口中的项目整体移到新系统窗口（终端继续运行），其余项目在新窗口中打开。
    fn project_to_new_window(&mut self, folder: PathBuf) {
        let open = self.window_projects().any(|f| f == folder);
        match self.link.key {
            Some(from) if open => self.send_project(ProjectRequest::Detach(from, folder)),
            _ => self.link.shared.request(Request::NewWindow(Some(folder))),
        }
    }

    fn send_project(&mut self, request: ProjectRequest) {
        self.link.shared.request(Request::Project(request));
    }
}
