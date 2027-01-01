//! 单窗口多项目：一个系统窗口容纳一组项目，每个项目一个 [`App`](crate::app::App)，只显示
//! 其中一个。
//!
//! 同组的各项目记着相同的 [`Slot::group`]，组内恰有一个持有系统窗口（[`Slot::shown`]）；其余
//! 在后台继续处理终端等事件。后台项目第一次被点到时才创建。
//!
//! 后台项目没有系统窗口，弹不出确认框：需要向用户确认时先把它切到前台。关闭系统窗口时一并
//! 关闭组内的后台项目。

use std::path::{Path, PathBuf};

use super::{Recipient, Request, Slot, UserEvent, Winc, WindowKey};
use crate::app::RecentChange;
use crate::app::workspace::project_list::{ProjectTerminal, ProjectView};
use winit::application::ApplicationHandler;
use winit::event_loop::ActiveEventLoop;

/// 项目列表栏发起的操作。第一项是发起的项目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectRequest {
    /// 显示项目。
    Show(WindowKey, PathBuf),
    /// 显示项目并切到编号指定的终端；没有编号时新建一个。
    Terminal(WindowKey, PathBuf, Option<u16>),
    /// 显示项目并给编号指定的终端改名字。
    RenameTerminal(WindowKey, PathBuf, u16),
    /// 关闭项目中编号指定的终端。
    CloseTerminal(WindowKey, PathBuf, u16),
    /// 显示项目并打开新建工作树对话框。
    NewWorktree(WindowKey, PathBuf),
    /// 在所在系统窗口正在显示的项目上提示一条消息。
    Notice(WindowKey, String),
    /// 从列表中移除项目。
    Remove(WindowKey, PathBuf),
    /// 关闭系统窗口，含组内的后台项目；为真时放弃当前项目的修改。
    CloseWindow(WindowKey, bool),
    /// 调整项目在系统窗口中的顺序。
    Move(WindowKey, PathBuf, ProjectShift),
    /// 关闭项目，仍留在最近列表中。
    Close(WindowKey, PathBuf),
    /// 把项目移到新的系统窗口。
    Detach(WindowKey, PathBuf),
}

/// 项目在系统窗口中移动的方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectShift {
    /// 上移一位。
    Up,
    /// 下移一位。
    Down,
    /// 移到最前。
    Top,
}

/// 目录还没有打开的项目。
#[derive(Debug, Clone)]
pub(super) struct Deferred {
    /// 目录或项目文件。
    path: PathBuf,
    /// 打开后作为窗口目录的那个目录。
    root: PathBuf,
}

impl Deferred {
    fn new(path: PathBuf) -> Self {
        use crate::app::workspace::project::{is_project, project_folders};
        // 远端项目文件不在界面线程上读取。
        let local = !winc_backend::is_remote(&path) && is_project(&path);
        let root = match local.then(|| project_folders(&path)) {
            Some(Ok(project)) => project.root,
            _ => path.clone(),
        };
        Deferred { path, root }
    }
}

impl Slot {
    /// 是否是还没有加载的占位项目。
    fn is_placeholder(&self) -> bool {
        self.deferred.is_some() && !self.adopted
    }

    /// 窗口的目录，含还没有打开的：按目录查找窗口时都要能找到。
    pub(super) fn root(&self) -> Option<&Path> {
        let pending = || self.deferred.as_ref().map(|d| d.root.as_path());
        self.app.editor.root().or_else(pending)
    }

    /// 本项目的目录或项目文件，含尚未加载的；没有打开目录时为 `None`。
    pub(super) fn project(&self) -> Option<&Path> {
        let pending = || self.deferred.as_ref().map(|d| d.path.as_path());
        self.app.session_path().or_else(pending)
    }
}

impl Winc {
    /// 执行项目列表栏发起的操作，返回需要应用层另行办理的请求。
    pub(super) fn project_request(&mut self, request: ProjectRequest) -> Option<Request> {
        match request {
            // 目录可能选自系统对话框，期间发起的项目已转入后台：改由同组正在显示的项目打开。
            ProjectRequest::Show(from, folder) => {
                let group = self.slot(from)?.group;
                self.show_project(self.shown_in(group)?, folder)
            }
            ProjectRequest::Terminal(from, folder, id) => self.project_terminal(from, folder, id),
            ProjectRequest::RenameTerminal(from, folder, id) => {
                self.rename_project_terminal(from, folder, id)
            }
            ProjectRequest::CloseTerminal(from, folder, id) => {
                self.close_project_terminal(from, folder, id)
            }
            ProjectRequest::NewWorktree(from, folder) => self.new_project_worktree(from, folder),
            ProjectRequest::Notice(from, message) => {
                let group = self.slot(from)?.group;
                let shown = self.shown_in(group)?;
                self.by_key(shown)?
                    .notify(crate::app::NoticeKind::Info, message);
                None
            }
            ProjectRequest::Remove(from, folder) => self.remove_project(from, folder),
            ProjectRequest::Move(from, folder, shift) => {
                self.move_project(from, &folder, shift);
                None
            }
            ProjectRequest::Close(from, folder) => self.close_project(from, folder),
            ProjectRequest::Detach(from, folder) => {
                let group = self.slot(from)?.group;
                let key = self.project_window(&folder)?;
                // 尚未加载的项目没有终端和标签，直接在新窗口中打开。
                if self.slot(key)?.is_placeholder() {
                    self.windows.retain(|slot| slot.key != key);
                    return Some(Request::NewWindow(Some(folder)));
                }
                let count = self.windows.iter().filter(|s| s.group == group).count();
                (count > 1).then_some(Request::Detach(key))
            }
            ProjectRequest::CloseWindow(key, discard) => {
                self.close_group(key, discard);
                None
            }
        }
    }

    /// 显示项目 `folder` 并切到终端 `id`，没有 `id` 时新建一个。
    fn project_terminal(
        &mut self,
        from: WindowKey,
        folder: PathBuf,
        id: Option<u16>,
    ) -> Option<Request> {
        let request = self.show_project(from, folder.clone());
        let key = match &request {
            // 项目没能打开（或远端项目还在连接）时不建终端，避免建在原来的项目里。
            None => self.project_window(&folder)?,
            Some(Request::Focus(key, _)) => *key,
            Some(_) => return request,
        };
        self.by_key(key)?.show_project_terminal(id);
        request
    }

    /// 切到项目 `folder` 的终端 `id` 并给它改名字。
    fn rename_project_terminal(
        &mut self,
        from: WindowKey,
        folder: PathBuf,
        id: u16,
    ) -> Option<Request> {
        let key = self.project_window(&folder)?;
        let request = self.project_terminal(from, folder, Some(id));
        // 没能切过去时不改名字：后台项目没有窗口，看不到输入框。
        if self.slot(key).is_some_and(|slot| slot.shown) {
            self.by_key(key)?.rename_project_terminal(id);
        }
        request
    }

    /// 切到项目 `folder` 并打开新建工作树对话框。
    fn new_project_worktree(&mut self, from: WindowKey, folder: PathBuf) -> Option<Request> {
        let request = self.show_project(from, folder.clone());
        // 没能切过去时不打开对话框：后台项目没有窗口，看不到它。
        let key = self.project_window(&folder)?;
        if self.slot(key).is_some_and(|slot| slot.shown) {
            self.by_key(key)?.ask_new_worktree();
        }
        request
    }

    /// 关闭项目的终端。需要确认时先切到该项目：后台项目没有窗口，弹不出确认框。
    fn close_project_terminal(
        &mut self,
        from: WindowKey,
        folder: PathBuf,
        id: u16,
    ) -> Option<Request> {
        let key = self.project_window(&folder)?;
        let app = self.by_key(key)?;
        if !app.terminal_close_asks(id) {
            app.close_terminal_by_id(id);
            app.request_redraw();
            return None;
        }
        let request = self.project_terminal(from, folder, Some(id));
        // 没能切过去时保留终端，不能不经确认就关闭。
        if self.slot(key).is_some_and(|slot| slot.shown) {
            self.by_key(key)?.close_terminal_by_id(id);
        }
        request
    }

    /// 移除项目。已经建立的项目先切到前台，按「关闭目录」的流程确认和关闭，完成后由
    /// [`Self::settle_projects`] 从列表中去掉。
    fn remove_project(&mut self, from: WindowKey, folder: PathBuf) -> Option<Request> {
        let Some(key) = self.project_window(&folder) else {
            let app = self.by_key(from)?;
            app.change_recent(RecentChange::Folder(folder));
            app.relayout();
            app.request_redraw();
            return None;
        };
        if self.drop_deferred(key) {
            self.by_key(from)?
                .change_recent(RecentChange::Folder(folder));
            return None;
        }
        let group = self.slot(from)?.group;
        let other = self.slot(key)?.group;
        let elsewhere = other != group && self.shown_in(other).is_some();
        if !elsewhere {
            self.slot_mut(key)?.group = group;
        }
        let shown = self.shown_in(group).filter(|shown| *shown != key);
        self.by_key(key)?.closing.return_to = shown;
        self.switch_to(key);
        self.by_key(key)?.close_for_removal(folder);
        elsewhere.then_some(Request::Focus(key, None))
    }

    /// `key` 是尚未加载的项目时直接去掉：它没有需要确认和关闭的内容。返回是否去掉了。
    fn drop_deferred(&mut self, key: WindowKey) -> bool {
        let deferred = self.slot(key).is_some_and(Slot::is_placeholder);
        if deferred {
            self.windows.retain(|slot| slot.key != key);
            self.refresh_shared();
        }
        deferred
    }

    /// 调整组内项目的先后：只在本组项目占据的位置之间交换，其他窗口的顺序不变。
    ///
    /// 同一仓库的项目排在一起：附属工作树之间可以互换，越出本仓库时整组移动。
    fn move_project(&mut self, from: WindowKey, folder: &Path, shift: ProjectShift) {
        let Some(group) = self.slot(from).map(|slot| slot.group) else {
            return;
        };
        let mut blocks = self.repo_blocks(group);
        let is = |key: &WindowKey| self.slot(*key).and_then(Slot::project) == Some(folder);
        let found = (blocks.iter().enumerate())
            .find_map(|(b, block)| Some((b, block.iter().position(is)?)));
        let Some((b, at)) = found else {
            return;
        };
        let last = blocks[b].len() - 1;
        match shift {
            ProjectShift::Up if at > 1 => blocks[b].swap(at, at - 1),
            ProjectShift::Down if at > 0 && at < last => blocks[b].swap(at, at + 1),
            ProjectShift::Up if b > 0 => blocks.swap(b, b - 1),
            ProjectShift::Down if b + 1 < blocks.len() => blocks.swap(b, b + 1),
            ProjectShift::Top => {
                if at > 1 {
                    let key = blocks[b].remove(at);
                    blocks[b].insert(1, key);
                }
                let block = blocks.remove(b);
                blocks.insert(0, block);
            }
            _ => {}
        }
        self.arrange(group, &blocks.concat());
    }

    /// 关闭项目但保留在最近列表中，确认和关闭的流程与移除相同。
    fn close_project(&mut self, from: WindowKey, folder: PathBuf) -> Option<Request> {
        let key = self.project_window(&folder)?;
        if self.drop_deferred(key) {
            return None;
        }
        let request = self.remove_project(from, folder);
        self.by_key(key)?.closing.keep_recent = true;
        request
    }

    /// 关闭系统窗口：先向用户确认组内后台项目中运行的程序。后台项目有需要逐个询问的未保存内容
    /// 时改为切到该项目，由用户处理。
    fn close_group(&mut self, key: WindowKey, discard: bool) {
        let Some(group) = self.slot(key).map(|slot| slot.group) else {
            return;
        };
        let background = |slot: &&Slot| slot.group == group && !slot.shown;
        let unsaved = (self.windows.iter())
            .filter(background)
            .find(|slot| slot.app.asks_before_closing());
        if let Some(found) = unsaved.map(|slot| slot.key) {
            self.switch_to(found);
            return;
        }
        let busy: Vec<String> = (self.windows.iter())
            .filter(background)
            .flat_map(|slot| slot.app.busy_programs())
            .collect();
        if let Some(app) = self.by_key(key) {
            app.close_window_group(&busy, discard);
        }
    }

    /// 把后台项目的终端提醒转给同一系统窗口中正在显示的项目。
    pub(super) fn forward_alerts(&mut self) {
        for at in 0..self.windows.len() {
            let slot = &mut self.windows[at];
            if slot.app.link.alerts.is_empty() {
                continue;
            }
            let alerts = std::mem::take(&mut slot.app.link.alerts);
            let group = slot.group;
            let Some(folder) = slot.app.session_path().map(Path::to_path_buf) else {
                continue;
            };
            let Some(shown) = self.shown_in(group) else {
                continue;
            };
            let Some(app) = self.by_key(shown) else {
                continue;
            };
            let name = app.recent_title(&folder);
            for message in alerts {
                app.background_alert(&name, message);
            }
        }
    }

    /// 完成需要等用户确认的项目操作：移除项目，和关闭系统窗口后关闭组内的后台项目。
    pub(super) fn settle_projects(&mut self) {
        let keys: Vec<WindowKey> = (self.windows.iter())
            .filter(|slot| slot.app.closing.removing.is_some() || slot.app.closing.close_group)
            .map(|slot| slot.key)
            .collect();
        for key in keys {
            self.finish_removal(key);
            self.finish_group_close(key);
        }
        let waiting = |slot: &&Slot| !slot.shown && slot.app.awaits_save_choice();
        if let Some(key) = self.windows.iter().find(waiting).map(|slot| slot.key) {
            self.present_background_prompt(key);
        }
    }

    /// 后台项目 `key` 在等保存回答时切到前台并弹出提示框；否则不做任何事。
    pub(super) fn present_background_prompt(&mut self, key: WindowKey) {
        let waiting = |slot: &Slot| !slot.shown && slot.app.awaits_save_choice();
        if !self.slot(key).is_some_and(waiting) {
            return;
        }
        self.switch_to(key);
        if let Some(app) = self.by_key(key) {
            app.present_save_choice();
        }
    }

    fn finish_removal(&mut self, key: WindowKey) {
        let Some(app) = self.by_key(key) else {
            return;
        };
        if app.editor.workspace.is_some() {
            // 目录还开着且没有在等回答：用户取消了。
            if !app.closing_pending() {
                app.closing.removing = None;
                app.closing.keep_recent = false;
                app.closing.return_to = None;
            }
            return;
        }
        let Some(folder) = app.closing.removing.take() else {
            return;
        };
        // 移除后不再以占位信息列出。
        if let Some(slot) = self.slot_mut(key) {
            slot.deferred = None;
        }
        let Some(app) = self.by_key(key) else {
            return;
        };
        let keep = std::mem::take(&mut app.closing.keep_recent);
        let return_to = app.closing.return_to.take();
        if !keep {
            app.change_recent(RecentChange::Folder(folder));
        }
        app.relayout();
        app.request_redraw();
        // 还留着未命名的文档时停在这里，切走后这些文档无法从列表切回。
        if !app.is_blank() {
            return;
        }
        // 只关闭时不接着打开最近的项目，否则会把刚关掉的项目又打开。
        let next = app.state.recent.first().filter(|_| !keep).cloned();
        let Some(group) = self.slot(key).map(|slot| slot.group) else {
            return;
        };
        // 优先切回发起移除时正在显示的项目。
        let sibling = (self.windows.iter())
            .filter(|slot| slot.group == group && !slot.shown)
            .min_by_key(|slot| Some(slot.key) != return_to)
            .map(|slot| slot.key);
        if let Some(sibling) = sibling {
            self.switch_to(sibling);
            self.windows.retain(|slot| slot.key != key);
            self.refresh_shared();
        } else if let Some(next) = next
            && let Some(request) = self.show_project(key, next)
        {
            self.shared.request(request);
        }
    }

    fn finish_group_close(&mut self, key: WindowKey) {
        let Some(slot) = self
            .slot_mut(key)
            .filter(|slot| slot.app.closing.close_group)
        else {
            return;
        };
        if !slot.app.window.hidden {
            if !slot.app.closing_pending() {
                slot.app.closing.close_group = false;
            }
            return;
        }
        slot.app.closing.close_group = false;
        let group = slot.group;
        for slot in &mut self.windows {
            if slot.group == group && !slot.shown {
                slot.app.close_background_project();
            }
        }
    }

    /// 把各项目的终端交给每个项目的列表显示；内容没变时不分配内存。
    pub(super) fn sync_project_views(&mut self) {
        self.refresh_checkouts();
        self.group_worktrees();
        let checkouts = &self.checkouts;
        let opened = || {
            (self.windows.iter()).filter_map(|slot| {
                let checkout = slot.root().and_then(|root| checkouts.get(root));
                Some((slot.project()?, slot.group, &slot.app, checkout))
            })
        };
        let same = |views: &[ProjectView], own| {
            views.len() == opened().count()
                && views
                    .iter()
                    .zip(opened())
                    .all(|(view, (folder, group, app, checkout))| {
                        view.folder == folder
                            && view.here == (group == own)
                            && view.branch.as_deref() == checkout.and_then(|c| c.branch())
                            && (view.terminals.iter())
                                .map(|t| (t.id, t.name.as_str(), t.activity, t.mark))
                                .eq(app.terminal_rows())
                    })
        };
        let background = |group| {
            (self.windows.iter())
                .filter(|slot| slot.group == group)
                .count()
                > 1
        };
        let stale = self.windows.iter().any(|slot| {
            !same(&slot.app.link.projects, slot.group)
                || slot.app.link.has_background != background(slot.group)
        });
        if !stale {
            return;
        }
        let views: Vec<(WindowKey, ProjectView)> = opened()
            .map(|(folder, group, app, checkout)| {
                let terminals = (app.terminal_rows())
                    .map(|(id, name, activity, mark)| ProjectTerminal {
                        id,
                        name: name.to_owned(),
                        activity,
                        mark,
                    })
                    .collect();
                let view = ProjectView {
                    folder: folder.to_path_buf(),
                    terminals,
                    here: false,
                    branch: checkout.and_then(|c| c.branch()).map(str::to_owned),
                    nested: false,
                };
                (group, view)
            })
            .collect();
        let groups: Vec<WindowKey> = self.windows.iter().map(|slot| slot.group).collect();
        for slot in &mut self.windows {
            let count = groups.iter().filter(|&&group| group == slot.group).count();
            slot.app.link.has_background = count > 1;
            let own: Vec<ProjectView> = (views.iter().enumerate())
                .map(|(at, (group, view))| {
                    let repo = |folder: &Path| checkouts.repo_of(folder);
                    let mine = repo(&view.folder);
                    let nested = mine.is_some()
                        && (views[..at].iter()).any(|(g, v)| g == group && repo(&v.folder) == mine);
                    ProjectView {
                        here: *group == slot.group,
                        nested,
                        ..view.clone()
                    }
                })
                .collect();
            if slot.app.link.projects != own {
                slot.app.link.projects = own;
                slot.app.refresh_project_picker();
                slot.app.request_redraw();
            }
        }
    }

    /// 启动时调用：记下上次各系统窗口并列的项目 `groups`，只留下含 `restored`（这次会恢复的
    /// 目录）的各组。
    pub(crate) fn restore_projects(&mut self, groups: Vec<Vec<PathBuf>>, restored: &[PathBuf]) {
        self.restoring_projects = groups
            .into_iter()
            .filter(|group| group.iter().any(|folder| restored.contains(folder)))
            .collect();
    }

    /// 某一组中的项目已经显示在系统窗口中时，把组内其余项目加回它的列表，只占位不加载。
    ///
    /// 远端项目要等连接完成，因此每个事件之后都检查一次。
    pub(super) fn restore_background_projects(&mut self) {
        // 目录已经打开的不再需要占位信息。
        for slot in &mut self.windows {
            if slot.app.session_path().is_some() {
                slot.deferred = None;
            }
        }
        if self.restoring_projects.is_empty() {
            return;
        }
        let shown = (self.restoring_projects.iter().enumerate()).find_map(|(at, group)| {
            let slot = (self.windows.iter()).find(|slot| {
                slot.shown && slot.project().is_some_and(|p| group.iter().any(|f| f == p))
            })?;
            Some((at, slot.key))
        });
        let Some((at, key)) = shown else {
            return;
        };
        let folders = self.restoring_projects.remove(at);
        let Some(template) = self.template.clone() else {
            return;
        };
        let Some(app) = self.by_key(key) else {
            return;
        };
        let (config, fonts) = (app.config.clone(), app.fonts());
        let opens: Vec<bool> = (folders.iter())
            .map(|folder| match winc_backend::locate(folder) {
                Some(at) => app.target_allowed(&at.target),
                None => {
                    winc_backend::fs::is_dir(folder)
                        || crate::app::workspace::project::is_project(folder)
                }
            })
            .collect();
        let Some(group) = self.slot(key).map(|slot| slot.group) else {
            return;
        };
        for (folder, opens) in folders.iter().zip(opens) {
            if !opens || self.project_window(folder).is_some() {
                continue;
            }
            let added = self.add_app(template.clone(), config.clone(), fonts.clone());
            if let Some(slot) = self.slot_mut(added) {
                slot.group = group;
                slot.shown = false;
                slot.adopted = false;
                slot.deferred = Some(Deferred::new(folder.clone()));
            }
        }
        self.order_group(group, &folders);
    }

    /// 按 `folders` 的先后排列组 `group` 中的项目。
    fn order_group(&mut self, group: WindowKey, folders: &[PathBuf]) {
        let mut keys: Vec<(usize, WindowKey)> = (self.windows.iter())
            .filter(|slot| slot.group == group)
            .map(|slot| {
                let rank = folders.iter().position(|f| slot.project() == Some(f));
                (rank.unwrap_or(folders.len()), slot.key)
            })
            .collect();
        keys.sort_by_key(|&(rank, _)| rank);
        let keys: Vec<WindowKey> = keys.into_iter().map(|(_, key)| key).collect();
        self.arrange(group, &keys);
    }

    /// 把组 `group` 中的项目按 `keys` 的先后放到本组占据的各个位置上。
    pub(super) fn arrange(&mut self, group: WindowKey, keys: &[WindowKey]) {
        let places: Vec<usize> = (self.windows.iter().enumerate())
            .filter(|(_, slot)| slot.group == group)
            .map(|(at, _)| at)
            .collect();
        for (&to, key) in places.iter().zip(keys) {
            if let Some(from) = self.windows.iter().position(|slot| slot.key == *key) {
                self.windows.swap(to, from);
            }
        }
    }

    /// 各系统窗口中并列的项目，按列表中的顺序；尚未补回的组原样保留。
    pub(super) fn open_project_groups(&self) -> Vec<Vec<PathBuf>> {
        let shown = (self.windows.iter())
            .filter(|slot| slot.shown && !slot.app.is_settings_window() && !slot.app.window.hidden);
        let groups = shown.map(|shown| {
            (self.windows.iter())
                .filter(|slot| slot.group == shown.group)
                .filter_map(|slot| Some(slot.project()?.to_path_buf()))
                .collect::<Vec<_>>()
        });
        let waiting = self.restoring_projects.iter().cloned();
        groups
            .filter(|group| group.len() > 1)
            .chain(waiting)
            .collect()
    }

    /// 在窗口 `from` 所在的系统窗口中显示项目 `folder`。返回需要应用层另行办理的请求：项目开在
    /// 别的系统窗口里时切到那个窗口；`from` 没有打开目录但有未保存的文件时开新窗口，避免这些
    /// 文件随 `from` 转入后台后无法从列表切回。
    pub(super) fn show_project(&mut self, from: WindowKey, folder: PathBuf) -> Option<Request> {
        let group = self.slot(from).filter(|slot| slot.shown)?.group;
        // 没有打开目录但有内容的项目不在列表中，转入后台后无法切回。
        let app = self.by_key(from)?;
        let stays = app.editor.root().is_none() && !app.is_blank();
        if let Some(found) = self.project_window(&folder) {
            if found == from {
                return None;
            }
            let other = self.slot(found)?.group;
            if other != group && self.shown_in(other).is_some() {
                return Some(Request::Focus(found, None));
            }
            if stays {
                let app = self.by_key(from)?;
                app.flash(winc_i18n::t!("menu-project-untitled-open"));
                return None;
            }
            // 原来所在的系统窗口已经关掉的项目并入本组。
            self.slot_mut(found)?.group = group;
            self.switch_to(found);
            self.by_key(found)?.remember_workspace();
            return None;
        }

        let app = self.by_key(from)?;
        if app.is_blank() {
            app.open_project_folder(&folder);
            app.relayout();
            app.request_redraw();
            self.refresh_shared();
            return None;
        }
        if stays {
            return Some(Request::NewWindow(Some(folder)));
        }
        let (config, fonts) = (app.config.clone(), app.fonts());
        let template = self.template.clone()?;
        let key = self.add_app(template, config, fonts);
        let slot = self.slot_mut(key)?;
        slot.group = group;
        slot.shown = false;
        slot.adopted = false;
        slot.app.open_project_folder(&folder);
        self.switch_to(key);
        // 移交窗口时列表换成了原项目的那一份，切换之后再记为最近打开。
        self.by_key(key)?.remember_workspace();
        None
    }

    /// 把项目 `key` 移到新的系统窗口，终端和标签保持原样。组内只有它时不动。
    pub(super) fn detach_project(&mut self, event_loop: &ActiveEventLoop, key: WindowKey) {
        let Some(group) = self.slot(key).map(|slot| slot.group) else {
            return;
        };
        let sibling = (self.windows.iter()).find(|s| s.group == group && s.key != key);
        let Some(sibling) = sibling.map(|slot| slot.key) else {
            return;
        };
        if self.shown_in(group) == Some(key) {
            self.switch_to(sibling);
        }
        // 新窗口相对原系统窗口错开：组内只有正在显示的项目持有窗口。
        let cascade = (self.shown_in(group))
            .and_then(|shown| self.by_key(shown))
            .and_then(|app| app.cascade_from());
        // 新系统窗口用新的组号。建窗口期间项目的代理改用该编号：系统回调捕获它，之后按组投递。
        let (id, proxy) = self.reserve();
        let Some(slot) = self.slot_mut(key).filter(|slot| !slot.shown) else {
            return;
        };
        slot.group = id;
        slot.shown = true;
        let own = std::mem::replace(&mut slot.app.link.proxy, proxy);
        slot.app.opening.cascade = cascade;
        slot.app.opening.moved = true;
        slot.app.resumed(event_loop);
        slot.app.link.proxy = own;
        // 建窗口或渲染器失败：项目退回原组，否则会按已关闭的窗口移除，终端和标签随之丢失。
        if slot.app.abandon_moved_window() {
            slot.group = group;
            slot.shown = false;
            return;
        }
        slot.app.show_moved_window();
        self.window_aliases.push((id, key));
        self.activate(key);
        self.refresh_shared();
    }

    /// 让后台项目 `key` 接过所在组的系统窗口；已在显示时不动。
    pub(super) fn switch_to(&mut self, key: WindowKey) {
        let Some(group) = self.slot(key).map(|slot| slot.group) else {
            return;
        };
        let Some(current) = self.shown_in(group).filter(|current| *current != key) else {
            return;
        };
        let index = |k| self.windows.iter().position(|slot| slot.key == k);
        let (Some(from), Some(to)) = (index(current), index(key)) else {
            return;
        };
        let slot = &mut self.windows[to];
        if let Some(pending) = slot.deferred.as_ref().filter(|_| !slot.adopted) {
            slot.app.open_project_folder(&pending.path);
        }
        let Ok([from, to]) = self.windows.get_disjoint_mut([from, to]) else {
            return;
        };
        // 项目列表以正在显示的项目为准。
        to.app.state.adopt_recent(&from.app.state);
        from.app.hand_over_window(&mut to.app, !to.adopted);
        from.shown = false;
        to.shown = true;
        to.adopted = true;
        self.activate(key);
        self.refresh_shared();
    }

    /// 开着项目 `folder`（目录或项目文件）的窗口，含后台项目。
    fn project_window(&self, folder: &Path) -> Option<WindowKey> {
        let found = (self.windows.iter()).find(|slot| slot.project() == Some(folder));
        found
            .map(|slot| slot.key)
            .or_else(|| self.shared.window_with(folder, None))
    }

    /// 组 `group` 中正在显示的项目。
    fn shown_in(&self, group: WindowKey) -> Option<WindowKey> {
        let shown = |slot: &&Slot| slot.group == group && slot.shown;
        self.windows.iter().find(shown).map(|slot| slot.key)
    }

    fn slot(&self, key: WindowKey) -> Option<&Slot> {
        self.windows.iter().find(|slot| slot.key == key)
    }

    fn slot_mut(&mut self, key: WindowKey) -> Option<&mut Slot> {
        self.windows.iter_mut().find(|slot| slot.key == key)
    }

    /// 系统窗口的回调带着建窗口时那个项目的编号，窗口移交后改投给同组正在显示的项目。
    pub(super) fn group_recipient(&self, to: Recipient, event: &UserEvent) -> Recipient {
        let from_window = match event {
            UserEvent::TrafficLightsMoved => true,
            #[cfg(target_os = "macos")]
            UserEvent::NativeText(_) | UserEvent::LookUp | UserEvent::DirectTouch(_) => true,
            #[cfg(windows)]
            UserEvent::SystemThemeChanged(_)
            | UserEvent::TitleBarNewFile
            | UserEvent::FileDrag(_) => true,
            _ => false,
        };
        let Recipient::Window(key) = to else {
            return to;
        };
        // 移到新系统窗口的项目用单独的组号建窗口（见 `detach_project`）。建窗口期间发起的后台
        // 任务也带着组号，只交给该项目；项目已移除时丢弃。
        if !from_window {
            let alias = self.window_aliases.iter().find(|(id, _)| *id == key);
            return alias.map_or(to, |&(_, project)| Recipient::Window(project));
        }
        // 原系统窗口最初的项目移走后，其编号仍指原窗口。
        let grouped = self.windows.iter().any(|slot| slot.group == key);
        let group = match self.slot(key) {
            Some(slot) if !grouped => slot.group,
            _ => key,
        };
        self.shown_in(group).map_or(to, Recipient::Window)
    }
}
