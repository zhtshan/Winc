//! 项目列表栏：是否显示、栏内的命中和点击。几何见 `winc_layout::project_row`。

use winc_layout::PROJECT_LIST_WIDTH;

use super::*;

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

    /// 点 (`x`, `y`)（逻辑像素）处的项目行号。
    pub(crate) fn project_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.layout.projects;
        winc_layout::project_at(list, self.state.projects.len(), x, y)
    }

    /// 切换到列表中第 `at` 个项目，由应用层执行。当前项目不动。
    pub(crate) fn switch_project(&mut self, at: usize) {
        let Some(folder) = self.state.projects.get(at).cloned() else {
            return;
        };
        if let Some(from) = self.link.key
            && self.session_path() != Some(folder.as_path())
        {
            let request = crate::winc::Request::ShowProject(from, folder);
            self.link.shared.request(request);
        }
    }
}
