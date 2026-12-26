//! 项目列表栏：是否显示、各行的内容、点击和行上的菜单。几何见 `winc_layout::project_row`。

use winc_layout::PROJECT_LIST_WIDTH;

use super::*;
use crate::app::input::context_menu::{MenuEntry, MenuTarget, menu_below};
use crate::app::input::mouse::target::Target;
use crate::winc::ProjectRequest;

/// 一个已建立的项目中要列在项目列表里的内容，由应用层提供。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectView {
    /// 项目的目录或项目文件。
    pub folder: PathBuf,
    /// 各终端的编号和名字。
    pub terminals: Vec<(u16, String)>,
}

/// 项目列表中的一行。
#[derive(Debug, Clone, Copy)]
pub(crate) enum ProjectRow<'a> {
    /// 项目。
    Project(&'a Path),
    /// 项目下的一个终端：项目、编号、名字。
    Terminal(&'a Path, u16, &'a str),
}

impl App {
    /// 项目列表栏一列的宽度（逻辑像素），不显示时为 0。
    pub(crate) fn project_list_width(&self) -> f32 {
        let shown = self.link.lists_projects
            && !self.is_settings_window()
            && !self.state.projects.is_empty();
        match shown {
            true => PROJECT_LIST_WIDTH,
            false => 0.0,
        }
    }

    /// 项目列表从上到下的各行：每个项目一行，其下是它的终端。
    pub(crate) fn project_rows(&self) -> impl Iterator<Item = ProjectRow<'_>> {
        self.state.projects.iter().flat_map(|folder| {
            let view = self.link.projects.iter().find(|v| v.folder == *folder);
            let terminals = view.into_iter().flat_map(|v| &v.terminals);
            let terminals =
                terminals.map(move |(id, name)| ProjectRow::Terminal(folder, *id, name.as_str()));
            std::iter::once(ProjectRow::Project(folder)).chain(terminals)
        })
    }

    /// 点 (`x`, `y`)（逻辑像素）处的行号。
    pub(crate) fn project_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.layout.projects;
        winc_layout::project_at(list, self.project_rows().count(), x, y)
    }

    /// 项目列表栏中点 (`x`, `y`) 处的部件。
    pub(in crate::app) fn project_target(&self, x: f32, y: f32) -> Target {
        let Some(at) = self.project_at(x, y) else {
            return Target::ProjectList;
        };
        let row = winc_layout::project_row(self.layout.projects, at);
        let (plus, more) = winc_layout::project_buttons(row);
        match self.project_rows().nth(at) {
            Some(ProjectRow::Project(_)) if plus.contains(x, y) => Target::ProjectAdd(at),
            Some(ProjectRow::Project(_)) if more.contains(x, y) => Target::ProjectMore(at),
            _ => Target::Project(at),
        }
    }

    /// 点击第 `at` 行：项目行切换到该项目，终端行切换过去并聚焦该终端。
    pub(crate) fn press_project_row(&mut self, at: usize) {
        let Some(from) = self.link.key else {
            return;
        };
        let request = match self.project_rows().nth(at) {
            Some(ProjectRow::Project(folder)) if self.session_path() != Some(folder) => {
                ProjectRequest::Show(from, folder.to_path_buf())
            }
            Some(ProjectRow::Terminal(folder, id, _)) => {
                ProjectRequest::Terminal(from, folder.to_path_buf(), Some(id))
            }
            _ => return,
        };
        self.request_project(request);
    }

    /// 在第 `at` 行弹出项目的菜单：`add` 为「+」的新建菜单，否则是「…」和右键的菜单。终端行
    /// 没有菜单。
    pub(crate) fn open_project_row_menu(&mut self, at: usize, add: bool) {
        let Some(ProjectRow::Project(folder)) = self.project_rows().nth(at) else {
            return;
        };
        let folder = folder.to_path_buf();
        let row = winc_layout::project_row(self.layout.projects, at);
        let (plus, more) = winc_layout::project_buttons(row);
        let (target, button) = match add {
            true => (MenuTarget::ProjectAdd(folder), plus),
            false => (MenuTarget::ProjectRow(folder), more),
        };
        self.open_context_menu(target, menu_below(button));
    }

    /// 「…」和右键菜单的各项。已经打开的项目不能再在新窗口中打开。
    pub(crate) fn project_row_menu(&self, folder: &Path) -> Vec<MenuEntry> {
        let opened = self.link.projects.iter().any(|v| v.folder == folder);
        let at = self.state.projects.iter().position(|p| p == folder);
        let last = self.state.projects.len().saturating_sub(1);
        use MenuCommand::*;
        vec![
            MenuEntry::Item(ProjectNewWindow, !opened),
            MenuEntry::Separator,
            MenuEntry::Item(ProjectMoveUp, at.is_some_and(|at| at > 0)),
            MenuEntry::Item(ProjectMoveDown, at.is_some_and(|at| at < last)),
            MenuEntry::Item(ProjectRename, true),
            MenuEntry::Separator,
            MenuEntry::Item(ProjectRemove, true),
        ]
    }

    /// 执行项目菜单中的命令。
    pub(crate) fn run_project_command(&mut self, command: MenuCommand, folder: PathBuf) {
        let from = self.link.key;
        match command {
            MenuCommand::ProjectNewTerminal => {
                if let Some(from) = from {
                    self.request_project(ProjectRequest::Terminal(from, folder, None));
                }
            }
            MenuCommand::ProjectNewWindow => {
                let request = crate::winc::Request::NewWindow(Some(folder));
                self.link.shared.request(request);
            }
            MenuCommand::ProjectMoveUp | MenuCommand::ProjectMoveDown => {
                let up = command == MenuCommand::ProjectMoveUp;
                self.change_recent(super::recent::RecentChange::MoveProject(folder, up));
                self.request_redraw();
            }
            MenuCommand::ProjectRename => self.ask_rename_recent(folder),
            MenuCommand::ProjectRemove => {
                if let Some(from) = from {
                    self.request_project(ProjectRequest::Remove(from, folder));
                }
            }
            _ => {}
        }
    }

    fn request_project(&mut self, request: ProjectRequest) {
        let request = crate::winc::Request::Project(request);
        self.link.shared.request(request);
    }

    /// 移除本项目 `folder` 的第一步：按「关闭目录」的流程确认并关闭终端和标签。结果由应用层
    /// 检查：目录已关闭时从列表移除，用户取消时保持原状。
    pub(crate) fn close_for_removal(&mut self, folder: PathBuf) {
        self.closing.removing = Some(folder);
        self.close_folder();
    }

    /// 切到终端 `id`；`None` 时新建一个终端。
    pub(crate) fn show_project_terminal(&mut self, id: Option<u16>) {
        if !self.terminal_enabled() {
            return;
        }
        match id {
            Some(id) => {
                if self.activate_terminal_menu_target(id).is_some() {
                    self.set_terminal_open(true);
                    self.set_focus(Focus::Terminal);
                }
            }
            None => self.new_default_terminal_tab(),
        }
        self.request_redraw();
    }
}
