//! 项目列表：手动添加的项目，和打开后尚未移除的项目。
//!
//! 与最近列表相互独立：清空最近列表不影响项目列表。顺序为加入的先后，再次打开不改变位置。

use super::{BTreeMap, Json, Path, PathBuf, State};

impl State {
    /// 把目录或项目文件 `folder` 加到项目列表末尾；已在列表中时不改动。
    pub fn add_project(&mut self, folder: &Path) {
        if !self.projects.iter().any(|path| path == folder) {
            self.projects.push(folder.to_path_buf());
        }
    }

    /// 从项目列表中移除 `folder`；磁盘上的文件和该目录的现场保留。
    pub fn remove_project(&mut self, folder: &Path) {
        self.projects.retain(|path| path != folder);
        self.collapse_project(folder, false);
    }

    /// 收起（`collapsed` 为真）或展开 `folder` 在项目列表中的终端行。
    pub fn collapse_project(&mut self, folder: &Path, collapsed: bool) {
        self.collapsed_projects.retain(|path| path != folder);
        if collapsed {
            self.collapsed_projects.push(folder.to_path_buf());
        }
    }

    /// 把 `folder` 在项目列表中上移（`up` 为真）或下移一位；已在两端或不在列表中时不改动。
    pub fn move_project(&mut self, folder: &Path, up: bool) {
        let Some(at) = self.projects.iter().position(|path| path == folder) else {
            return;
        };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        if let Some(to) = to.filter(|&to| to < self.projects.len()) {
            self.projects.swap(at, to);
        }
    }

    /// 把列表中的 `from` 原位换成 `to`（目录另存为项目文件）；`from` 不在列表中时只加入 `to`。
    pub fn replace_project(&mut self, from: &Path, to: &Path) {
        if self.collapsed_projects.iter().any(|path| path == from) {
            self.collapse_project(from, false);
            self.collapse_project(to, true);
        }
        match self.projects.iter().position(|path| path == from) {
            Some(at) if !self.projects.iter().any(|path| path == to) => {
                self.projects[at] = to.to_path_buf();
            }
            Some(_) if from != to => self.remove_project(from),
            _ => self.add_project(to),
        }
    }

    /// 读出状态文件中的项目列表；旧版本写入的文件没有这一项。
    pub(super) fn read_projects(&mut self, root: &BTreeMap<String, Json>) {
        let paths = |key| {
            let items = root.get(key).and_then(Json::as_array);
            let items = items.into_iter().flatten().filter_map(Json::as_str);
            items.filter(|path| !path.is_empty()).map(Path::new)
        };
        for path in paths("projects") {
            self.add_project(path);
        }
        for path in paths("collapsedProjects") {
            self.collapse_project(path, true);
        }
        self.projects_hidden = root.get("projectsHidden").and_then(Json::as_bool) == Some(true);
    }

    /// 写入项目列表；为空时省略。
    pub(super) fn write_projects(&self, fields: &mut Vec<(&'static str, Json)>) {
        if self.projects_hidden {
            fields.push(("projectsHidden", Json::Bool(true)));
        }
        for (key, list) in [
            ("projects", &self.projects),
            ("collapsedProjects", &self.collapsed_projects),
        ] {
            if !list.is_empty() {
                let path = |p: &PathBuf| Json::String(p.to_string_lossy().into_owned());
                fields.push((key, Json::Array(list.iter().map(path).collect())));
            }
        }
    }
}
