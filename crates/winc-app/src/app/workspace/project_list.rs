//! 项目列表栏：是否显示、各行的内容、点击和行上的菜单。几何见 `winc_layout::project_row`。

use std::time::{Duration, Instant};

use winc_layout::{PROJECT_LIST_MAX_WIDTH, PROJECT_LIST_MIN_WIDTH, PROJECT_LIST_WIDTH};

use super::*;
use crate::app::input::context_menu::{MenuEntry, MenuTarget, menu_below};
use crate::app::input::mouse::target::Target;
use crate::app::terminal::{TabMark, TermActivity};
use crate::winc::{ProjectRequest, ProjectShift};

/// 一个已建立的项目中要列在项目列表里的内容，由应用层提供。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectView {
    /// 项目的目录或项目文件。
    pub folder: PathBuf,
    /// 各终端。
    pub terminals: Vec<ProjectTerminal>,
    /// 是否在本系统窗口中。
    pub(crate) here: bool,
    /// 签出的分支名或短提交号；不是本机的 Git 仓库时为 `None`。
    pub branch: Option<String>,
    /// 同一仓库的另一个工作树已列在它前面：缩进显示。
    pub nested: bool,
}

/// 项目列表中列出的一个终端。编号只在所属项目内唯一。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectTerminal {
    pub id: u16,
    pub name: String,
    /// 运行状态。
    pub activity: TermActivity,
    /// 需要用户留意的状态（等待处理、失败、完成未看）。
    pub mark: Option<TabMark>,
}

/// 列表和终端标签上运行状态图标两帧的间隔。长时间运行的程序会持续重绘，间隔取得比动画帧长。
const SPIN_FRAME: Duration = Duration::from_millis(80);

/// 项目列表中的一行。
#[derive(Debug, Clone, Copy)]
pub(crate) enum ProjectRow<'a> {
    /// 项目。
    Project(&'a Path),
    /// 项目下的一个终端。
    Terminal(&'a Path, &'a ProjectTerminal),
}

impl App {
    /// 项目列表栏一列的宽度（逻辑像素），不显示时为 0。
    pub(crate) fn project_list_width(&self) -> f32 {
        let shown = self.offers_project_list() && !self.state.projects_hidden;
        let width = self.state.projects_width.unwrap_or(PROJECT_LIST_WIDTH);
        match shown {
            true => width.clamp(PROJECT_LIST_MIN_WIDTH, PROJECT_LIST_MAX_WIDTH),
            false => 0.0,
        }
    }

    fn offers_project_list(&self) -> bool {
        self.link.lists_projects && !self.is_settings_window()
    }

    /// 本窗口是否管理项目列表。
    pub(in crate::app) fn project_list_offered(&self) -> bool {
        self.offers_project_list()
    }

    /// 顶栏中列表栏的显示、隐藏按钮；不提供列表栏时为空矩形。
    pub(crate) fn projects_toggle_rect(&self) -> cpui_render::Rect {
        match self.offers_project_list() {
            true => winc_layout::projects_toggle(self.left_end()),
            false => cpui_render::Rect::default(),
        }
    }

    /// 顶栏左端固定部件（窗口按钮和列表栏开关）的右端，侧栏开关和标签让到它右边。
    pub(crate) fn top_left_end(&self) -> f32 {
        match self.offers_project_list() {
            true => self.projects_toggle_rect().right(),
            false => self.left_end(),
        }
    }

    /// 显示或隐藏项目列表栏。
    pub(crate) fn toggle_project_list(&mut self) {
        if !self.offers_project_list() {
            return;
        }
        let hidden = !self.state.projects_hidden;
        self.change_recent(super::recent::RecentChange::HideProjects(hidden));
        self.relayout();
        self.request_redraw();
    }

    /// 拖动中把列表栏宽度设为 `width`，并给窗口其余部分留出空间。松开时由
    /// [`Self::remember_project_list_width`] 记录。
    pub(in crate::app) fn drag_project_list(&mut self, width: f32) {
        let room = self.layout.window.w - 320.0;
        let most = room.clamp(PROJECT_LIST_MIN_WIDTH, PROJECT_LIST_MAX_WIDTH);
        let width = width.clamp(PROJECT_LIST_MIN_WIDTH, most).round();
        self.state.projects_width = Some(width);
        self.relayout();
        self.request_redraw();
    }

    /// 把列表栏宽度记进状态文件，并同步到其他项目和窗口。
    pub(in crate::app) fn remember_project_list_width(&mut self) {
        let width = self.state.projects_width.map(|width| width as u16);
        self.change_recent(super::recent::RecentChange::ProjectListWidth(width));
    }

    /// 恢复列表栏的默认宽度。
    pub(in crate::app) fn reset_project_list_width(&mut self) {
        self.state.projects_width = None;
        self.remember_project_list_width();
        self.relayout();
        self.request_redraw();
    }

    /// 把目录或项目文件 `folder` 加入列表并显示，原项目转入后台。
    pub(crate) fn add_picked_project(&mut self, folder: PathBuf) {
        let Some(from) = self.link.key else {
            return;
        };
        self.request_project(ProjectRequest::Show(from, folder));
    }

    /// 切到本窗口中当前项目的前一个（`forward` 为假）或后一个项目，首尾相接。
    pub(crate) fn step_project(&mut self, forward: bool) {
        let Some(from) = self.link.key else {
            return;
        };
        let folders: Vec<&Path> = self.window_projects().collect();
        let current = self.session_path();
        let Some(at) = folders.iter().position(|&f| Some(f) == current) else {
            return;
        };
        let step = if forward { 1 } else { folders.len() - 1 };
        let next = (at + step) % folders.len();
        if next != at {
            let folder = folders[next].to_path_buf();
            self.request_project(ProjectRequest::Show(from, folder));
        }
    }

    /// 项目 `folder` 签出的分支，和它是否缩进显示在同一仓库的项目之下。
    pub(crate) fn project_checkout(&self, folder: &Path) -> (Option<&str>, bool) {
        let view = self.link.projects.iter().find(|v| v.folder == folder);
        view.map_or((None, false), |v| (v.branch.as_deref(), v.nested))
    }

    /// 项目列表中已经打开的项目；不提供列表栏时为空。
    pub(crate) fn opened_projects(&self) -> impl Iterator<Item = &Path> {
        let views = self.offers_project_list().then_some(&self.link.projects);
        views.into_iter().flatten().map(|v| v.folder.as_path())
    }

    /// 项目列表从上到下的各行：本窗口中打开的项目各占一行，其下是它的终端；收起的项目不列出
    /// 终端。
    ///
    /// 顺序由用户调整，切换项目时不重排。最近打开的其他项目在项目面板中列出。
    pub(crate) fn project_rows(&self) -> impl Iterator<Item = ProjectRow<'_>> {
        let views = self.link.projects.iter().filter(|view| view.here);
        views.flat_map(|view| {
            let folder = view.folder.as_path();
            let shown = !self.project_collapsed(folder);
            let terminals = view.terminals.iter().filter(move |_| shown);
            let terminals = terminals.map(move |t| ProjectRow::Terminal(folder, t));
            std::iter::once(ProjectRow::Project(folder)).chain(terminals)
        })
    }

    /// 项目 `folder` 的终端行是否已收起。
    pub(crate) fn project_collapsed(&self, folder: &Path) -> bool {
        self.state.collapsed_projects.iter().any(|p| p == folder)
    }

    /// 项目 `folder` 中是否有终端在运行程序。
    pub(crate) fn project_busy(&self, folder: &Path) -> bool {
        let view = self.link.projects.iter().find(|v| v.folder == folder);
        view.is_some_and(|v| {
            v.terminals
                .iter()
                .any(|t| t.activity == TermActivity::Running)
        })
    }

    /// 项目 `folder` 的各终端中最需要用户留意的状态。
    pub(crate) fn project_mark(&self, folder: &Path) -> Option<TabMark> {
        let view = self.link.projects.iter().find(|v| v.folder == folder)?;
        view.terminals.iter().filter_map(|t| t.mark).min()
    }

    /// 点击第 `at` 行的箭头：收起或展开该项目的终端行。
    pub(crate) fn toggle_project_row(&mut self, at: usize) {
        let Some(ProjectRow::Project(folder)) = self.project_rows().nth(at) else {
            return;
        };
        let collapsed = !self.project_collapsed(folder);
        self.collapse_project(folder.to_path_buf(), collapsed);
    }

    fn collapse_project(&mut self, folder: PathBuf, collapsed: bool) {
        self.change_recent(super::recent::RecentChange::CollapseProject(
            folder, collapsed,
        ));
        self.request_redraw();
    }

    /// 点 (`x`, `y`)（逻辑像素）处的行号。
    pub(crate) fn project_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.layout.projects;
        let count = self.project_rows().count();
        winc_layout::project_at(list, count, self.project_scroll(), x, y)
    }

    /// 项目列表向上滚动的距离（逻辑像素）。行数减少或窗口变高后按新的上限收回。
    pub(crate) fn project_scroll(&self) -> f32 {
        let max =
            winc_layout::project_max_scroll(self.layout.projects, self.project_rows().count());
        self.link.project_scroll.min(max)
    }

    /// 第 `at` 行滚动后的位置。
    pub(crate) fn project_row_rect(&self, at: usize) -> cpui_render::Rect {
        winc_layout::project_row(self.layout.projects, at, self.project_scroll())
    }

    /// 把项目列表向下滚动 `dy`（逻辑像素），负值向上。
    pub(in crate::app) fn scroll_project_list(&mut self, dy: f32) {
        let max =
            winc_layout::project_max_scroll(self.layout.projects, self.project_rows().count());
        let scroll = (self.project_scroll() + dy).clamp(0.0, max);
        if scroll != self.link.project_scroll {
            self.link.project_scroll = scroll;
            self.refresh_pointer_hover();
            self.request_redraw();
        }
    }

    /// 第 `at` 行为项目行时，返回该行和项目的完整路径，用于悬停提示。
    pub(crate) fn project_path_tip(&self, at: usize) -> Option<(cpui_render::Rect, String)> {
        let Some(ProjectRow::Project(folder)) = self.project_rows().nth(at) else {
            return None;
        };
        let mut tip = winc_editor::display_path(folder, None);
        if let (Some(branch), _) = self.project_checkout(folder) {
            tip = format!("{tip} · {branch}");
        }
        Some((self.project_row_rect(at), tip))
    }

    /// 滚动项目列表，使当前项目的行可见：切换项目后列表按打开时间重排。
    pub(in crate::app) fn reveal_current_project(&mut self) {
        let current = self.session_path();
        let at = self
            .project_rows()
            .position(|row| matches!(row, ProjectRow::Project(folder) if Some(folder) == current));
        let Some(at) = at else {
            return;
        };
        let body = winc_layout::project_body(self.layout.projects);
        let row = self.project_row_rect(at);
        if row.y < body.y {
            self.scroll_project_list(row.y - body.y);
        } else if row.bottom() > body.bottom() {
            self.scroll_project_list(row.bottom() - body.bottom());
        }
    }

    /// 项目列表栏中点 (`x`, `y`) 处的部件。
    pub(in crate::app) fn project_target(&self, x: f32, y: f32) -> Target {
        if winc_layout::project_new_button(self.layout.projects).contains(x, y) {
            return Target::ProjectNew;
        }
        let Some(at) = self.project_at(x, y) else {
            return Target::ProjectList;
        };
        let row = self.project_row_rect(at);
        let (plus, more) = winc_layout::project_buttons(row);
        let toggle =
            (self.link.project_toggles.iter()).any(|&(row, rect)| row == at && rect.contains(x, y));
        match self.project_rows().nth(at) {
            // 两个按钮先于箭头判断：未悬停时长名称的箭头排在按钮的位置上，悬停后按钮显示在此处。
            Some(ProjectRow::Project(_)) if plus.contains(x, y) => Target::ProjectAdd(at),
            Some(ProjectRow::Project(_)) if more.contains(x, y) => Target::ProjectMore(at),
            Some(ProjectRow::Project(_)) if toggle => Target::ProjectToggle(at),
            // 终端行的「×」与项目行的「…」位置相同。
            Some(ProjectRow::Terminal(..)) if more.contains(x, y) => Target::ProjectClose(at),
            _ => Target::Project(at),
        }
    }

    /// 点击第 `at` 行：项目行切换到该项目，终端行切换过去并聚焦该终端。`double` 为双击，
    /// 当前项目的终端行改名字。
    pub(crate) fn press_project_row(&mut self, at: usize, double: bool) {
        let Some(from) = self.link.key else {
            return;
        };
        let own = match self.project_rows().nth(at) {
            Some(ProjectRow::Terminal(folder, t)) if self.is_current(folder) => Some(t.id),
            _ => None,
        };
        self.pointer.project_switched = false;
        if double && let Some(id) = own {
            self.rename_project_terminal(id);
            return;
        }
        let request = match self.project_rows().nth(at) {
            Some(ProjectRow::Project(folder)) if self.session_path() != Some(folder) => {
                ProjectRequest::Show(from, folder.to_path_buf())
            }
            Some(ProjectRow::Terminal(folder, t)) => {
                ProjectRequest::Terminal(from, folder.to_path_buf(), Some(t.id))
            }
            _ => return,
        };
        self.pointer.project_switched = own.is_none();
        self.request_project(request);
    }

    fn is_current(&self, folder: &Path) -> bool {
        self.session_path() == Some(folder)
    }

    /// 点击第 `at` 行的「×」：关闭该终端。
    pub(crate) fn close_project_row(&mut self, at: usize) {
        let Some(from) = self.link.key else {
            return;
        };
        let Some(ProjectRow::Terminal(folder, t)) = self.project_rows().nth(at) else {
            return;
        };
        let request = ProjectRequest::CloseTerminal(from, folder.to_path_buf(), t.id);
        self.request_project(request);
    }

    /// 在项目列表中给本项目的终端 `id` 改名字。
    pub(crate) fn rename_project_terminal(&mut self, id: u16) {
        if self.activate_terminal_menu_target(id).is_none() {
            return;
        }
        if let Some(index) = self.terminal.index_of(id) {
            self.open_terminal_rename(index);
            self.terminal.rename_in_list = true;
        }
    }

    /// 第 `at` 行正在项目列表中改名字时返回 `true`。
    pub(crate) fn renaming_project_row(&self, at: usize) -> bool {
        let Some(ProjectRow::Terminal(folder, t)) = self.project_rows().nth(at) else {
            return false;
        };
        self.terminal.rename_in_list
            && self.is_current(folder)
            && self
                .terminal
                .rename
                .as_ref()
                .is_some_and(|(id, _)| *id == t.id)
    }

    /// 列表中有运行中的终端，或终端标签上画着运行状态图标时按 [`SPIN_FRAME`] 重绘，返回下一次要醒来的时刻。
    pub(crate) fn project_spin_tick(&mut self, now: Instant) -> Option<Instant> {
        let listed = self.layout.projects.w > 0.0
            && (self.link.projects.iter()).any(|v| self.project_busy(&v.folder));
        let spinning = self.window.handle.is_some() && (listed || self.link.spin_drawn.get());
        if !spinning {
            self.link.spin_due = None;
            return None;
        }
        if self.link.spin_due.is_none_or(|due| now >= due) {
            self.link.spin_due = Some(now + SPIN_FRAME);
            self.request_redraw();
        }
        self.link.spin_due
    }

    /// 在第 `at` 行弹出菜单：项目行 `add` 为「+」的新建菜单，否则是「…」和右键的菜单；终端行
    /// 是右键的重命名菜单。
    pub(crate) fn open_project_row_menu(&mut self, at: usize, add: bool) {
        let row = self.project_row_rect(at);
        let (plus, more) = winc_layout::project_buttons(row);
        let (target, button) = match self.project_rows().nth(at) {
            Some(ProjectRow::Project(folder)) if add => {
                (MenuTarget::ProjectAdd(folder.to_path_buf()), plus)
            }
            Some(ProjectRow::Project(folder)) => {
                (MenuTarget::ProjectRow(folder.to_path_buf()), more)
            }
            Some(ProjectRow::Terminal(folder, t)) => {
                (MenuTarget::ProjectTerminal(folder.to_path_buf(), t.id), row)
            }
            None => return,
        };
        self.open_context_menu(target, menu_below(button));
    }

    /// 给列表中项目 `folder` 的终端 `id` 改名字；不是当前项目时先切换过去。
    pub(crate) fn rename_listed_terminal(&mut self, folder: PathBuf, id: u16) {
        if self.is_current(&folder) {
            self.rename_project_terminal(id);
        } else if let Some(from) = self.link.key {
            self.request_project(ProjectRequest::RenameTerminal(from, folder, id));
        }
    }

    /// 「…」和右键菜单的各项。已经打开的项目不能再在新窗口中打开；不在本机 Git 仓库中的项目不列出
    /// 新建工作树，Git 模块关闭时也不列出。
    pub(crate) fn project_row_menu(&self, folder: &Path) -> Vec<MenuEntry> {
        let view = self.link.projects.iter().find(|v| v.folder == folder);
        // 项目可以是仓库的子目录，因此逐级向上找。远端目录的查找会阻塞界面线程，不列出。
        let repository = self.git_enabled()
            && !winc_backend::is_remote(folder)
            && winc_editor::git::find_root(folder).is_some();
        let (up, down) = self.project_movable(folder);
        use MenuCommand::*;
        let mut menu = vec![MenuEntry::Item(ProjectNewWindow, view.is_none())];
        if repository {
            menu.push(MenuEntry::Item(NewWorktree, true));
        }
        menu.extend([
            MenuEntry::Separator,
            MenuEntry::Item(ProjectMove(ProjectShift::Up), up),
            MenuEntry::Item(ProjectMove(ProjectShift::Down), down),
            MenuEntry::Separator,
            MenuEntry::Item(ProjectRename, true),
            MenuEntry::Separator,
            MenuEntry::Item(ProjectRemove, true),
        ]);
        menu
    }

    /// 项目 `folder` 能否上移、下移。同一仓库的项目排在一起：主项目固定在本组开头，移动它时
    /// 整组移动；附属工作树在组内移动，到达组的边界后带动整组。
    fn project_movable(&self, folder: &Path) -> (bool, bool) {
        let views: Vec<&ProjectView> = self.link.projects.iter().filter(|v| v.here).collect();
        let Some(at) = views.iter().position(|v| v.folder == folder) else {
            return (false, false);
        };
        let start = views[..=at].iter().rposition(|v| !v.nested).unwrap_or(0);
        let later_group = views[at + 1..].iter().any(|v| !v.nested);
        let up = start > 0 || at > start + 1;
        let down = later_group || (at > start && at + 1 < views.len());
        (up, down)
    }

    /// 执行项目菜单中的命令。
    pub(crate) fn run_project_command(&mut self, command: MenuCommand, folder: PathBuf) {
        let from = self.link.key;
        match command {
            MenuCommand::ProjectNewTerminal => {
                if let Some(from) = from {
                    // 新终端要能在列表中看到。
                    if self.project_collapsed(&folder) {
                        self.collapse_project(folder.clone(), false);
                    }
                    self.request_project(ProjectRequest::Terminal(from, folder, None));
                }
            }
            MenuCommand::ProjectNewWindow => {
                let request = crate::winc::Request::NewWindow(Some(folder));
                self.link.shared.request(request);
            }
            MenuCommand::ProjectRename => self.ask_rename_recent(folder),
            MenuCommand::NewWorktree => {
                if let Some(from) = from {
                    self.request_project(ProjectRequest::NewWorktree(from, folder));
                }
            }
            MenuCommand::ProjectMove(shift) => {
                if let Some(from) = from {
                    self.request_project(ProjectRequest::Move(from, folder, shift));
                }
            }
            MenuCommand::ProjectRemove => {
                if let Some(from) = from {
                    self.request_project(ProjectRequest::Remove(from, folder));
                }
            }
            _ => {}
        }
    }

    /// 发起切换之后提示 `message`：显示在切换后正在显示的项目上，本项目可能已转入后台。
    pub(in crate::app) fn notify_shown_project(&mut self, message: String) {
        match self.link.key {
            Some(from) => self.request_project(ProjectRequest::Notice(from, message)),
            None => self.notify(crate::app::NoticeKind::Info, message),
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
