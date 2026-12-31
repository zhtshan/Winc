//! 项目菜单中的工作树：在项目所在仓库的各个工作树之间切换，以及新建工作树。
//!
//! 弹出菜单时直接读取 `.git` 中的文件，不启动 `git`，因此还没有加载的后台项目也能列出。远端项目
//! 的读取会阻塞界面线程，不列出。

use std::path::{Path, PathBuf};

use winc_editor::git::{Checkout, checkouts, find_root};
use winc_i18n::t;

use super::worktree::Landing;
use crate::app::App;
use crate::app::input::context_menu::{MenuCommand, MenuEntry, MenuLabel};

/// 弹出菜单时读到的一个项目的工作树。
#[derive(Debug, Default)]
pub(super) struct ProjectWorktrees {
    /// 项目所在的工作树。
    top: PathBuf,
    /// 项目相对工作树根目录的位置，就是根目录时为 `None`。
    inside: Option<PathBuf>,
    /// 仓库的各个工作树，主工作树在前。
    trees: Vec<(PathBuf, Checkout)>,
}

impl App {
    /// 读取项目 `folder` 所在仓库的工作树，返回项目菜单中与工作树有关的各项：有其他工作树时的
    /// 「切换工作树」，和「新建工作树」。项目不在本机的仓库中、Git 模块关闭时为空。
    pub(in crate::app) fn project_worktree_items(&mut self, folder: &Path) -> Vec<MenuEntry> {
        self.git.project_worktrees = ProjectWorktrees::default();
        if !self.git_enabled() || winc_backend::is_remote(folder) {
            return Vec::new();
        }
        // 项目可以是仓库的子目录，因此逐级向上找。
        let Some(top) = find_root(folder) else {
            return Vec::new();
        };
        // `folder` 也可能是项目文件，此时打开工作树的根目录。
        let inside = (folder.strip_prefix(&top).ok())
            .filter(|p| !p.as_os_str().is_empty() && winc_backend::fs::is_dir(folder));
        let found = ProjectWorktrees {
            inside: inside.map(Path::to_path_buf),
            trees: checkouts(&top),
            top,
        };
        let mut items = Vec::new();
        if found.trees.len() >= 2 {
            let trees = (0..found.trees.len())
                .map(|i| MenuEntry::Item(MenuCommand::ProjectWorktree(i), true));
            let title = t!("menu-project-switch-worktree").to_owned();
            items.push(MenuEntry::Submenu(title, trees.collect()));
        }
        items.push(MenuEntry::Item(MenuCommand::NewWorktree, true));
        self.git.project_worktrees = found;
        items
    }

    /// 「切换工作树」第 `i` 项的文字：名字，下面一行是分支。
    pub(in crate::app) fn project_worktree_label(&self, i: usize) -> MenuLabel {
        let Some((path, checkout)) = self.git.project_worktrees.trees.get(i) else {
            return MenuLabel::plain("");
        };
        let name = match checkout.main {
            true => t!("git-location-main-worktree").to_owned(),
            false => winc_editor::display_name(path).into_owned(),
        };
        MenuLabel {
            subtitle: checkout.branch.clone(),
            ..MenuLabel::plain(&name)
        }
    }

    /// 「切换工作树」第 `i` 项是否为项目所在的工作树。
    pub(in crate::app) fn project_worktree_current(&self, i: usize) -> bool {
        let found = &self.git.project_worktrees;
        (found.trees.get(i)).is_some_and(|(path, _)| winc_editor::same_folder(path, &found.top))
    }

    /// 切换到「切换工作树」第 `i` 项中与项目位置相同的目录。有项目列表时它加入列表，原来的项目
    /// 和终端保留；按住打开新窗口的修饰键时在新窗口打开。
    pub(in crate::app) fn switch_project_worktree(&mut self, i: usize) {
        let found = &self.git.project_worktrees;
        let Some((path, _)) = found.trees.get(i) else {
            return;
        };
        let landing = Landing::find(path, found.inside.clone());
        self.open_landing(landing, self.new_window_held());
    }
}
