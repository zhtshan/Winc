//! 项目列表栏的状态。列表中的项目和顺序就是最近目录列表（[`State::recent`]），这里只记录
//! 栏本身的显示状态。

use super::{BTreeMap, Json, MAX_RECENT, Path, PathBuf, State};

impl State {
    /// 收起（`collapsed` 为真）或展开 `folder` 在项目列表中的终端行。
    pub fn collapse_project(&mut self, folder: &Path, collapsed: bool) {
        self.collapsed_projects.retain(|path| path != folder);
        if collapsed {
            self.collapsed_projects.push(folder.to_path_buf());
        }
    }

    /// 读出项目列表栏的状态。0.4.101 及以前把项目单独记在 `projects` 中，这些项目并入最近
    /// 目录列表的末尾，写回时不再保留该项。
    pub(super) fn read_projects(&mut self, root: &BTreeMap<String, Json>) {
        let paths = |key| {
            let items = root.get(key).and_then(Json::as_array);
            let items = items.into_iter().flatten().filter_map(Json::as_str);
            items.filter(|path| !path.is_empty()).map(Path::new)
        };
        for path in paths("projects") {
            if self.recent.len() < MAX_RECENT && !self.recent.iter().any(|p| p == path) {
                self.recent.push(path.to_path_buf());
            }
        }
        for path in paths("collapsedProjects") {
            self.collapse_project(path, true);
        }
        self.projects_hidden = root.get("projectsHidden").and_then(Json::as_bool) == Some(true);
        self.projects_width = super::widths::read(root, "projectsWidth");
        let groups = root.get("windowProjects").and_then(Json::as_array);
        self.window_projects = (groups.into_iter().flatten())
            .filter_map(|group| {
                let paths = group.as_array()?.iter().filter_map(Json::as_str);
                let paths = paths.filter(|path| !path.is_empty()).map(PathBuf::from);
                Some(paths.collect::<Vec<_>>()).filter(|group| group.len() > 1)
            })
            .collect();
    }

    /// 写入项目列表栏的状态；默认值省略。
    pub(super) fn write_projects(&self, fields: &mut Vec<(&'static str, Json)>) {
        if self.projects_hidden {
            fields.push(("projectsHidden", Json::Bool(true)));
        }
        fields.extend(super::widths::json("projectsWidth", self.projects_width));
        let path = |p: &PathBuf| Json::String(p.to_string_lossy().into_owned());
        if !self.window_projects.is_empty() {
            let group = |g: &Vec<PathBuf>| Json::Array(g.iter().map(path).collect());
            let groups = self.window_projects.iter().map(group).collect();
            fields.push(("windowProjects", Json::Array(groups)));
        }
        if !self.collapsed_projects.is_empty() {
            let list = self.collapsed_projects.iter().map(path).collect();
            fields.push(("collapsedProjects", Json::Array(list)));
        }
    }
}
